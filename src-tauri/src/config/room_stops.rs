//! Store of the rooms that are working and of the ones that stopped.
//! Owns the file named by `ROOM_STOPS_FILE_NAME` in the app config dir: reads it with
//! `load_in`, changes it with `update_in`, turns interrupted work into stops with
//! `recover_in`, and drops deleted rooms with `forget_under`.
//! `RoomStopsWorker` marks the rooms that work: the session edges only queue a `RoomMark`
//! through a `RoomStopsHandle`, and one thread applies them in order, saves and publishes.
//! A `RoomStopsRequest` waits in that same queue, so its answer includes every earlier mark.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::config::config_dir;
use crate::config::instance_artifacts::ROOM_STOPS_FILE_NAME;
use crate::config::local_config_io::{update_config_json_object, write_file_atomic};
use crate::config::temp_rooms::is_temp_room_path_in;
use crate::config::unleashed_replicas::replica_key;
use crate::filesystem::room_stops as store_io;
use crate::session::session::{is_live_session_record, persisted_is_working, SessionInfo};

// Store file format version: `{"schemaVersion": 1, "rooms": {"<key>": RoomStop}}`.
const SCHEMA_VERSION: u64 = 1;

/// Event that carries every saved change to the interface.
pub(crate) const ROOM_STOPS_EVENT: &str = "room_stops_changed";
/// Error of a command when no worker keeps the list.
pub(crate) const ROOM_STOPS_UNAVAILABLE: &str = "roomStopsUnavailable";

// How often an activity in doubt is looked at again.
const DOUBT_WAIT: Duration = Duration::from_millis(500);
// How long a failed write waits when no new mark arrives, in ms.
const RETRY_MS: u64 = 5_000;
// How long a request waits for its answer.
const REQUEST_WAIT: Duration = Duration::from_secs(15);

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

impl RoomStop {
    // Ends the work; `entry` is what the user sees from now on.
    fn stop(&mut self, entry: Option<StopEntry>) {
        self.entry = entry;
        self.working = false;
        self.busy.clear();
        self.idle_at = None;
    }
}

// Why the store could not be loaded: only unusable content may be replaced.
#[derive(Debug, thiserror::Error)]
enum LoadError {
    #[error("cannot read: {0}")]
    Read(io::Error),
    #[error("unusable content: {0}")]
    Content(String),
}

pub(crate) fn store_path() -> Option<PathBuf> {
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
    room.stop(Some(StopEntry {
        stopped_at,
        closed_while_working,
        ..StopEntry::default()
    }));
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

/// One session edge, stamped with the hour it happened (milliseconds since 1970).
/// `own_write`: a recent write of ours into the terminal may explain it.
#[derive(Debug)]
pub(crate) enum RoomMark {
    Armed { id: Uuid, cwd: String, at: i64 },
    Busy { id: Uuid, own_write: bool, at: i64 },
    Idle { id: Uuid, own_write: bool, at: i64 },
}

impl RoomMark {
    const fn id(&self) -> Uuid {
        match self {
            Self::Armed { id, .. } | Self::Busy { id, .. } | Self::Idle { id, .. } => *id,
        }
    }

    // Applies one mark to its room; returns false when the mark means nothing there.
    fn apply(&self, room: &mut RoomStop) -> bool {
        let id = self.id();
        let was_busy = room.busy.contains(&id);
        let at = match *self {
            Self::Busy { .. } if was_busy => return false,
            // Focus, keys or an echo: nothing worked.
            Self::Idle {
                own_write: true, ..
            } if !was_busy => return false,
            Self::Armed { at, .. } | Self::Busy { at, .. } => {
                if !was_busy {
                    room.busy.push(id);
                }
                at
            }
            Self::Idle { at, .. } => {
                room.busy.retain(|busy| *busy != id);
                room.idle_at = Some(at);
                at
            }
        };
        room.working = true;
        room.marked_at = at;
        true
    }
}

/// What the user did with an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum EntryMark {
    Opened,
    Dismissed,
    Restored,
}

/// The sessions of one room, as `room_sessions` sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RoomSessions {
    /// The ones that are working now.
    pub(crate) working: Vec<Uuid>,
    /// None is alive.
    pub(crate) closed: bool,
}

