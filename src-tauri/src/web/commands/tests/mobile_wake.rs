use super::{dispatch, test_agent, ws_state_for_mobile_wake};
use crate::config::settings::AppSettings;
use crate::errors::AppError;
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::pty::context_scrape::{
    ContextEventSink, ContextPatternSource, ContextPersistSink, ContextSample, ContextSampleSink,
    ContextScraper, ContextUsagePayload, ScreenRowsRead, ScreenRowsSource,
};
use crate::pty::idle_detector::IdleDetector;
use crate::pty::input_route::BackendWriteAuthority;
use crate::pty::manager::PtyManager;
use crate::pty::output::{PtyScreenSnapshot, SessionIoFanout, UI_HISTORY_REPLAY_PROLOGUE};
use crate::session::selection::SelectionCoordinator;
use crate::web::broadcast::WsOutMsg;
use crate::web::commands::WsState;
use futures::future::BoxFuture;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use uuid::Uuid;

#[derive(Default)]
struct MockMobilePtyBackend {
    live: Mutex<HashSet<Uuid>>,
    snapshots: Mutex<HashMap<Uuid, PtyScreenSnapshot>>,
}

impl MockMobilePtyBackend {
    fn seed_snapshot(&self, id: Uuid, snapshot: PtyScreenSnapshot) {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id);
        self.snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, snapshot);
    }
}

impl PtyBackend for MockMobilePtyBackend {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn spawn(&self, spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), AppError>> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(spec.id);
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _authority: &BackendWriteAuthority,
        _id: Uuid,
        _data: &[u8],
    ) -> Result<(), AppError> {
        Ok(())
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), AppError> {
        Ok(())
    }

    fn kill(&self, id: Uuid) -> Result<(), AppError> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        Ok(())
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&id)
    }

    fn get_screen_snapshot(&self, id: Uuid) -> Option<PtyScreenSnapshot> {
        self.snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id)
            .cloned()
    }

    fn get_pty_size(&self, id: Uuid) -> Option<(u16, u16)> {
        self.has_session(id).then_some((30, 120))
    }

    fn get_screen_rows(&self, _id: Uuid) -> ScreenRowsRead {
        ScreenRowsRead::Unavailable
    }

    fn register_response_watcher(
        &self,
        _session_id: Uuid,
        _request_id: String,
        _response_dir: PathBuf,
    ) {
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

struct SeededContextSource {
    session_id: Uuid,
    line: String,
}

impl ScreenRowsSource for SeededContextSource {
    fn get_screen_rows(&self, id: Uuid) -> ScreenRowsRead {
        if id == self.session_id {
            ScreenRowsRead::Rows(vec![self.line.clone()])
        } else {
            ScreenRowsRead::Unavailable
        }
    }
}

struct StaticPatternSource;

impl ContextPatternSource for StaticPatternSource {
    fn patterns(&self) -> BoxFuture<'_, Option<HashMap<String, String>>> {
        Box::pin(async {
            Some(HashMap::from([(
                "claude".to_string(),
                r"Context (\d{1,3})%".to_string(),
            )]))
        })
    }
}

struct NoopContextSinks;

impl ContextEventSink for NoopContextSinks {
    fn emit(&self, _payload: ContextUsagePayload) {}
}

impl ContextSampleSink for NoopContextSinks {
    fn observe(&self, _sample: ContextSample) {}
}

impl ContextPersistSink for NoopContextSinks {
    fn commit(&self, _changed: Vec<(Uuid, Option<u8>)>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

async fn build_seeded_scraper(session_id: Uuid, percent: u8) -> Arc<ContextScraper> {
    let rows = Arc::new(SeededContextSource {
        session_id,
        line: format!("Context {percent}%"),
    });
    let sinks = Arc::new(NoopContextSinks);
    let scraper = ContextScraper::new(
        rows,
        Arc::new(StaticPatternSource),
        Arc::clone(&sinks) as Arc<dyn ContextEventSink>,
        Arc::clone(&sinks) as Arc<dyn ContextSampleSink>,
        sinks,
    );
    scraper.register_session(session_id, "claude".to_string());
    scraper.tick().await;
    scraper
}

fn require_ok_result<'a>(response: &'a Value, label: &str) -> &'a Value {
    assert!(
        response.get("error").is_none(),
        "{label} failed: {response}"
    );
    &response["result"]
}

