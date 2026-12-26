//! Store of the rooms that are working and of the ones that stopped.
//! Owns the file named by `ROOM_STOPS_FILE_NAME` in the app config dir: reads it with
//! `load_in`, changes it with `update_in`, turns interrupted work into stops with `recover`,
//! and drops deleted rooms with `forget_under`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::config::config_dir;
use crate::config::instance_artifacts::ROOM_STOPS_FILE_NAME;
use crate::config::local_config_io::{update_config_json_object, write_file_atomic};
use crate::config::unleashed_replicas::replica_key;
use crate::filesystem::room_stops as store_io;

// Store file format version: `{"schemaVersion": 1, "rooms": {"<key>": RoomStop}}`.
const SCHEMA_VERSION: u64 = 1;

/// Rooms by normalized folder key (`replica_key`).
pub(crate) type Rooms = BTreeMap<String, RoomStop>;

/// What the app remembers about one room. Times are milliseconds since 1970.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct RoomStop {
    pub(crate) path: String,
    /// The room worked and nobody confirmed yet that it stopped.
    pub(crate) working: bool,
    /// Sessions that are working now.
    pub(crate) busy: Vec<Uuid>,
    pub(crate) marked_at: i64,
    /// Last time a session went quiet; `None` once the stop is confirmed.
    pub(crate) idle_at: Option<i64>,
    /// The stop the user sees.
    pub(crate) entry: Option<StopEntry>,
}

/// One stop shown to the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct StopEntry {
    pub(crate) stopped_at: i64,
    pub(crate) opened: bool,
    pub(crate) dismissed: bool,
    pub(crate) closed_while_working: bool,
}

// Why the store could not be loaded: only unusable content may be replaced.
#[derive(Debug, thiserror::Error)]
enum LoadError {
    #[error("cannot read: {0}")]
    Read(io::Error),
    #[error("unusable content: {0}")]
    Content(String),
}

fn store_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(ROOM_STOPS_FILE_NAME))
}

fn parse_rooms(root: &Map<String, Value>) -> Result<Rooms, String> {
    if root.get("schemaVersion").and_then(Value::as_u64) != Some(SCHEMA_VERSION) {
        return Err("wrong schemaVersion".to_string());
    }
    root.get("rooms").map_or_else(
        || Ok(Rooms::new()),
        |rooms| Rooms::deserialize(rooms).map_err(|e| format!("invalid rooms: {e}")),
    )
}

fn read_rooms(path: &Path) -> Result<Rooms, LoadError> {
    let text = match store_io::read_room_stops(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Rooms::new()),
        // The bytes were read but are not UTF-8, so they are not JSON either.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            return Err(LoadError::Content(e.to_string()));
        }
        Err(e) => return Err(LoadError::Read(e)),
    };
    let root: Map<String, Value> =
        serde_json::from_str(&text).map_err(|e| LoadError::Content(e.to_string()))?;
    parse_rooms(&root).map_err(LoadError::Content)
}

/// Reads the stored rooms. A missing file is empty; anything unreadable is an error, so the
/// caller never takes it for an empty list.
pub(crate) fn load_in(path: &Path) -> Result<Rooms, String> {
    read_rooms(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Applies `change` and returns whether it wrote. `change` runs first on a copy, to skip
/// the write when nothing changes, and again on the content read under the file lock.
pub(crate) fn update_in(path: &Path, change: impl Fn(&mut Rooms)) -> Result<bool, String> {
    let current = load_in(path)?;
    let mut preview = current.clone();
    change(&mut preview);
    if preview == current {
        return Ok(false);
    }
    update_config_json_object(path, true, |root| {
        // An empty object is a file that does not exist yet.
        let mut rooms = if root.is_empty() {
            Rooms::new()
        } else {
            parse_rooms(root)?
        };
        change(&mut rooms);
        let rooms = serde_json::to_value(rooms).map_err(|e| e.to_string())?;
        root.insert("schemaVersion".to_string(), Value::from(SCHEMA_VERSION));
        root.insert("rooms".to_string(), rooms);
        Ok(())
    })?;
    Ok(true)
}

// Turns work that the app never saw finish into a stop.
fn recover_room(room: &mut RoomStop, last_alive_ms: Option<i64>) {
    if !room.working {
        return;
    }
    let closed_while_working = !room.busy.is_empty();
    let stopped_at = if closed_while_working {
        last_alive_ms.map_or(room.marked_at, |alive| alive.max(room.marked_at))
    } else {
        room.idle_at.unwrap_or(room.marked_at)
    };
    room.entry = Some(StopEntry {
        stopped_at,
        closed_while_working,
        ..StopEntry::default()
    });
    room.working = false;
    room.busy.clear();
    room.idle_at = None;
}

/// Turns the rooms left working by the previous run into stops; returns whether it wrote.
/// Unusable content is replaced by an empty document, or every later write would fail.
pub(crate) fn recover_in(path: &Path, last_alive_ms: Option<i64>) -> Result<bool, String> {
    if let Err(LoadError::Content(reason)) = read_rooms(path) {
        log::warn!("[room-stops] resetting {}: {reason}", path.display());
        let empty = serde_json::json!({ "schemaVersion": SCHEMA_VERSION, "rooms": {} });
        write_file_atomic(path, format!("{empty:#}\n").as_bytes())?;
        return Ok(true);
    }
    update_in(path, |rooms| {
        for room in rooms.values_mut() {
            recover_room(room, last_alive_ms);
        }
    })
}

/// Runs `recover_in` on the app store, once per start. Never stops the start.
pub(crate) fn recover(last_alive_ms: Option<i64>) {
    let result = store_path()
        .ok_or_else(|| "no config directory".to_string())
        .and_then(|path| recover_in(&path, last_alive_ms));
    if let Err(e) = result {
        log::error!("[room-stops] cannot recover interrupted rooms: {e}");
    }
}

/// Removes the room at `root` and every room under it; returns whether it wrote.
pub(crate) fn forget_under_in(path: &Path, root: &str) -> Result<bool, String> {
    let key = replica_key(root);
    if key.is_empty() || key == "/" {
        return Ok(false);
    }
    let prefix = format!("{key}/");
    update_in(path, |rooms| {
        rooms.retain(|room, _| room != &key && !room.starts_with(&prefix));
    })
}

/// Drops a deleted room from the app store. Never fails the delete.
pub(crate) fn forget_under(root: &Path) {
    let Some(store) = store_path() else {
        return;
    };
    if let Err(e) = forget_under_in(&store, &root.to_string_lossy()) {
        log::warn!("[room-stops] cannot forget {}: {e}", root.display());
    }
}

#[cfg(test)]
mod tests;
