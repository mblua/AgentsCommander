//! Tauri wiring for app startup: `ExitEvents` emits `terminal_attached`, and
//! `IdleDetector::for_app_run` builds the idle detector with its idle and busy callbacks.
//! The idle edge emits `session_idle` (with the Co-managed decision), marks the session idle,
//! persists state, records the agent turn and wakes the `LoopScheduler`.
//! The busy edge emits `session_busy`, marks the session busy and persists state.
//! It also binds the response-close publishers and raw-output observer; it owns no state.
//! `RoomStopsHandle::start_for_app` starts the worker that marks the rooms that work, and
//! `note_room_edge` sends it both edges.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use crate::app_run::exit::ExitEvents;
use crate::config::room_stops::{RoomMark, RoomStopsHandle, RoomStopsWorker, ROOM_STOPS_EVENT};
use crate::pty::input_activity::USER_WRITE_STAMP_WINDOW;
use crate::session::manager::TurnObserver;
use crate::{
    emit_session_idle_edge, loops, CoManagedSupervisorHandle, IdleDetector, SessionManager,
};
use tauri::{AppHandle, Manager, Runtime};
use uuid::Uuid;

impl<R: Runtime> ExitEvents for AppHandle<R> {
    fn terminal_attached(&self, session_id: String) {
        let _ = tauri::Emitter::emit(
            self,
            "terminal_attached",
            serde_json::json!({ "sessionId": session_id }),
        );
    }
}

impl TurnObserver for RoomStopsHandle {
    fn turn_armed(&self, id: Uuid, cwd: &str) {
        self.mark(RoomMark::Armed {
            id,
            cwd: cwd.to_string(),
            at: chrono::Utc::now().timestamp_millis(),
        });
    }
}

impl RoomStopsHandle {
    /// Recovers the store at `path` and starts the worker that marks the rooms from now on.
    /// Logs any failure: the app starts without the marks.
    pub(crate) fn start_for_app<R: Runtime>(app: &AppHandle<R>, path: Option<PathBuf>) {
        let Some(path) = path else {
            log::error!("[room-stops] no config directory; rooms are not marked");
            return;
        };
        let last_alive_ms = crate::config::sessions_persistence::snapshot_saved_at()
            .map(|at| chrono::DateTime::<chrono::Utc>::from(at).timestamp_millis());
        let (touch_app, publish_app) = (app.clone(), app.clone());
        let started = RoomStopsWorker::start(
            path,
            last_alive_ms,
            move |id| recent_touch(&touch_app, id),
            move |content| {
                crate::web::event_broadcast::broadcast_all_r(
                    &publish_app,
                    ROOM_STOPS_EVENT,
                    &content,
                );
            },
        );
        let handle = match started {
            Ok(handle) => handle,
            Err(e) => {
                log::error!("[room-stops] cannot start the worker: {e}");
                return;
            }
        };
        app.manage(handle.clone());
        let bound = app
            .try_state::<Arc<tokio::sync::RwLock<SessionManager>>>()
            .is_some_and(|sessions| {
                sessions
                    .try_read()
                    .is_ok_and(|manager| manager.bind_turn_observer(Arc::new(handle)))
            });
        if !bound {
            log::error!("[room-stops] cannot observe messages; rooms are not marked");
        }
    }
}

/// Whether the last write of ours into `id` is recent enough to explain its activity;
/// `None` when no such write is marked.
fn recent_touch<R: Runtime>(app: &AppHandle<R>, id: Uuid) -> Option<bool> {
    app.try_state::<Arc<IdleDetector>>()?
        .control_write_age(id)
        .map(|age| age <= USER_WRITE_STAMP_WINDOW)
}

/// Queues one detector edge for the room worker; without a worker it does nothing.
/// The detector may hold its locks here, so this only reads the control-write mark.
fn note_room_edge<R: Runtime>(app: &AppHandle<R>, id: Uuid, busy: bool) {
    let Some(rooms) = app.try_state::<RoomStopsHandle>() else {
        return;
    };
    let at = chrono::Utc::now().timestamp_millis();
    let own_write = recent_touch(app, id) == Some(true);
    rooms.mark(if busy {
        RoomMark::Busy { id, own_write, at }
    } else {
        RoomMark::Idle { id, own_write, at }
    });
}

