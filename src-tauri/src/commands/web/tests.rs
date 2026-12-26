use super::*;
use crate::config::settings::{new_settings_state, AppSettings};
use crate::errors::AppError;
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::pty::context_scrape::ScreenRowsRead;
use crate::pty::input_route::BackendWriteAuthority;
use crate::pty::output::PtyScreenSnapshot;
use crate::web::command_port::WebCommandDispatcher;
use crate::web::commands::{dispatch, WebCommandsDispatcher, WsState};
use crate::web::event_broadcast::DesktopBroadcastEvents;
use futures::FutureExt;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct TestBackend {
    log: Arc<Mutex<Vec<String>>>,
    fail: AtomicBool,
    preflight: Mutex<Vec<crate::pty::backend::PreflightLaunchRequest>>,
}

struct TestOperations {
    log: Arc<Mutex<Vec<String>>>,
    pty: Arc<Mutex<PtyManager>>,
    restore: Option<Arc<crate::app_state::RestoreInProgress>>,
    purge: Option<Arc<crate::session::purge_guard::PurgeGuard>>,
    create_fails: AtomicBool,
    preflight: Option<Arc<crate::commands::session::PreflightState>>,
}

impl AgentUpdateOperations for TestOperations {
    fn agent_update_status(&self) -> Result<AgentUpdateStatus, String> {
        self.log.lock().unwrap().push("status".into());
        Err("fake update gate".into())
    }

    fn agent_update_answer<'a>(
        &'a self,
        settings: &'a SettingsState,
        command: String,
        enabled: bool,
    ) -> Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>> {
        Box::pin(async move {
            let _ = settings;
            self.log
                .lock()
                .unwrap()
                .push(format!("answer:{command}:{enabled}"));
            Ok(enabled)
        })
    }

    fn agent_update_cancel<'a>(
        &'a self,
        _command: String,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelResponse, String>> + Send + 'a>> {
        panic!("unexpected agent_update_cancel")
    }

    fn agent_updates_cancel_all<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelAllResponse, String>> + Send + 'a>>
    {
        panic!("unexpected agent_updates_cancel_all")
    }

    fn agent_update_overview<'a>(
        &'a self,
        _settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AgentUpdateOverviewRow>, String>> + Send + 'a>>
    {
        panic!("unexpected agent_update_overview")
    }

    fn install_coding_agent<'a>(
        &'a self,
        _settings: &'a SettingsState,
        _key: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        panic!("unexpected install_coding_agent")
    }
}

impl QuestionBoardOperations for TestOperations {
    fn question_board_list(&self) -> QuestionBoardResult<'_> {
        Box::pin(async { Err("not used".to_string()) })
    }

    fn question_board_answer(&self, _: i64, _: Vec<String>, _: String) -> QuestionBoardResult<'_> {
        Box::pin(async { Err("not used".to_string()) })
    }

    fn question_board_close(&self, _id: i64) -> QuestionBoardResult<'_> {
        Box::pin(async { Err("not used".to_string()) })
    }

    fn question_board_reopen(&self, _id: i64) -> QuestionBoardResult<'_> {
        Box::pin(async { Err("not used".to_string()) })
    }

    fn question_board_set_room_hidden(&self, key: String, hidden: bool) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            if key == "valid" && hidden {
                Ok(json!({"ok":true}))
            } else {
                Err("invalid room".into())
            }
        })
    }

    fn question_board_status(&self) -> QuestionBoardResult<'_> {
        Box::pin(async { Err("not used".to_string()) })
    }
    fn question_board_view_changed(&self, _: String, _: String) -> QuestionBoardResult<'_> {
        panic!("unexpected question_board_view_changed")
    }
}

impl RoomStopsOperations for TestOperations {
    fn room_stops_list(&self) -> RoomStopsResult<'_> {
        Box::pin(async { Ok(json!("rooms")) })
    }
    fn room_stops_mark(&self, _path: String, mark: Value) -> RoomStopsResult<'_> {
        Box::pin(async { read_room_mark(mark).map(|mark| json!(format!("{mark:?}"))) })
    }
}