/// One command over the list. Every one is answered with the whole list.
#[derive(Debug)]
pub(crate) enum RoomStopsRequest {
    List,
    Mark {
        path: String,
        mark: EntryMark,
    },
    Settle {
        path: String,
        marked_at: i64,
        viewed: bool,
        sessions: RoomSessions,
    },
}

impl RoomStopsRequest {
    fn apply(&self, rooms: &mut Rooms, now_ms: i64) {
        match self {
            Self::List => {}
            Self::Mark { path, mark } => mark_in(rooms, path, *mark),
            Self::Settle {
                path,
                marked_at,
                viewed,
                sessions,
            } => {
                if let Some(room) = rooms.get_mut(&replica_key(path)) {
                    settle_in(room, *marked_at, *viewed, sessions, now_ms);
                }
            }
        }
    }
}

// Changes the entry of the room at `path`; without an entry there is nothing to change.
fn mark_in(rooms: &mut Rooms, path: &str, mark: EntryMark) {
    let room = rooms.get_mut(&replica_key(path));
    let Some(entry) = room.and_then(|room| room.entry.as_mut()) else {
        return;
    };
    match mark {
        EntryMark::Opened => entry.opened = true,
        EntryMark::Dismissed => entry.dismissed = true,
        EntryMark::Restored => entry.dismissed = false,
    }
}

// Confirms the stop of `room` as it was marked at `marked_at`, unless it works again.
fn settle_in(
    room: &mut RoomStop,
    marked_at: i64,
    viewed: bool,
    sessions: &RoomSessions,
    now_ms: i64,
) {
    let newer_mark = !room.working || room.marked_at != marked_at;
    if newer_mark || room.busy.iter().any(|id| sessions.working.contains(id)) {
        return;
    }
    let closed_while_working = sessions.closed && !room.busy.is_empty();
    let stopped_at = if closed_while_working {
        now_ms
    } else {
        room.idle_at.unwrap_or(now_ms)
    };
    room.stop((!viewed).then(|| StopEntry {
        stopped_at,
        closed_while_working,
        ..StopEntry::default()
    }));
}

type Answer = Result<Value, String>;

// What travels in the queue of the worker.
enum Message {
    Mark(RoomMark),
    Request(RoomStopsRequest, Sender<Answer>),
}

/// The end of the queue where the session edges leave their marks and the commands their
/// requests.
#[derive(Clone)]
pub(crate) struct RoomStopsHandle(Sender<Message>);

impl RoomStopsHandle {
    /// Never waits.
    pub(crate) fn mark(&self, mark: RoomMark) {
        if self.0.send(Message::Mark(mark)).is_err() {
            log::error!("[room-stops] the worker is gone; a mark was lost");
        }
    }

    /// Blocks until the worker answers, `REQUEST_WAIT` at most. After a timeout the request
    /// is still queued and may be applied later.
    pub(crate) fn request(&self, request: RoomStopsRequest) -> Answer {
        let (reply, answer) = channel();
        if self.0.send(Message::Request(request, reply)).is_err() {
            return Err(ROOM_STOPS_UNAVAILABLE.to_string());
        }
        answer.recv_timeout(REQUEST_WAIT).map_err(|e| match e {
            RecvTimeoutError::Timeout => "roomStopsTimeout".to_string(),
            RecvTimeoutError::Disconnected => ROOM_STOPS_UNAVAILABLE.to_string(),
        })?
    }
}

// The room that owns the session folder `cwd`: the parent of a replica, or a temp room of
// `base`. Anything else (Root Agent, matrices, loose sessions) has none.
fn room_of_folder(cwd: &str, base: Option<&Path>) -> Option<String> {
    let folder = Path::new(cwd);
    let name = |path: &Path| path.file_name()?.to_str().map(str::to_string);
    if name(folder)?.starts_with("__agent_") {
        let room = folder.parent()?;
        let room_name = name(room)?;
        if room_name.starts_with("room-") || room_name.starts_with("wg-") {
            return Some(room.to_string_lossy().into_owned());
        }
    }
    base.is_some_and(|base| is_temp_room_path_in(cwd, base))
        .then(|| cwd.to_string())
}