fn emit_session_busy<R: Runtime>(app: &AppHandle<R>, id: Uuid) {
    crate::web::event_broadcast::broadcast_all_r(
        app,
        "session_busy",
        &serde_json::json!({ "id": id.to_string() }),
    );
}

impl IdleDetector {
    pub(crate) fn for_app_run(
        owners: &crate::AppOwners,
        response_close: &crate::pty::manager::ResponseCloseState,
        co_managed_supervisor_for_idle: CoManagedSupervisorHandle,
        app_handle_lock: &Arc<OnceLock<tauri::AppHandle>>,
    ) -> Arc<IdleDetector> {
        let handle_for_idle = Arc::clone(app_handle_lock);
        let handle_for_busy = Arc::clone(app_handle_lock);
        let response_close_for_idle = response_close.clone();
        let response_close_for_busy = response_close.clone();
        let idle_detector = IdleDetector::with_activity_coalescer(
            Arc::clone(&owners.activity),
            move |id| {
                response_close_for_idle.observe_detector(id, false, std::time::Instant::now());
                log::debug!("[idle] >>> EMIT session_idle for {}", &id.to_string()[..8]);
                if let Some(app) = handle_for_idle.get() {
                    // Phase 7: the Co-managed decision travels in the same
                    // payload, emitted synchronously and FIRST (epic 3.6). A
                    // separate later event would always paint waiting before red.
                    // `is_armed` is lock-free and never reads settings or disk.
                    let _ = emit_session_idle_edge(
                        app,
                        &co_managed_supervisor_for_idle.armed,
                        Some(&co_managed_supervisor_for_idle),
                        id,
                    );
                    note_room_edge(app, id, false);
                    let session_mgr = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
                    let mgr_clone = session_mgr.inner().clone();
                    let app_for_idle = app.clone();
                    // Read the control-write mark on the watcher thread, at
                    // the edge instant. `Option<Duration>` is `Copy`, so it moves
                    // into the spawned task with no clone and no guard held.
                    let control_write_age = app
                        .try_state::<Arc<crate::pty::idle_detector::IdleDetector>>()
                        .and_then(|detector| detector.control_write_age(id));
                    tauri::async_runtime::spawn(async move {
                        let mgr = mgr_clone.read().await;
                        mgr.mark_idle(id).await;
                        crate::config::sessions_persistence::persist_current_state_prune_dormant(
                            &mgr,
                        )
                        .await;
                        // A busy->idle edge on an armed session stamps
                        // `tooling.lastAgentMessageAt`. A no-op unless a message write reached
                        // an arming site for this session in this process (R7 and R8 arm with
                        // nothing submitted), the user has no recent unsubmitted input in it,
                        // and no recent control write of ours is what re-opened the busy period.
                        crate::commands::session::record_agent_turn_completed(
                            &app_for_idle,
                            &mgr,
                            id,
                            control_write_age,
                        )
                        .await;
                        if let Some(scheduler) =
                            app_for_idle.try_state::<Arc<loops::scheduler::LoopScheduler>>()
                        {
                            scheduler
                                .inner()
                                .on_session_idle(app_for_idle.clone(), id)
                                .await;
                        }
                    });
                }
            },
            move |id| {
                response_close_for_busy.observe_detector(id, true, std::time::Instant::now());
                log::debug!("[idle] >>> EMIT session_busy for {}", &id.to_string()[..8]);
                if let Some(app) = handle_for_busy.get() {
                    emit_session_busy(app, id);
                    note_room_edge(app, id, true);
                    let session_mgr = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
                    let mgr_clone = session_mgr.inner().clone();
                    tauri::async_runtime::spawn(async move {
                        let mgr = mgr_clone.read().await;
                        mgr.mark_busy(id).await;
                        crate::config::sessions_persistence::persist_current_state_prune_dormant(
                            &mgr,
                        )
                        .await;
                    });
                }
            },
        );
        response_close.bind_publisher(crate::pty::manager::ResponseClosePublisher::Detector);
        let response_close_for_output = response_close.clone();
        if !idle_detector.bind_raw_output_observer(
            response_close.wiring_identity(),
            move |id, now| {
                response_close_for_output.observe_raw_output(id, now);
            },
        ) {
            response_close.fail_closed();
        }
        response_close.bind_publisher(crate::pty::manager::ResponseClosePublisher::RawOutput);
        idle_detector
    }
}

#[cfg(test)]
mod tests;