impl WebOperations for TestOperations {
    fn selection(&self) -> &crate::session::selection::SelectionCoordinator {
        panic!("unexpected selection")
    }

    fn warnings(&self) -> &crate::session::warnings::SessionWarningState {
        panic!("unexpected warnings")
    }

    fn purge_guard(&self) -> Option<&Arc<crate::session::purge_guard::PurgeGuard>> {
        self.log.lock().unwrap().push("purge".into());
        self.purge.as_ref()
    }

    fn response_close(&self) -> Option<&crate::pty::manager::ResponseCloseState> {
        panic!("unexpected response_close")
    }

    fn detached(&self) -> &crate::app_state::DetachedSessionsState {
        panic!("unexpected detached")
    }

    fn preflight_state(&self) -> Option<Arc<crate::commands::session::PreflightState>> {
        self.preflight.clone()
    }

    fn restore(&self) -> Option<&Arc<crate::app_state::RestoreInProgress>> {
        self.log.lock().unwrap().push("restore".into());
        self.restore.as_ref()
    }

    fn emit_agent_file_save_events(&self, _reply: &crate::config::settings::AgentFileSaveReply) {
        panic!("unexpected emit_agent_file_save_events")
    }

    fn create_session<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        request: WebSessionCreate,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async move {
            let _ = session_mgr;
            assert!(Arc::ptr_eq(pty_mgr, &self.pty));
            assert_eq!(request.shell, "fake-shell");
            assert_eq!(request.shell_args, ["--fake"]);
            assert_eq!(request.cwd, "C:/fixture");
            assert_eq!(request.session_name.as_deref(), Some("Browser"));
            assert!(request.agent_id.is_none());
            assert!(request.agent_label.is_none());
            assert!(request.resolved_spawn.is_none());
            assert!(request.resolved_agent_host_shell.is_none());
            self.log.lock().unwrap().push("create".into());
            if self.create_fails.load(Ordering::SeqCst) {
                return Err("fake create failure".into());
            }
            serde_json::from_value(json!({
                "id": "created", "name": "Browser", "shell": request.shell,
                "shellArgs": request.shell_args, "createdAt": "now",
                "workingDirectory": request.cwd, "status": "running",
                "waitingForInput": false, "lastPrompt": null, "token": "fixture",
            }))
            .map_err(|error| error.to_string())
        })
    }

    fn destroy_session<'a>(
        &'a self,
        _uuid: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        panic!("unexpected destroy_session")
    }

    fn mark_successful_pty_write_busy<'a>(
        &'a self,
        uuid: Uuid,
        byte_count: usize,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            assert!(PtyManager::acquire_input_writer(&self.pty, uuid)
                .now_or_never()
                .is_none());
            self.log.lock().unwrap().push(format!("busy:{byte_count}"));
        })
    }

    fn note_user_message_to_session<'a>(
        &'a self,
        uuid: Uuid,
        data: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let permit = PtyManager::acquire_input_writer(&self.pty, uuid)
                .now_or_never()
                .expect("input permit released before note")
                .unwrap();
            drop(permit);
            self.log
                .lock()
                .unwrap()
                .push(format!("note:{}", String::from_utf8_lossy(data)));
        })
    }

    fn apply_coding_agent_profile_selection<'a>(
        &'a self,
        _session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _settings: &'a SettingsState,
        _request: ApplyCodingAgentProfileSelectionRequest,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<(ApplyCodingAgentProfileSelectionResult, Value), String>>
                + Send
                + 'a,
        >,
    > {
        panic!("unexpected apply_coding_agent_profile_selection")
    }

    fn discover_project<'a>(
        &'a self,
        _session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _path: &'a str,
        _settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<AcDiscoveryResult, String>> + Send + 'a>> {
        panic!("unexpected discover_project")
    }

    fn open_project<'a>(
        &'a self,
        _settings: &'a SettingsState,
        _path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>> {
        panic!("unexpected open_project")
    }

    fn remove_project<'a>(
        &'a self,
        _settings: &'a SettingsState,
        _path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        panic!("unexpected remove_project")
    }

    fn archive_project<'a>(
        &'a self,
        _settings: &'a SettingsState,
        _session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        panic!("unexpected archive_project")
    }

    fn unarchive_project<'a>(
        &'a self,
        _settings: &'a SettingsState,
        _path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>> {
        panic!("unexpected unarchive_project")
    }

    fn agency_status<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        panic!("unexpected agency_status")
    }

    fn agency_update<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        panic!("unexpected agency_update")
    }
}