fn parse_session_id(result: &Value, label: &str) -> Uuid {
    let id = result["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{label} missing id: {result}"));
    Uuid::parse_str(id).unwrap_or_else(|e| panic!("{label} invalid uuid {id}: {e}"))
}

async fn active_selection_id(coordinator: &SelectionCoordinator) -> Option<Uuid> {
    coordinator
        .snapshot()
        .await
        .expect("selection coordinator snapshot")
        .id()
}

async fn assert_error_contains(state: &WsState, cmd: &str, args: &Value, needle: &str) {
    let response = dispatch(state, 99, cmd, args).await;
    let error = response["error"]
        .as_str()
        .unwrap_or_else(|| panic!("{cmd}({args}) unexpectedly succeeded: {response}"));
    assert!(
        error.contains(needle),
        "{cmd}({args}) error {error:?} did not contain {needle:?}"
    );
}

#[tokio::test]
async fn unmanaged_telegram_scraper_and_non_broadcast_screen_snapshot() {
    let backend = Arc::new(MockMobilePtyBackend::default());
    let (state, mut rx, _coordinator, telegram) = ws_state_for_mobile_wake(
        AppSettings::default(),
        Arc::clone(&backend) as Arc<dyn PtyBackend>,
        false,
        None,
    );
    assert!(telegram.is_none());

    let bridges = dispatch(&state, 1, "telegram_list_bridges", &json!({})).await;
    assert_eq!(bridges, json!({ "id": 1, "result": [] }));

    let unknown_id = Uuid::new_v4();
    let context = dispatch(
        &state,
        2,
        "get_session_context",
        &json!({ "sessionId": unknown_id.to_string() }),
    )
    .await;
    assert_eq!(context, json!({ "id": 2, "result": null }));

    let root_err = dispatch(&state, 3, "create_root_agent_session", &json!({})).await;
    assert_eq!(
        root_err,
        json!({ "id": 3, "error": "telegramBridgeUnavailable" })
    );

    let missing_snap = dispatch(
        &state,
        4,
        "get_screen_snapshot",
        &json!({ "sessionId": unknown_id.to_string() }),
    )
    .await;
    assert_eq!(missing_snap, json!({ "id": 4, "result": null }));
    assert!(rx.try_recv().is_err());

    let seeded_id = Uuid::new_v4();
    let frame = b"mobile-frame".to_vec();
    backend.seed_snapshot(
        seeded_id,
        PtyScreenSnapshot {
            data: frame.clone(),
            rows: 24,
            cols: 80,
            sequence: 7,
        },
    );
    state
        .pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_route(seeded_id, SessionBackendKind::LocalProcess);

    let snap = dispatch(
        &state,
        5,
        "get_screen_snapshot",
        &json!({ "sessionId": seeded_id.to_string() }),
    )
    .await;
    assert_eq!(
        snap,
        json!({
            "id": 5,
            "result": {
                "sessionId": seeded_id.to_string(),
                "data": frame,
                "rows": 24,
                "cols": 80,
                "sequence": 7,
            }
        })
    );
    assert!(
        rx.try_recv().is_err(),
        "get_screen_snapshot must remain per-client with zero WS broadcast"
    );

    // Non-vacuity probe: prove `rx` actually receives PTY broadcasts from `subscribe_session`.
    let subscribed = dispatch(
        &state,
        6,
        "subscribe_session",
        &json!({ "sessionId": seeded_id.to_string() }),
    )
    .await;
    assert_eq!(
        subscribed,
        json!({ "id": 6, "result": { "rows": 24, "cols": 80 } })
    );
    assert!(
        matches!(rx.try_recv(), Ok(WsOutMsg::Binary(_))),
        "subscribe_session must broadcast binary replay to the sibling WS receiver"
    );
}

