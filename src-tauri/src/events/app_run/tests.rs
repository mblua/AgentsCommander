use super::*;

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::test::MockRuntime;
use tauri::Listener;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::RwLock;

use crate::commands::pty::{clear_control_write_mark, mark_successful_pty_write_busy};
use crate::config::instance_artifacts::ROOM_STOPS_FILE_NAME;
use crate::config::room_stops::{load_in, recover_in, update_in, RoomStop, StopEntry};
use crate::pty::input_activity::SubstantiveInputTracker;
use crate::session::profile::IdleTuning;
use crate::web::broadcast::{WsBroadcaster, WsOutMsg};

const PATIENCE: Duration = Duration::from_secs(20);
const EXPIRED: Duration = Duration::from_millis(6500);

// Terminal writes that carry no message and start no work.
const ECHOES: [&[u8]; 5] = [b"\x1b[I", b"\x1b[O", b"\x1b[A", b"draft", b"/exit\r"];
// Answers to a menu: no message either, but the agent works after them.
const MENU_ANSWERS: [&[&[u8]]; 3] = [&[b"\r"], &[b"1"], &[b"\x1b[B", b"\r"]];

/// A mock app with a real manager and a real detector, whose busy edge reaches
/// `note_room_edge` as in `for_app_run`. The store lives in a temp folder.
struct RoomApp {
    app: tauri::App<MockRuntime>,
    sessions: Arc<RwLock<SessionManager>>,
    detector: Arc<IdleDetector>,
    id: Uuid,
    room: String,
    store: PathBuf,
    /// Every `room_stops_changed`, with the stored room at the moment of the event.
    changes: Receiver<(serde_json::Value, Option<RoomStop>)>,
    dir: tempfile::TempDir,
}

/// Reads the store while the worker may be replacing it: Windows then answers with a sharing
/// violation (32), which is retried. Any other read error fails the test at once.
fn stored_room(store: &Path, room: &str) -> Option<RoomStop> {
    let deadline = Instant::now() + PATIENCE;
    let rooms = loop {
        match load_in(store) {
            Err(e) if e.contains("(os error 32)") && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            read => break read.expect("readable store"),
        }
    };
    rooms.into_values().find(|stored| stored.path == room)
}

fn mock_app(
    sessions: &Arc<RwLock<SessionManager>>,
    detector: &Arc<IdleDetector>,
) -> tauri::App<MockRuntime> {
    tauri::test::mock_builder()
        .manage(Arc::clone(sessions))
        .manage(Arc::clone(detector))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build room app")
}

async fn agent_session(sessions: &RwLock<SessionManager>, cwd: &Path) -> Uuid {
    let manager = sessions.read().await;
    let session = manager
        .create_session(
            "claude".into(),
            Vec::new(),
            cwd.to_str().expect("utf-8 temp path").to_string(),
            Some("claude".to_string()),
            None,
            Vec::new(),
            false,
            crate::pty::backend_kind::SessionBackendKind::LocalProcess,
        )
        .await
        .expect("create the agent session");
    session.id
}