impl DesktopBroadcastEvents for TestOperations {
    fn desktop_event(&self, event: &str, _payload: &Value) {
        self.log.lock().unwrap().push(format!("event:{event}"));
    }
}

impl PtyBackend for TestBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        _spec: BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), AppError>> {
        panic!("no process spawn in web fixture")
    }

    fn write(
        &self,
        _authority: &BackendWriteAuthority,
        _id: Uuid,
        data: &[u8],
    ) -> Result<(), AppError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("write:{}", String::from_utf8_lossy(data)));
        if self.fail.load(Ordering::SeqCst) {
            Err(AppError::PtyError("fake write failure".into()))
        } else {
            Ok(())
        }
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), AppError> {
        Ok(())
    }

    fn kill(&self, _id: Uuid) -> Result<(), AppError> {
        Ok(())
    }

    fn has_session(&self, _id: Uuid) -> bool {
        true
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _id: Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _id: Uuid) -> ScreenRowsRead {
        ScreenRowsRead::SessionOver
    }

    fn register_response_watcher(
        &self,
        _session_id: Uuid,
        _request_id: String,
        _response_dir: std::path::PathBuf,
    ) {
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }

    /// #3832 - local preparation as `RecordingBackend` does; the trait default refuses.
    fn prepare_preflight_launch(
        &self,
        request: crate::pty::backend::PreflightLaunchRequest,
    ) -> Result<crate::pty::backend::PreflightLaunch, AppError> {
        self.preflight.lock().unwrap().push(request.clone());
        Ok(crate::pty::backend::PreflightLaunch {
            program: request.program,
            args: request.args,
            windows_raw_args: None,
            cwd: request.cwd,
            env: std::env::vars().collect(),
        })
    }
}

fn fixture(
    restoring: Option<bool>,
    purge: Option<Arc<crate::session::purge_guard::PurgeGuard>>,
) -> (WsState, Arc<TestOperations>, Arc<TestBackend>, Uuid) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(TestBackend {
        log: log.clone(),
        fail: AtomicBool::new(false),
        preflight: Mutex::default(),
    });
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let id = Uuid::new_v4();
    pty.lock()
        .unwrap()
        .try_record_route(id, SessionBackendKind::LocalProcess)
        .unwrap();
    let operations = Arc::new(TestOperations {
        log,
        pty: pty.clone(),
        restore: restoring
            .map(|active| Arc::new(crate::app_state::RestoreInProgress(AtomicBool::new(active)))),
        purge,
        create_fails: AtomicBool::new(false),
        preflight: None,
    });
    let state = WsState {
        session_mgr: Arc::new(tokio::sync::RwLock::new(SessionManager::new())),
        pty_mgr: pty,
        settings: new_settings_state(AppSettings::default()),
        broadcaster: crate::web::broadcast::WsBroadcaster::new(),
        operations: operations.clone(),
        desktop_events: operations.clone(),
    };
    (state, operations, backend, id)
}

fn take_log(host: &TestOperations) -> Vec<String> {
    std::mem::take(&mut *host.log.lock().unwrap())
}

#[tokio::test]
async fn recognized_updates_including_malformed_args_bypass_restore_lookup() {
    let (state, host, _, _) = fixture(Some(true), None);
    let malformed = dispatch(&state, 7, "agent_update_answer", &json!({})).await;
    assert!(malformed["error"].as_str().unwrap().contains("command"));
    assert!(take_log(&host).is_empty());
    let status = dispatch(&state, 8, "get_agent_update_status", &json!({})).await;
    assert_eq!(status, json!({"id": 8, "error": "fake update gate"}));
    assert_eq!(take_log(&host), ["status"]);
    let answer = dispatch(
        &state,
        9,
        "agent_update_answer",
        &json!({"command": "codex", "enabled": true}),
    )
    .await;
    assert_eq!(answer, json!({"id": 9, "result": true}));
    assert_eq!(take_log(&host), ["answer:codex:true"]);
    let rooms = dispatch(&state, 9, "room_stops_list", &json!({})).await;
    assert_eq!(rooms["result"], "rooms");
    let guarded = dispatch(&state, 10, "destroy_session", &json!({})).await;
    assert_eq!(
        guarded,
        json!({"id": 10, "error": "selectionCoordinatorBusy"})
    );
    assert_eq!(take_log(&host), ["restore"]);
}