#[tokio::test]
async fn populated_bridges_context_and_strict_optional_field_validation() {
    let seeded_context_id = Uuid::new_v4();
    let scraper = build_seeded_scraper(seeded_context_id, 64).await;
    let backend = Arc::new(MockMobilePtyBackend::default());
    let (state, _rx, _coordinator, telegram) =
        ws_state_for_mobile_wake(AppSettings::default(), backend, true, Some(scraper));

    let bridge_session_id = Uuid::new_v4();
    telegram
        .expect("managed telegram state")
        .lock()
        .await
        .insert_test_bridge(bridge_session_id, "bot-mobile");

    let bridges = dispatch(&state, 10, "telegram_list_bridges", &json!({})).await;
    let list = require_ok_result(&bridges, "telegram_list_bridges")
        .as_array()
        .expect("bridges array");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["botId"], json!("bot-mobile"));
    assert_eq!(list[0]["sessionId"], json!(bridge_session_id.to_string()));

    let reading = dispatch(
        &state,
        11,
        "get_session_context",
        &json!({ "sessionId": seeded_context_id.to_string() }),
    )
    .await;
    assert_eq!(reading, json!({ "id": 11, "result": 64 }));

    let unseeded = dispatch(
        &state,
        12,
        "get_session_context",
        &json!({ "sessionId": Uuid::new_v4().to_string() }),
    )
    .await;
    assert_eq!(unseeded, json!({ "id": 12, "result": null }));

    assert_wrong_type_rejections(&state, bridge_session_id).await;
}

async fn assert_wrong_type_rejections(state: &WsState, valid_id: Uuid) {
    let id = valid_id.to_string();
    let cases = [
        (
            "create_session",
            json!({ "activateAfter": "no" }),
            "Invalid field activateAfter",
        ),
        (
            "create_session",
            json!({ "skipAutoResume": 1 }),
            "Invalid field skipAutoResume",
        ),
        (
            "create_session",
            json!({ "gitRepos": 123 }),
            "Invalid field gitRepos",
        ),
        (
            "create_session",
            json!({ "agentId": 42 }),
            "Invalid field agentId",
        ),
        (
            "create_session",
            json!({ "requestedProfile": true }),
            "Invalid field requestedProfile",
        ),
        (
            "create_session",
            json!({ "sessionName": [] }),
            "Invalid field sessionName",
        ),
        ("restart_session", json!({ "id": "not-a-uuid" }), "invalid"),
        (
            "restart_session",
            json!({ "id": id, "activateAfter": "no" }),
            "Invalid field activateAfter",
        ),
        (
            "restart_session",
            json!({ "id": id, "skipAutoResume": 1 }),
            "Invalid field skipAutoResume",
        ),
        (
            "restart_session",
            json!({ "id": id, "agentId": 42 }),
            "Invalid field agentId",
        ),
        (
            "restart_session",
            json!({ "id": id, "requestedProfile": 7 }),
            "Invalid field requestedProfile",
        ),
        (
            "create_root_agent_session",
            json!({ "activateAfter": "no" }),
            "Invalid field activateAfter",
        ),
        (
            "create_root_agent_session",
            json!({ "agentId": 42 }),
            "Invalid field agentId",
        ),
        (
            "create_root_agent_session",
            json!({ "requestedProfile": false }),
            "Invalid field requestedProfile",
        ),
        (
            "get_session_context",
            json!({ "sessionId": "not-a-uuid" }),
            "invalid",
        ),
        (
            "get_screen_snapshot",
            json!({ "sessionId": "not-a-uuid" }),
            "invalid",
        ),
    ];
    for (cmd, args, needle) in cases {
        assert_error_contains(state, cmd, &args, needle).await;
    }
}

async fn assert_temp_rooms_populated(state: &WsState, config_dir: &Path) {
    std::fs::create_dir(config_dir.join("temp-room-tr01")).expect("create tr01");
    std::fs::create_dir(config_dir.join("temp-room-tr02")).expect("create tr02");
    let response = dispatch(state, 20, "list_temp_rooms", &json!({})).await;
    let rooms = require_ok_result(&response, "list_temp_rooms")
        .as_array()
        .expect("temp rooms array");
    let names: Vec<&str> = rooms
        .iter()
        .map(|room| room["name"].as_str().expect("room name"))
        .collect();
    assert_eq!(names, vec!["temp-room-tr01", "temp-room-tr02"]);
}

struct WakeFixtureIds {
    desktop_id: Uuid,
    mobile_restarted_id: Uuid,
    repo_id: Uuid,
    root_id: Uuid,
}