/// Which sessions of `room` work now, and whether none is alive. A temp room is its own
/// session folder, so its base is the parent of `room`.
pub(crate) fn room_sessions(sessions: &[SessionInfo], room: &str) -> RoomSessions {
    let key = replica_key(room);
    let base = Path::new(room).parent();
    let mut found = RoomSessions {
        closed: true,
        ..RoomSessions::default()
    };
    for session in sessions {
        let owner = room_of_folder(&session.working_directory, base);
        if owner.is_none_or(|owner| replica_key(&owner) != key) {
            continue;
        }
        if is_live_session_record(!session.id.is_empty(), Some(&session.status)) {
            found.closed = false;
        }
        if persisted_is_working(Some(&session.status), Some(session.waiting_for_input)) {
            found.working.extend(Uuid::parse_str(&session.id));
        }
    }
    found
}

// What the interface receives, after a change or as an answer.
fn content(revision: i64, rooms: &Rooms) -> Value {
    let rooms: Vec<Value> = rooms
        .values()
        .map(|room| {
            serde_json::json!({
                "path": room.path,
                "working": room.working,
                "markedAt": room.marked_at,
                "entry": room.entry,
            })
        })
        .collect();
    serde_json::json!({ "revision": revision, "rooms": rooms })
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The only writer of marks. Holds no thread and no Tauri, so tests drive it directly.
pub(crate) struct RoomStopsWorker {
    path: PathBuf,
    /// Room folder of every session that ever got a message.
    room_of: HashMap<Uuid, String>,
    /// Sessions whose activity may be the echo of a write of ours.
    doubts: HashSet<Uuid>,
    /// Marks not saved yet, in order.
    pending: Vec<RoomMark>,
    revision: i64,
    /// `Some(true)`: our last write into the session is recent; `Some(false)`: it is old;
    /// `None`: no such write is marked.
    recent_touch: Box<dyn Fn(Uuid) -> Option<bool> + Send>,
    /// When the last save failed; `None` while saves work.
    failed_at: Option<i64>,
    /// A mark arrived after the last failed save, so the retry does not wait.
    fresh: bool,
}

impl RoomStopsWorker {
    fn new(
        path: PathBuf,
        revision: i64,
        recent_touch: impl Fn(Uuid) -> Option<bool> + Send + 'static,
    ) -> Self {
        Self {
            path,
            room_of: HashMap::new(),
            doubts: HashSet::new(),
            pending: Vec::new(),
            revision,
            recent_touch: Box::new(recent_touch),
            failed_at: None,
            fresh: false,
        }
    }

    /// Recovers the store and starts the thread that applies the marks. The thread ends
    /// when every handle is gone.
    pub(crate) fn start(
        path: PathBuf,
        last_alive_ms: Option<i64>,
        recent_touch: impl Fn(Uuid) -> Option<bool> + Send + 'static,
        publish: impl Fn(Value) + Send + 'static,
    ) -> io::Result<RoomStopsHandle> {
        if let Err(e) = recover_in(&path, last_alive_ms) {
            log::error!("[room-stops] cannot recover interrupted rooms: {e}");
        }
        let worker = Self::new(path, now_ms(), recent_touch);
        let (sender, queue) = channel();
        std::thread::Builder::new()
            .name("room-stops-writer".to_string())
            .spawn(move || worker.run(&queue, publish))?;
        Ok(RoomStopsHandle(sender))
    }

    // Takes everything queued before each step, so a quiet edge that already happened
    // settles its doubt before the clock does.
    // A request stops there: it is applied and answered before what comes behind it.
    fn run(mut self, queue: &Receiver<Message>, publish: impl Fn(Value)) {
        loop {
            let first = match self.next_wait() {
                Some(wait) => match queue.recv_timeout(wait) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match queue.recv() {
                    Ok(message) => Some(message),
                    Err(_) => return,
                },
            };
            for message in first.into_iter().chain(queue.try_iter()) {
                match message {
                    Message::Mark(mark) => self.receive(mark),
                    Message::Request(request, reply) => {
                        let saved = self.save(Some(&request), now_ms());
                        // Whoever asked may be gone after its timeout.
                        let _ = reply.send(saved.clone().map(|(content, _)| content));
                        if let Ok((content, true)) = saved {
                            publish(content);
                        }
                    }
                }
            }
            if let Some(content) = self.step(now_ms()) {
                publish(content);
            }
        }
    }

    // Takes one mark in memory; `step` saves it.
    fn receive(&mut self, mark: RoomMark) {
        let id = mark.id();
        if let RoomMark::Armed { cwd, .. } = &mark {
            if let Some(room) = room_of_folder(cwd, self.path.parent()) {
                self.room_of.insert(id, room);
            }
        }
        if !self.room_of.contains_key(&id) {
            return;
        }
        self.fresh = true;
        if matches!(
            mark,
            RoomMark::Busy {
                own_write: true,
                ..
            }
        ) {
            self.doubts.insert(id);
        } else {
            self.doubts.remove(&id);
            self.pending.push(mark);
        }
    }

    // An activity that outlived the echo of our last write is work.
    fn resolve_doubts(&mut self, now_ms: i64) {
        for id in std::mem::take(&mut self.doubts) {
            match (self.recent_touch)(id) {
                Some(true) => {
                    self.doubts.insert(id);
                }
                Some(false) => {
                    self.pending.push(RoomMark::Busy {
                        id,
                        own_write: false,
                        at: now_ms,
                    });
                    self.fresh = true;
                }
                None => {}
            }
        }
    }

    // A failed save waits for a new mark or for `RETRY_MS`, even if a doubt wakes us before.
    fn must_wait(&self, now_ms: i64) -> bool {
        let waited = self.failed_at.and_then(|at| now_ms.checked_sub(at));
        !self.fresh
            && waited
                .and_then(|ms| u64::try_from(ms).ok())
                .is_some_and(|ms| ms < RETRY_MS)
    }

    // Saves what is pending; returns what to publish when the store changed.
    fn step(&mut self, now_ms: i64) -> Option<Value> {
        self.resolve_doubts(now_ms);
        if self.pending.is_empty() || self.must_wait(now_ms) {
            return None;
        }
        match self.save(None, now_ms) {
            Ok((content, true)) => Some(content),
            _ => None,
        }
    }

    // Applies the pending marks and then `request`, in one write. Returns the whole list and
    // whether it changed. After a failure the marks stay pending and the request does not.
    // Doubts are left alone: a quiet edge behind the request may still settle them.
    fn save(
        &mut self,
        request: Option<&RoomStopsRequest>,
        now_ms: i64,
    ) -> Result<(Value, bool), String> {
        self.fresh = false;
        // `update_in` runs the change twice; the last run is on what it saves.
        let saved = RefCell::new(Rooms::new());
        let result = update_in(&self.path, |rooms| {
            for mark in &self.pending {
                let Some(path) = self.room_of.get(&mark.id()) else {
                    continue;
                };
                let mut room = rooms.get(&replica_key(path)).cloned().unwrap_or_default();
                if mark.apply(&mut room) {
                    room.path.clone_from(path);
                    rooms.insert(replica_key(path), room);
                }
            }
            if let Some(request) = request {
                request.apply(rooms, now_ms);
            }
            saved.replace(rooms.clone());
        });
        match result {
            Ok(changed) => {
                self.failed_at = None;
                self.pending.clear();
                if changed {
                    self.revision += 1;
                }
                Ok((content(self.revision, &saved.borrow()), changed))
            }
            Err(e) => {
                if !self.pending.is_empty() && self.failed_at.replace(now_ms).is_none() {
                    log::error!("[room-stops] cannot save the marks; retrying: {e}");
                }
                Err(e)
            }
        }
    }

    // How long the thread may sleep without a new mark; `None` means until one arrives.
    fn next_wait(&self) -> Option<Duration> {
        if !self.doubts.is_empty() {
            Some(DOUBT_WAIT)
        } else if !self.pending.is_empty() {
            Some(Duration::from_millis(RETRY_MS))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests;