#[tokio::test]
async fn question_board_commands_reach_their_dispatch() {
    let (state, _, _, _) = fixture(None, None);
    let status = dispatch(&state, 1, "question_board_status", &json!({})).await;
    assert_eq!(status, json!({"id": 1, "error": "not used"}));
    let cmd = "question_board_set_room_hidden";
    let args = json!({"roomKey":"valid","hidden":true});
    assert_eq!(
        dispatch(&state, 2, cmd, &args).await,
        json!({"id":2,"result":{"ok":true}})
    );
    let args = json!({"roomKey":"bad","hidden":false});
    assert_eq!(
        dispatch(&state, 3, cmd, &args).await,
        json!({"id":3,"error":"invalid room"})
    );
    let settle = dispatch(&state, 4, "room_stops_settle", &json!({})).await;
    assert_eq!(settle["error"], "Unknown command: room_stops_settle");
    let all = json!({"opened":"Opened","dismissed":"Dismissed","restored":"Restored","other":null});
    for (mark, read) in all.as_object().unwrap() {
        let args = json!({ "path": "/w/room-1", "mark": mark });
        let answer = dispatch(&state, 5, "room_stops_mark", &args).await;
        assert_eq!(answer["result"], *read, "{answer}");
    }
}

#[tokio::test]
async fn malformed_browser_inputs_stop_before_lazy_dependencies() {
    let (state, host, _, _) = fixture(None, None);
    for (command, args) in [
        ("discover_project", json!({})),
        ("destroy_session", json!({"id": "not-a-uuid"})),
        ("update_settings", json!({"newSettings": 3})),
        ("save_settings_draft", json!({"draft": 3})),
        ("set_terminal_snapshots_enabled", json!({"expected": true})),
    ] {
        assert!(dispatch(&state, 1, command, &args)
            .await
            .get("error")
            .is_some());
        assert_eq!(take_log(&host), ["restore"], "{command}");
    }
}

#[tokio::test]
async fn binary_success_failure_and_invalid_frames_preserve_permit_boundaries() {
    let (state, host, backend, id) = fixture(None, None);
    let dispatcher = WebCommandsDispatcher::new(state);
    for data in [vec![0; 35], vec![255; 36], vec![b'x'; 36]] {
        dispatcher.binary(&data).await;
        assert!(take_log(&host).is_empty());
    }
    let frame = format!("{id}hello").into_bytes();
    dispatcher.binary(&frame).await;
    assert_eq!(
        take_log(&host),
        ["purge", "write:hello", "busy:5", "note:hello"]
    );
    backend.fail.store(true, Ordering::SeqCst);
    dispatcher.binary(&frame).await;
    assert_eq!(take_log(&host), ["purge", "write:hello"]);
    let missing = format!("{}hello", Uuid::new_v4());
    dispatcher.binary(missing.as_bytes()).await;
    assert!(
        take_log(&host).is_empty(),
        "no purge lookup without a writer"
    );
}

#[tokio::test]
async fn purge_rejects_binary_and_json_only_after_writer_acquisition() {
    let purge = Arc::new(crate::session::purge_guard::PurgeGuard::default());
    let (state, host, _, id) = fixture(None, Some(purge.clone()));
    let _lease = purge
        .acquire([id].into_iter().collect(), Default::default())
        .await;
    let dispatcher = WebCommandsDispatcher::new(state.clone());
    dispatcher.binary(format!("{id}hello").as_bytes()).await;
    assert_eq!(take_log(&host), ["purge"]);
    let reply = dispatch(
        &state,
        2,
        "pty_write",
        &json!({"sessionId": id, "data": [65]}),
    )
    .await;
    assert_eq!(
        reply,
        json!({"id": 2,
        "error": "purge-room in progress for this session; input rejected"})
    );
    assert_eq!(take_log(&host), ["restore", "purge"]);
    assert!(PtyManager::acquire_input_writer(&state.pty_mgr, id)
        .now_or_never()
        .expect("rejected write released permit")
        .is_ok());
}