async fn assert_create_auto_select_parity_from_none(
    state: &WsState,
    coordinator: &SelectionCoordinator,
    mobile_cwd: &str,
) {
    assert_eq!(active_selection_id(coordinator).await, None);

    // Positive control: activateAfter=false keeps SelectionMode::None.
    let suppressed = dispatch(
        state,
        25,
        "create_session",
        &json!({ "cwd": mobile_cwd, "activateAfter": false }),
    )
    .await;
    let suppressed_id = parse_session_id(
        require_ok_result(&suppressed, "suppressed create from none"),
        "suppressed_from_none",
    );
    assert_eq!(active_selection_id(coordinator).await, None);
    let destroy = dispatch(
        state,
        26,
        "destroy_session",
        &json!({ "id": suppressed_id.to_string() }),
    )
    .await;
    require_ok_result(&destroy, "destroy suppressed_from_none");
    assert_eq!(active_selection_id(coordinator).await, None);

    // Mutation probes: omitted, true, and null auto-select from SelectionMode::None.
    for (idx, args) in [
        (27, json!({ "cwd": mobile_cwd })),
        (28, json!({ "cwd": mobile_cwd, "activateAfter": true })),
        (29, json!({ "cwd": mobile_cwd, "activateAfter": null })),
    ] {
        let resp = dispatch(state, idx, "create_session", &args).await;
        let id = parse_session_id(
            require_ok_result(&resp, "auto-select create from none"),
            "auto_select_from_none",
        );
        assert_eq!(active_selection_id(coordinator).await, Some(id));
        let destroy = dispatch(
            state,
            idx + 100,
            "destroy_session",
            &json!({ "id": id.to_string() }),
        )
        .await;
        require_ok_result(&destroy, "destroy auto_select_from_none");
        assert_eq!(active_selection_id(coordinator).await, None);
    }
}

async fn assert_non_disruptive_session_and_restart(
    state: &WsState,
    coordinator: &SelectionCoordinator,
    desktop_cwd: &str,
    mobile_cwd: &str,
) -> (Uuid, Uuid, Uuid) {
    let desktop_resp = dispatch(
        state,
        30,
        "create_session",
        &json!({ "cwd": desktop_cwd, "sessionName": "Desktop" }),
    )
    .await;
    let desktop_id = parse_session_id(
        require_ok_result(&desktop_resp, "desktop create_session"),
        "desktop",
    );
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));

    let bg_create = dispatch(
        state,
        31,
        "create_session",
        &json!({
            "cwd": mobile_cwd,
            "sessionName": "MobileBg",
            "gitRepos": null,
            "skipAutoResume": null,
            "requestedProfile": null,
            "activateAfter": false,
        }),
    )
    .await;
    let mobile_id = parse_session_id(
        require_ok_result(&bg_create, "bg create_session"),
        "mobile_bg",
    );
    assert_ne!(mobile_id, desktop_id);
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));

    let repo_create = dispatch(
        state,
        32,
        "create_session",
        &json!({
            "cwd": mobile_cwd,
            "sessionName": "MobileRepo",
            "gitRepos": [{ "label": "AgentsCommander", "sourcePath": mobile_cwd }],
            "skipAutoResume": false,
            "activateAfter": false,
        }),
    )
    .await;
    let repo_result = require_ok_result(&repo_create, "repo create_session");
    assert_eq!(
        repo_result["gitRepos"][0]["label"],
        json!("AgentsCommander")
    );
    let repo_id = parse_session_id(repo_result, "mobile_repo");
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));

    let bg_restart = dispatch(
        state,
        33,
        "restart_session",
        &json!({
            "id": mobile_id.to_string(),
            "agentId": null,
            "requestedProfile": null,
            "skipAutoResume": null,
            "activateAfter": false,
        }),
    )
    .await;
    let mobile_restarted_id = parse_session_id(
        require_ok_result(&bg_restart, "bg restart_session"),
        "mobile_restarted",
    );
    assert_ne!(mobile_restarted_id, mobile_id);
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));
    (desktop_id, mobile_restarted_id, repo_id)
}