impl RoomApp {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join(ROOM_STOPS_FILE_NAME);
        let room = dir.path().join("room-1-t");
        let sessions = Arc::new(RwLock::new(SessionManager::new()));
        let id = agent_session(&sessions, &room.join("__agent_dev")).await;
        let app_slot = Arc::new(OnceLock::<AppHandle<MockRuntime>>::new());
        let busy_slot = Arc::clone(&app_slot);
        let detector = IdleDetector::new(
            |_| {},
            move |id| note_room_edge(busy_slot.get().expect("app"), id, true),
        );
        detector.register_session(id, IdleTuning::DEFAULT);
        let app = mock_app(&sessions, &detector);
        app_slot.set(app.handle().clone()).expect("one app");
        let room = room.to_str().expect("utf-8 temp path").to_string();
        let (sender, changes) = channel();
        let (seen_store, seen_room) = (store.clone(), room.clone());
        app.listen_any(ROOM_STOPS_EVENT, move |event| {
            let payload = serde_json::from_str(event.payload()).expect("json payload");
            let _ = sender.send((payload, stored_room(&seen_store, &seen_room)));
        });
        RoomStopsHandle::start_for_app(app.handle(), Some(store.clone()));
        Self {
            app,
            sessions,
            detector,
            id,
            room,
            store,
            changes,
            dir,
        }
    }

    /// An app whose agent got a message, stopped, and whose stop is confirmed.
    async fn confirmed(entry: Option<StopEntry>) -> (Self, RoomStop) {
        let app = Self::new().await;
        app.message().await;
        app.quiet();
        app.settle();
        let wrote = update_in(&app.store, |rooms| {
            for room in rooms.values_mut().filter(|room| room.path == app.room) {
                room.working = false;
                room.idle_at = None;
                room.entry.clone_from(&entry);
            }
        });
        assert_eq!(wrote, Ok(true));
        app.detector.set_pty_input_ready_for_test(app.id);
        while app.changes.try_recv().is_ok() {}
        let room = app.stored().expect("confirmed room");
        assert!(!room.working && room.busy.is_empty());
        (app, room)
    }

    fn stored(&self) -> Option<RoomStop> {
        stored_room(&self.store, &self.room)
    }

    /// Waits until the worker applied everything queued so far, with a mark of another room.
    fn settle(&self) {
        let sentinel = self.dir.path().join("room-2-sentinel");
        let sentinel = sentinel.to_str().expect("utf-8 temp path");
        let id = Uuid::new_v4();
        self.app
            .state::<RoomStopsHandle>()
            .turn_armed(id, &format!("{sentinel}/__agent_s"));
        self.wait_until("the sentinel", || {
            stored_room(&self.store, sentinel).is_some_and(|room| room.busy.contains(&id))
        });
    }

    fn wait_until(&self, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done() {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.stored());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // What the app does with a terminal write that is not a message.
    async fn write(&self, data: &[u8]) {
        mark_successful_pty_write_busy(self.app.handle(), self.id, data.len()).await;
        assert!(self.detector.control_write_age(self.id).is_some());
    }

    // What the app does when a message reaches the session.
    async fn message(&self) {
        self.sessions.read().await.arm_agent_turn(self.id).await;
        clear_control_write_mark(self.app.handle(), self.id);
    }

    fn quiet(&self) {
        note_room_edge(self.app.handle(), self.id, false);
    }

    /// Answers a menu and lets the agent work past the echo, with no quiet edge.
    async fn answer_menu(&self, answer: &[&[u8]]) {
        for data in answer {
            self.write(data).await;
        }
        self.detector
            .set_control_write_age_for_test(self.id, EXPIRED);
        self.wait_until("work after the answer", || {
            self.stored().is_some_and(|room| room.working)
        });
    }
}

fn entries() -> [Option<StopEntry>; 2] {
    let entry = StopEntry {
        stopped_at: 1500,
        ..StopEntry::default()
    };
    [Some(entry), None]
}

// None of these writes is a message for the app. `/exit` is out: the shutdown sends it
// straight to the terminal and never asks the classifier.
fn assert_not_a_message(writes: &[&[u8]]) {
    let mut tracker = SubstantiveInputTracker::default();
    let id = Uuid::new_v4();
    for data in writes.iter().filter(|data| !data.starts_with(b"/exit")) {
        assert!(!tracker.feed(id, data), "{data:?}");
    }
}

#[tokio::test]
async fn a_session_without_messages_leaves_no_record() {
    let app = RoomApp::new().await;
    app.detector.set_pty_input_ready_for_test(app.id);
    app.detector.record_activity(app.id);
    app.quiet();
    app.detector.set_pty_input_ready_for_test(app.id);
    app.write(b"\x1b[I").await;
    app.quiet();
    app.settle();
    // Only the mark that `settle` sends for another room.
    let rooms = load_in(&app.store).expect("readable store");
    let paths: Vec<_> = rooms.values().map(|room| room.path.as_str()).collect();
    let sentinel = app.dir.path().join("room-2-sentinel");
    assert_eq!(paths, [sentinel.to_str().expect("utf-8 temp path")]);
}