#[tokio::test]
async fn create_preserves_typed_request_and_success_or_failure_envelope() {
    let (state, host, _, _) = fixture(None, None);
    let args = json!({"cwd": "C:/fixture", "shell": "fake-shell",
        "shellArgs": ["--fake"], "sessionName": "Browser"});
    let reply = dispatch(&state, 41, "create_session", &args).await;
    assert!(reply.get("error").is_none(), "{reply}");
    assert_eq!(reply["id"], 41);
    assert_eq!(reply["result"]["id"], "created");
    assert_eq!(take_log(&host), ["restore", "create"]);
    host.create_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        dispatch(&state, 42, "create_session", &args).await,
        json!({"id": 42, "error": "fake create failure"})
    );
    assert_eq!(take_log(&host), ["restore", "create"]);
}

#[tokio::test]
async fn constructor_is_lazy_optional_absence_and_required_state_at_use() {
    let app = crate::test_support::test_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let (fixture, _, _, _) = fixture(None, None);
    let state = WsState::new(
        fixture.session_mgr,
        fixture.pty_mgr,
        fixture.settings,
        fixture.broadcaster,
        app.handle().clone(),
    );
    assert!(state.operations.restore().is_none());
    assert!(state.operations.purge_guard().is_none());
    assert!(state.operations.response_close().is_none());
    assert_eq!(
        dispatch(&state, 3, "list_sessions", &json!({})).await,
        json!({"id": 3, "result": []})
    );
    for command in [
        "get_active_session",
        "drain_session_warnings",
        "list_detached_sessions",
    ] {
        let failure = std::panic::AssertUnwindSafe(dispatch(&state, 4, command, &json!({})))
            .catch_unwind()
            .await;
        assert!(
            failure.is_err(),
            "required state must still panic at use: {command}"
        );
    }
    let warnings = crate::session::warnings::new_session_warning_state();
    app.manage(warnings.clone());
    assert!(Arc::ptr_eq(state.operations.warnings(), &warnings));
    assert_eq!(
        dispatch(&state, 5, "drain_session_warnings", &json!({})).await,
        json!({"id": 5, "result": []})
    );
    let restore = Arc::new(crate::app_state::RestoreInProgress(AtomicBool::new(true)));
    app.manage(restore.clone());
    assert!(Arc::ptr_eq(state.operations.restore().unwrap(), &restore));
    assert_eq!(
        dispatch(&state, 6, "list_sessions", &json!({})).await,
        json!({"id": 6, "error": "selectionCoordinatorBusy"})
    );
    restore.0.store(false, Ordering::SeqCst);
    let tracker = crate::pty::manager::ResponseCloseState::default();
    app.manage(tracker);
    assert!(std::ptr::eq(
        state.operations.response_close().unwrap(),
        app.state::<crate::pty::manager::ResponseCloseState>()
            .inner()
    ));
}