async fn assert_non_disruptive_root_agent(
    state: &WsState,
    coordinator: &SelectionCoordinator,
    backend: &MockMobilePtyBackend,
    desktop_id: Uuid,
) -> Uuid {
    // Fresh create branch of create_root_agent_session with activateAfter: false.
    let bg_root = dispatch(
        state,
        34,
        "create_root_agent_session",
        &json!({
            "agentId": null,
            "requestedProfile": null,
            "activateAfter": false,
        }),
    )
    .await;
    let bg_root_result = require_ok_result(&bg_root, "bg root create");
    assert_eq!(bg_root_result["isRootAgent"], json!(true));
    let root_id = parse_session_id(bg_root_result, "bg_root");
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));

    // Live-reuse branch of create_root_agent_session with activateAfter: false.
    let bg_root_reuse = dispatch(
        state,
        35,
        "create_root_agent_session",
        &json!({ "activateAfter": false }),
    )
    .await;
    let reused_id = parse_session_id(
        require_ok_result(&bg_root_reuse, "bg root reuse"),
        "bg_root_reuse",
    );
    assert_eq!(reused_id, root_id);
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));

    // Dormant-wake branch of create_root_agent_session with activateAfter: false.
    state.session_mgr.read().await.mark_exited(root_id, 0).await;
    backend.kill(root_id).expect("kill root mock pty");
    let bg_root_wake = dispatch(
        state,
        36,
        "create_root_agent_session",
        &json!({ "activateAfter": false }),
    )
    .await;
    let woken_root_id = parse_session_id(
        require_ok_result(&bg_root_wake, "bg root wake"),
        "bg_root_wake",
    );
    assert_ne!(woken_root_id, root_id);
    assert_eq!(active_selection_id(coordinator).await, Some(desktop_id));
    woken_root_id
}

async fn assert_non_disruptive_wake_flows(
    state: &WsState,
    coordinator: &SelectionCoordinator,
    backend: &MockMobilePtyBackend,
    desktop_cwd: &str,
    mobile_cwd: &str,
) -> WakeFixtureIds {
    assert_create_auto_select_parity_from_none(state, coordinator, mobile_cwd).await;
    let (desktop_id, mobile_restarted_id, repo_id) =
        assert_non_disruptive_session_and_restart(state, coordinator, desktop_cwd, mobile_cwd)
            .await;
    let root_id = assert_non_disruptive_root_agent(state, coordinator, backend, desktop_id).await;
    WakeFixtureIds {
        desktop_id,
        mobile_restarted_id,
        repo_id,
        root_id,
    }
}

async fn assert_activating_wake_flows(
    state: &WsState,
    coordinator: &SelectionCoordinator,
    ids: &WakeFixtureIds,
) {
    let r1_resp = dispatch(
        state,
        43,
        "restart_session",
        &json!({ "id": ids.mobile_restarted_id.to_string() }),
    )
    .await;
    let r1_id = parse_session_id(
        require_ok_result(&r1_resp, "fg restart_session omitted"),
        "fg_restart_omitted",
    );
    assert_eq!(active_selection_id(coordinator).await, Some(r1_id));

    let r2_resp = dispatch(
        state,
        44,
        "restart_session",
        &json!({ "id": ids.repo_id.to_string(), "activateAfter": true }),
    )
    .await;
    let r2_id = parse_session_id(
        require_ok_result(&r2_resp, "fg restart_session true"),
        "fg_restart_true",
    );
    assert_eq!(active_selection_id(coordinator).await, Some(r2_id));

    let r3_resp = dispatch(
        state,
        45,
        "restart_session",
        &json!({ "id": r1_id.to_string(), "activateAfter": null }),
    )
    .await;
    let r3_id = parse_session_id(
        require_ok_result(&r3_resp, "fg restart_session null"),
        "fg_restart_null",
    );
    assert_eq!(active_selection_id(coordinator).await, Some(r3_id));

    for (idx, args) in [
        (46, json!({})),
        (47, json!({ "activateAfter": true })),
        (48, json!({ "activateAfter": null })),
    ] {
        let sw = dispatch(
            state,
            idx + 100,
            "switch_session",
            &json!({ "id": ids.desktop_id.to_string() }),
        )
        .await;
        require_ok_result(&sw, "switch_session back to desktop");
        assert_eq!(active_selection_id(coordinator).await, Some(ids.desktop_id));
        let resp = dispatch(state, idx, "create_root_agent_session", &args).await;
        let id = parse_session_id(require_ok_result(&resp, "fg root session"), "fg_root");
        assert_eq!(id, ids.root_id);
        assert_eq!(active_selection_id(coordinator).await, Some(ids.root_id));
    }
}

