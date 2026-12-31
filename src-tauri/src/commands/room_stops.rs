//! Desktop commands of the list of rooms that work and that stopped: read it, mark an entry
//! and confirm a stop. They hold no state and decide nothing: the worker of
//! `crate::config::room_stops` applies each one in the order of its queue and answers.
//! Only the desktop confirms stops, so two clients never record the same one.

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use crate::config::room_stops::{
    room_sessions, EntryMark, RoomStopsHandle, RoomStopsRequest, ROOM_STOPS_UNAVAILABLE,
};
use crate::session::manager::SessionManager;

/// Sends `request` to the worker and waits for the list on a blocking task.
pub(crate) async fn ask_room_stops(
    app: &AppHandle,
    request: RoomStopsRequest,
) -> Result<Value, String> {
    let stops = app
        .try_state::<RoomStopsHandle>()
        .map(|stops| stops.inner().clone())
        .ok_or_else(|| ROOM_STOPS_UNAVAILABLE.to_string())?;
    tauri::async_runtime::spawn_blocking(move || stops.request(request))
        .await
        .map_err(|e| format!("roomStopsTaskFailed: {e}"))?
}

#[tauri::command]
pub async fn room_stops_list(app: AppHandle) -> Result<Value, String> {
    ask_room_stops(&app, RoomStopsRequest::List).await
}

#[tauri::command]
pub async fn room_stops_mark(
    app: AppHandle,
    path: String,
    mark: EntryMark,
) -> Result<Value, String> {
    ask_room_stops(&app, RoomStopsRequest::Mark { path, mark }).await
}

// Desktop only by design: never add this command to the web dispatcher
// (src-tauri/src/web/commands/room_stops_dispatch.rs).
#[tauri::command]
pub async fn room_stops_settle(
    app: AppHandle,
    session_mgr: State<'_, Arc<tokio::sync::RwLock<SessionManager>>>,
    path: String,
    marked_at: i64,
    viewed: bool,
) -> Result<Value, String> {
    let sessions = session_mgr.read().await.list_sessions().await;
    let request = RoomStopsRequest::Settle {
        sessions: room_sessions(&sessions, &path),
        path,
        marked_at,
        viewed,
    };
    ask_room_stops(&app, request).await
}