#[test]
fn publication_order_isolated_process() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "commands::web::tests::publication_order_child",
            "--test-threads=1",
        ])
        .env("AC_P07_PUBLICATION_FIXTURE", &dir)
        .env("AGENTSCOMMANDER_CONFIG_DIR", &dir)
        .env("AGENTSCOMMANDER_TEST_CONFIG_DIR", &dir)
        .stdin(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "publication child: {status}");
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("publication child timed out");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[tokio::test]
async fn publication_order_child() {
    use tauri::Listener;
    let Some(path) = std::env::var_os("AC_P07_PUBLICATION_FIXTURE") else {
        return;
    };
    let path = std::path::PathBuf::from(path).canonicalize().unwrap();
    assert_eq!(
        crate::config::config_dir().unwrap().canonicalize().unwrap(),
        path
    );
    let app = crate::test_support::test_builder()
        .manage(crate::pty::manager::ResponseCloseState::default())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let (fixture, _, _, _) = fixture(None, None);
    let state = WsState::new(
        fixture.session_mgr,
        fixture.pty_mgr,
        fixture.settings,
        fixture.broadcaster,
        app.handle().clone(),
    );
    let initial = state.settings.read().await.clone();
    crate::config::settings::save_settings(&initial).unwrap();
    let mut next = initial;
    next.room_idle_confirmation_seconds = if next.room_idle_confirmation_seconds == 30 {
        60
    } else {
        30
    };
    let expected = next.room_idle_confirmation_seconds;
    let observed = Arc::new(Mutex::new(Vec::new()));
    let callbacks = observed.clone();
    let settings = state.settings.clone();
    let file = crate::config::settings::settings_fixture_path(&path);
    app.listen_any("room_idle_confirmation_updated", move |_| {
        let published = settings
            .try_read()
            .expect("settings published before event");
        assert_eq!(published.room_idle_confirmation_seconds, expected);
        let disk: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(disk["roomIdleConfirmationSeconds"], expected);
        callbacks.lock().unwrap().push(expected);
    });
    let reply = dispatch(&state, 51, "update_settings", &json!({"newSettings": next})).await;
    assert_eq!(reply, json!({"id": 51, "result": null}));
    assert_eq!(*observed.lock().unwrap(), [expected]);
}

#[tokio::test]
async fn ws_and_inner_describe_match() {
    let (plain, host, backend, _) = fixture(None, None);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_string_lossy().to_string();
    let args = json!({"agentId": "claude", "replicaPath": path});
    let unavailable = dispatch(&plain, 1, "describe_preflight_target", &args).await;
    let expected = json!({"id": 1, "error": "Preflight tests are unavailable."});
    assert_eq!(unavailable, expected);

    let preflight = Arc::new(crate::commands::session::PreflightState::default());
    let operations = Arc::new(TestOperations {
        log: host.log.clone(),
        pty: host.pty.clone(),
        restore: None,
        purge: None,
        create_fails: AtomicBool::new(false),
        preflight: Some(preflight.clone()),
    });
    let state = WsState {
        operations: operations.clone(),
        desktop_events: operations,
        ..plain
    };
    let deps = crate::commands::session::PreflightTestDeps {
        settings: state.settings.clone(),
        session_mgr: state.session_mgr.clone(),
        pty_mgr: state.pty_mgr.clone(),
        state: preflight.clone(),
    };
    let inner = crate::commands::session::describe_preflight_target_inner(
        &deps,
        "claude".to_string(),
        None,
        path.clone(),
        None,
    )
    .await
    .expect("describe");
    let ws = dispatch(&state, 2, "describe_preflight_target", &args).await;
    assert_eq!(
        ws,
        json!({"id": 2, "result": serde_json::to_value(inner).unwrap()})
    );

    let replica = replica_fixture(folder.path());
    let agent: crate::config::settings::AgentConfig = serde_json::from_value(json!({
        "id": "claude", "label": "Fake", "command": "fake-cli", "color": "#000000"
    }))
    .expect("agent row");
    let cfg = AppSettings {
        agents: vec![agent],
        ..AppSettings::default()
    };
    let state = WsState {
        settings: new_settings_state(cfg),
        ..state
    };
    let deps = crate::commands::session::PreflightTestDeps {
        settings: state.settings.clone(),
        ..deps
    };
    let lettered = json!({"agentId": "claude", "replicaPath": replica, "profileLetter": "Z"});
    let inner = crate::commands::session::describe_preflight_target_inner(
        &deps,
        "claude".to_string(),
        Some("Z".to_string()),
        replica.clone(),
        None,
    )
    .await
    .expect("describe");
    let reason = inner.unavailable_reason.clone().expect("letter mismatch");
    assert!(reason.ends_with("not Profile Z."), "{reason}");
    let ws = dispatch(&state, 4, "describe_preflight_target", &lettered).await;
    assert_eq!(
        ws,
        json!({"id": 4, "result": serde_json::to_value(inner).unwrap()})
    );

    ws_preflight_draft_parity(&state, &deps, &backend, &replica, &path).await;
    assert!(take_log(&host)
        .iter()
        .all(|entry| !entry.starts_with("event:")));
    assert!(state
        .session_mgr
        .read()
        .await
        .list_sessions()
        .await
        .is_empty());

    let unknown = crate::commands::session::get_preflight_test_inner(&preflight, "nope");
    let ws = dispatch(&state, 3, "get_preflight_test", &json!({"runId": "nope"})).await;
    assert_eq!(ws, json!({"id": 3, "error": unknown.unwrap_err()}));
}