#[tokio::test]
async fn focus_keys_drafts_and_exit_are_not_work() {
    for data in ECHOES {
        assert_not_a_message(&[data]);
        for entry in entries() {
            let (app, before) = RoomApp::confirmed(entry).await;
            app.write(data).await;
            app.settle();
            assert_eq!(app.stored().as_ref(), Some(&before), "busy {data:?}");
            app.detector
                .set_control_write_age_for_test(app.id, Duration::from_secs(3));
            app.quiet();
            app.settle();
            assert_eq!(app.stored().as_ref(), Some(&before), "quiet {data:?}");
        }
    }
}

#[tokio::test]
async fn work_after_a_menu_answer_is_recorded_without_a_quiet_edge() {
    for answer in MENU_ANSWERS {
        assert_not_a_message(answer);
        for entry in entries() {
            let (app, before) = RoomApp::confirmed(entry).await;
            app.answer_menu(answer).await;

            let room = app.stored().expect("room");
            assert_eq!(room.busy, [app.id], "{answer:?}");
            assert_eq!(room.entry, before.entry, "{answer:?}");
            let (payload, saved) = app.changes.recv_timeout(PATIENCE).expect("one change");
            assert_eq!(payload["rooms"][0]["path"], app.room.as_str());
            assert_eq!(payload["rooms"][0]["working"], true, "{answer:?}");
            assert_eq!(saved.as_ref(), Some(&room), "saved before the event");

            // The app closes here: the next start tells it was working.
            let copy = app.dir.path().join("closed.json");
            std::fs::copy(&app.store, &copy).expect("copy the store");
            assert_eq!(recover_in(&copy, None), Ok(true));
            let entry = stored_room(&copy, &app.room).and_then(|room| room.entry);
            assert!(entry.is_some_and(|entry| entry.closed_while_working));
        }
    }
}

#[tokio::test]
async fn work_after_a_menu_answer_stops_even_with_a_recent_touch() {
    for answer in MENU_ANSWERS {
        for entry in entries() {
            let (app, _) = RoomApp::confirmed(entry).await;
            app.answer_menu(answer).await;
            app.write(b"\x1b[I").await;
            app.detector
                .set_control_write_age_for_test(app.id, Duration::from_secs(1));
            let from = chrono::Utc::now().timestamp_millis();
            app.quiet();
            let to = chrono::Utc::now().timestamp_millis();
            app.settle();

            let room = app.stored().expect("room");
            assert!(room.working && room.busy.is_empty(), "{answer:?} {room:?}");
            let idle_at = room.idle_at.expect("a stop hour");
            assert!((from..=to).contains(&idle_at), "{answer:?}");
            assert_eq!(room.marked_at, idle_at, "{answer:?}");
        }
    }
}

#[tokio::test]
async fn a_message_after_any_write_is_work() {
    let answers = MENU_ANSWERS.into_iter().map(<[&[u8]]>::to_vec);
    for writes in ECHOES.into_iter().map(|data| vec![data]).chain(answers) {
        for entry in entries() {
            let (app, _) = RoomApp::confirmed(entry).await;
            for data in &writes {
                app.write(data).await;
            }
            app.message().await;
            app.settle();
            let room = app.stored().expect("room");
            assert!(room.working, "{writes:?}");
            assert_eq!(room.busy, [app.id], "{writes:?}");
        }
    }
}

#[tokio::test]
async fn typing_while_the_agent_works_does_not_hide_its_stop() {
    let (app, _) = RoomApp::confirmed(None).await;
    app.write(b"\x1b[I").await;
    app.message().await;
    // The message cleared the mark, so this draft leaves none.
    mark_successful_pty_write_busy(app.app.handle(), app.id, 5).await;
    app.settle();
    assert_eq!(app.stored().expect("room").busy, [app.id]);
    app.quiet();
    app.settle();
    let room = app.stored().expect("room");
    assert!(room.working && room.busy.is_empty(), "{room:?}");
    assert_eq!(room.idle_at, Some(room.marked_at));
}

struct Recorder(Mutex<Vec<(Uuid, String)>>);

impl TurnObserver for Recorder {
    fn turn_armed(&self, id: Uuid, cwd: &str) {
        self.0.lock().expect("recorder").push((id, cwd.to_string()));
    }
}