#[tokio::test]
async fn temp_rooms_and_non_disruptive_mobile_wake_selection_parity() {
    const NAME: &str = concat!(
        module_path!(),
        "::temp_rooms_and_non_disruptive_mobile_wake_selection_parity"
    );
    const CASES: [&str; 1] = ["wake-selection-and-temp-rooms"];
    let Some(scenario) = crate::test_support::case_child(NAME, &CASES) else {
        for scenario in CASES {
            crate::test_support::run_case(NAME, scenario, Vec::new(), |_| {});
        }
        return;
    };

    let config_dir = crate::config::config_dir().expect("isolated config_dir");
    let configured = std::env::var_os("AGENTSCOMMANDER_TEST_CONFIG_DIR")
        .expect("AGENTSCOMMANDER_TEST_CONFIG_DIR");
    assert_eq!(
        config_dir.canonicalize().expect("canonical config_dir"),
        Path::new(&configured)
            .canonicalize()
            .expect("canonical test config_dir")
    );

    let desktop_dir = config_dir.join("desktop-work");
    let mobile_dir = config_dir.join("mobile-work");
    std::fs::create_dir_all(&desktop_dir).expect("create desktop dir");
    std::fs::create_dir_all(&mobile_dir).expect("create mobile dir");
    let desktop_cwd = desktop_dir.to_string_lossy().to_string();
    let mobile_cwd = mobile_dir.to_string_lossy().to_string();

    let settings = AppSettings {
        default_shell: "test-shell".to_string(),
        default_shell_args: Vec::new(),
        agents: vec![test_agent("claude")],
        ..AppSettings::default()
    };
    let backend = Arc::new(MockMobilePtyBackend::default());
    let (state, _rx, coordinator, _telegram) = ws_state_for_mobile_wake(
        settings,
        Arc::clone(&backend) as Arc<dyn PtyBackend>,
        true,
        None,
    );

    assert_temp_rooms_populated(&state, &config_dir).await;
    let ids = assert_non_disruptive_wake_flows(
        &state,
        &coordinator,
        backend.as_ref(),
        &desktop_cwd,
        &mobile_cwd,
    )
    .await;
    assert_activating_wake_flows(&state, &coordinator, &ids).await;
    crate::test_support::case_done(NAME, scenario);
}

struct FanoutProbeBackend {
    fanout: SessionIoFanout,
    pty_mgr: OnceLock<Weak<Mutex<PtyManager>>>,
}

impl FanoutProbeBackend {
    fn new() -> Self {
        let senders = Arc::new(Mutex::new(HashMap::new()));
        let idle = IdleDetector::new(|_| {}, |_| {});
        Self {
            fanout: SessionIoFanout::new(senders, idle, None),
            pty_mgr: OnceLock::new(),
        }
    }
}

impl PtyBackend for FanoutProbeBackend {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn spawn(&self, _spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), AppError>> {
        Box::pin(async { Ok(()) })
    }

    fn write(&self, _: &BackendWriteAuthority, _: Uuid, _: &[u8]) -> Result<(), AppError> {
        Ok(())
    }

    fn resize(&self, _: Uuid, _: u16, _: u16) -> Result<(), AppError> {
        Ok(())
    }

    fn kill(&self, _: Uuid) -> Result<(), AppError> {
        Ok(())
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.fanout.get_pty_size(id).is_some()
    }

    fn get_screen_snapshot(&self, id: Uuid) -> Option<PtyScreenSnapshot> {
        self.fanout.get_screen_snapshot(id)
    }

    fn get_replay_snapshot(&self, id: Uuid) -> Option<PtyScreenSnapshot> {
        let mgr = self.pty_mgr.get().and_then(Weak::upgrade).expect("pty_mgr");
        assert!(
            mgr.try_lock().is_ok(),
            "PtyManager lock must be dropped before get_replay_snapshot"
        );
        self.fanout.get_replay_snapshot(id)
    }

    fn get_pty_size(&self, id: Uuid) -> Option<(u16, u16)> {
        self.fanout.get_pty_size(id)
    }

    fn get_screen_rows(&self, _: Uuid) -> ScreenRowsRead {
        ScreenRowsRead::Unavailable
    }

    fn register_response_watcher(&self, _: Uuid, _: String, _: PathBuf) {}