/// A temp project whose `wg-1-team/__agent_dev-one` replica passes the agent-folder check.
fn replica_fixture(root: &std::path::Path) -> String {
    let ac = root.join("project").join(".ac");
    let replica = ac.join("wg-1-team").join("__agent_dev-one");
    for dir in [
        ac.join("_team_team"),
        ac.join("_agent_dev-one"),
        replica.clone(),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let team = r#"{"agents":["../_agent_dev-one"],"coordinator":"../_agent_dev-one"}"#;
    std::fs::write(ac.join("_team_team").join("config.json"), team).unwrap();
    let identity = r#"{"identity":"../../_agent_dev-one"}"#;
    std::fs::write(replica.join("config.json"), identity).unwrap();
    replica.to_string_lossy().into_owned()
}

/// #3832 - finished run snapshot without its generated id and timings.
async fn finished_run(deps: &crate::commands::session::PreflightTestDeps, run_id: &str) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let snapshot = crate::commands::session::get_preflight_test_inner(&deps.state, run_id);
        let mut value = serde_json::to_value(snapshot.expect("known run")).unwrap();
        if value["phase"] == "finished" {
            value.as_object_mut().unwrap().remove("runId");
            for report in value["stages"].as_array_mut().unwrap() {
                report.as_object_mut().unwrap().remove("durationMs");
            }
            return value;
        }
        assert!(std::time::Instant::now() < deadline, "{value}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// #3832 - list, draft describe and a real draft run match the shared core over WS.
async fn ws_preflight_draft_parity(
    state: &WsState,
    deps: &crate::commands::session::PreflightTestDeps,
    backend: &TestBackend,
    replica: &str,
    path: &str,
) {
    use crate::commands::session::PreflightTestDraft;
    ws_preflight_list_parity(state, deps, replica, path).await;

    let script = if cfg!(windows) {
        "cmd.exe /D /C \"exit 0\""
    } else {
        "sh -c \"exit 0\""
    };
    let stage = json!({"command": script, "timeoutSeconds": 5});
    let draft = json!({"codingAgent": stage, "profiles": {}});
    let typed: PreflightTestDraft = serde_json::from_value(draft.clone()).unwrap();
    let drafted = json!({"agentId": "claude", "replicaPath": replica, "draft": draft});
    let revision = ws_preflight_describe_parity(state, deps, replica, &drafted, &typed).await;

    let mut start = drafted.clone();
    start["settingsRevision"] = revision.clone().into();
    ws_preflight_run_parity(state, deps, backend, replica, &start, revision, typed).await;
    ws_preflight_malformed_drafts_rejected(state, &start, &stage).await;
    assert_eq!(backend.preflight.lock().unwrap().len(), 2);
}

/// #3832 - target listing over WS matches the shared core.
async fn ws_preflight_list_parity(
    state: &WsState,
    deps: &crate::commands::session::PreflightTestDeps,
    replica: &str,
    path: &str,
) {
    use crate::commands::session::list_preflight_test_targets_inner;
    let candidates = vec![replica.to_string(), replica.to_string(), path.to_string()];
    let list_args = json!({"agentId": "claude", "replicaPaths": candidates});
    let claude = "claude".to_string();
    let inner = list_preflight_test_targets_inner(deps, claude, candidates.clone()).await;
    let inner = inner.expect("list");
    assert_eq!(inner.len(), 1);
    let ws = dispatch(state, 5, "list_preflight_test_targets", &list_args).await;
    assert_eq!(
        ws,
        json!({"id": 5, "result": serde_json::to_value(inner).unwrap()})
    );
}

/// #3832 - saved and draft describe over WS match the shared core; returns the
/// draft's settings revision.
async fn ws_preflight_describe_parity(
    state: &WsState,
    deps: &crate::commands::session::PreflightTestDeps,
    replica: &str,
    drafted: &Value,
    typed: &crate::commands::session::PreflightTestDraft,
) -> String {
    use crate::commands::session::describe_preflight_target_inner;
    let claude = || "claude".to_string();
    let replica = replica.to_string();
    let inner = describe_preflight_target_inner(deps, claude(), None, replica.clone(), None);
    let saved = serde_json::to_value(inner.await.expect("describe")).unwrap();
    let mut null_draft = drafted.clone();
    null_draft["draft"] = Value::Null;
    let ws = dispatch(state, 6, "describe_preflight_target", &null_draft).await;
    assert_eq!(ws, json!({"id": 6, "result": saved}));
    let typed_draft = Some(typed.clone());
    let inner = describe_preflight_target_inner(deps, claude(), None, replica, typed_draft);
    let inner = inner.await.expect("describe");
    assert_eq!(inner.stages.len(), 1);
    let ws = dispatch(state, 7, "describe_preflight_target", drafted).await;
    assert_eq!(
        ws,
        json!({"id": 7, "result": serde_json::to_value(&inner).unwrap()})
    );
    inner.settings_revision
}

/// #3832 - a real draft run over WS finishes like the same run started in the core.
async fn ws_preflight_run_parity(
    state: &WsState,
    deps: &crate::commands::session::PreflightTestDeps,
    backend: &TestBackend,
    replica: &str,
    start: &Value,
    revision: String,
    typed: crate::commands::session::PreflightTestDraft,
) {
    use crate::commands::session::{start_preflight_test_inner, PreflightTestDeps};
    let ws = dispatch(state, 8, "start_preflight_test", start).await;
    let run_id = ws["result"].as_str().expect("run id").to_string();
    let via_ws = finished_run(deps, &run_id).await;
    assert_eq!(via_ws["outcome"], "passed", "{via_ws}");
    let deps_again = PreflightTestDeps {
        settings: deps.settings.clone(),
        session_mgr: deps.session_mgr.clone(),
        pty_mgr: deps.pty_mgr.clone(),
        state: deps.state.clone(),
    };
    let claude = "claude".to_string();
    let replica = replica.to_string();
    let started =
        start_preflight_test_inner(deps_again, claude, None, replica, revision, Some(typed));
    let run_id = started.await.expect("inner start");
    assert_eq!(finished_run(deps, &run_id).await, via_ws);
    let requests = backend.preflight.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|r| r.args.join(" ").contains("exit 0")));
}