#[tokio::test]
async fn every_message_reaches_the_observer() {
    let sessions = RwLock::new(SessionManager::new());
    let id = agent_session(&sessions, Path::new("/w/room-1-t/__agent_dev")).await;
    let recorder = Arc::new(Recorder(Mutex::default()));
    let manager = sessions.read().await;
    assert!(manager.bind_turn_observer(Arc::clone(&recorder) as Arc<dyn TurnObserver>));
    let clone = manager.clone();
    manager.arm_agent_turn(id).await;
    clone.arm_agent_turn(id).await;
    let seen = recorder.0.lock().expect("recorder").clone();
    let armed = (id, "/w/room-1-t/__agent_dev".to_string());
    assert_eq!(seen, [armed.clone(), armed]);
}

#[tokio::test]
async fn a_real_change_is_saved_before_it_is_announced() {
    let app = RoomApp::new().await;
    app.message().await;
    let (payload, saved) = app.changes.recv_timeout(PATIENCE).expect("one change");
    let saved = saved.expect("the room is stored when the event arrives");
    assert_eq!(saved.busy, [app.id]);
    assert_eq!(
        payload["rooms"],
        serde_json::json!([{
            "path": app.room, "working": true, "markedAt": saved.marked_at, "entry": null,
        }])
    );
}

#[tokio::test]
async fn without_a_store_folder_the_app_goes_on_without_marks() {
    let sessions = Arc::new(RwLock::new(SessionManager::new()));
    let app = mock_app(&sessions, &IdleDetector::new(|_| {}, |_| {}));
    RoomStopsHandle::start_for_app(app.handle(), None);
    assert!(app.try_state::<RoomStopsHandle>().is_none());
    note_room_edge(app.handle(), Uuid::new_v4(), true);
}

fn run_session_busy_edge(
    with_broadcaster: bool,
) -> (
    Uuid,
    Vec<serde_json::Value>,
    Option<tokio::sync::mpsc::Receiver<WsOutMsg>>,
) {
    let id = Uuid::new_v4();
    let slot = Arc::new(OnceLock::<AppHandle<MockRuntime>>::new());
    let busy_slot = Arc::clone(&slot);
    let detector = IdleDetector::new(
        |_| {},
        move |busy_id| emit_session_busy(busy_slot.get().expect("app"), busy_id),
    );
    detector.register_session(id, IdleTuning::DEFAULT);
    detector.set_pty_input_ready_for_test(id);

    let mut builder = tauri::test::mock_builder();
    let receiver = if with_broadcaster {
        let broadcaster = WsBroadcaster::new();
        let rx = broadcaster.subscribe();
        builder = builder.manage(broadcaster);
        Some(rx)
    } else {
        None
    };
    let app = builder
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build mock app");
    slot.set(app.handle().clone()).expect("store app handle");

    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    app.listen_any("session_busy", move |event| {
        let payload = serde_json::from_str(event.payload()).expect("session_busy json");
        observed.lock().expect("desktop lock").push(payload);
    });

    detector.record_activity(id);

    let seen = desktop.lock().expect("desktop lock").clone();
    (id, seen, receiver)
}

#[test]
fn idle_detector_busy_edge_broadcasts_session_busy_to_desktop_and_ws() {
    let (id, desktop, receiver) = run_session_busy_edge(true);
    let mut rx = receiver.expect("ws receiver");
    let expected = serde_json::json!({ "id": id.to_string() });

    assert_eq!(desktop, vec![expected.clone()]);
    let ws_msg = match rx.try_recv().expect("ws session_busy") {
        WsOutMsg::Text(text) => serde_json::from_str::<serde_json::Value>(&text).expect("ws json"),
        other @ WsOutMsg::Binary(_) => panic!("expected text event, got {other:?}"),
    };
    assert_eq!(
        ws_msg,
        serde_json::json!({ "event": "session_busy", "payload": expected })
    );
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn idle_detector_busy_edge_emits_desktop_without_managed_ws_broadcaster() {
    let (id, desktop, receiver) = run_session_busy_edge(false);

    assert!(receiver.is_none());
    assert_eq!(desktop, vec![serde_json::json!({ "id": id.to_string() })]);
}