    fn terminate_job_for_session(&self, _: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

fn json_bytes(result: &Value, label: &str) -> Vec<u8> {
    result["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{label} missing data array: {result}"))
        .iter()
        .map(|b| u8::try_from(b.as_u64().expect("byte")).expect("u8 byte"))
        .collect()
}

#[tokio::test]
async fn get_replay_snapshot_dispatches_real_history_drops_pty_mgr_lock_and_never_broadcasts() {
    let backend = Arc::new(FanoutProbeBackend::new());
    let (state, mut rx, _coordinator, _telegram) = ws_state_for_mobile_wake(
        AppSettings::default(),
        Arc::clone(&backend) as Arc<dyn PtyBackend>,
        false,
        None,
    );
    let _ = backend.pty_mgr.set(Arc::downgrade(&state.pty_mgr));
    let id = Uuid::new_v4();
    let idle = crate::session::profile::IdleTuning::DEFAULT;
    let token = backend
        .fanout
        .register_session_for_test(id, idle, 24, 80)
        .expect("register session");
    let session_id = id.to_string();
    for index in 0..60 {
        let line = format!("ws-line-{index}\r\n");
        backend
            .fanout
            .handle_output(&token, &session_id, line.as_bytes());
    }
    state
        .pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_route(id, SessionBackendKind::LocalProcess);

    let args = json!({ "sessionId": session_id });
    let replay = dispatch(&state, 50, "get_replay_snapshot", &args).await;
    let result = require_ok_result(&replay, "get_replay_snapshot");
    assert_eq!(result["sessionId"], json!(session_id));
    assert_eq!(
        (&result["rows"], &result["cols"], &result["sequence"]),
        (&json!(24), &json!(80), &json!(60))
    );
    let data = json_bytes(result, "get_replay_snapshot");
    assert!(data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let text = String::from_utf8_lossy(&data);
    assert!(text.contains("ws-line-0\r\n") && text.contains("ws-line-59"));
    assert!(rx.try_recv().is_err(), "zero WS broadcast on replay");

    let viewport = dispatch(&state, 51, "get_screen_snapshot", &args).await;
    let vp_data = json_bytes(require_ok_result(&viewport, "viewport"), "viewport");
    assert!(!vp_data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert!(!String::from_utf8_lossy(&vp_data).contains("ws-line-0\r\n"));

    let sub = dispatch(&state, 52, "subscribe_session", &args).await;
    assert_eq!(
        sub,
        json!({ "id": 52, "result": { "rows": 24, "cols": 80 } })
    );
    assert!(matches!(rx.try_recv(), Ok(WsOutMsg::Binary(_))));

    let unknown_args = json!({ "sessionId": Uuid::new_v4().to_string() });
    let unknown = dispatch(&state, 53, "get_replay_snapshot", &unknown_args).await;
    assert_eq!(unknown, json!({ "id": 53, "result": null }));

    let bad = json!({ "sessionId": "not-a-uuid" });
    assert_error_contains(&state, "get_replay_snapshot", &bad, "invalid").await;
    assert_error_contains(&state, "get_replay_snapshot", &json!({}), "sessionId").await;
}

#[tokio::test]
async fn get_replay_snapshot_defaults_to_screen_snapshot_for_unoverridden_backends() {
    let backend = Arc::new(MockMobilePtyBackend::default());
    let (state, _rx, _coordinator, _telegram) = ws_state_for_mobile_wake(
        AppSettings::default(),
        Arc::clone(&backend) as Arc<dyn PtyBackend>,
        false,
        None,
    );
    let id = Uuid::new_v4();
    let frame = b"mock-fallback-frame".to_vec();
    backend.seed_snapshot(
        id,
        PtyScreenSnapshot {
            data: frame.clone(),
            rows: 24,
            cols: 80,
            sequence: 9,
        },
    );
    state
        .pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_route(id, SessionBackendKind::LocalProcess);

    let args = json!({ "sessionId": id.to_string() });
    let resp = dispatch(&state, 60, "get_replay_snapshot", &args).await;
    assert_eq!(
        resp,
        json!({
            "id": 60,
            "result": {
                "sessionId": id.to_string(),
                "data": frame,
                "rows": 24,
                "cols": 80,
                "sequence": 9,
            }
        })
    );
}