/// #3832 - malformed drafts and target lists are rejected over WS.
async fn ws_preflight_malformed_drafts_rejected(state: &WsState, start: &Value, stage: &Value) {
    let malformed = [
        (
            "describe_preflight_target",
            json!({"codingAgent": stage, "profiles": {}, "x": 1}),
        ),
        (
            "describe_preflight_target",
            json!({"codingAgent": {"command": null}, "profiles": {}}),
        ),
        ("start_preflight_test", json!("draft")),
        (
            "start_preflight_test",
            json!({"codingAgent": stage, "profiles": {"a": stage}}),
        ),
    ];
    for (index, (cmd, bad)) in malformed.into_iter().enumerate() {
        let mut args = start.clone();
        args["draft"] = bad;
        let reply = dispatch(state, 9, cmd, &args).await;
        assert!(reply["error"].is_string(), "draft {index}: {reply}");
        let error = reply["error"].as_str().unwrap_or_default();
        assert!(
            index != 2 || error.starts_with("Invalid field draft"),
            "{reply}"
        );
    }
    for bad in [
        json!({"agentId": "claude"}),
        json!({"agentId": "claude", "replicaPaths": "x"}),
    ] {
        let reply = dispatch(state, 10, "list_preflight_test_targets", &bad).await;
        assert!(reply["error"].is_string(), "{reply}");
    }
    let numbers = json!({"agentId": "claude", "replicaPaths": [1]});
    let reply = dispatch(state, 11, "list_preflight_test_targets", &numbers).await;
    assert!(reply["error"].is_string(), "{reply}");
}
