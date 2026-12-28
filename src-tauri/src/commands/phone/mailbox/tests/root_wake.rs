use crate::api::message_store::{
    MessageStore, MessageStoreState, PtyInputTargetGateState, DB_FILENAME,
};
use crate::app_state::{AppOwners, ConfigSeedLockState, DetachedSessionsState, RestoreInProgress};
use crate::capture::registry::CaptureRegistry;
use crate::config::settings::{new_settings_state, AgentConfig, AppSettings, SettingsState};
use crate::network::OutboundNetwork;
use crate::phone::mailbox::host::{MailboxHost, RootWakeOutcome};
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::pty::context_scrape::ScreenRowsRead;
use crate::pty::idle_detector::IdleDetector;
use crate::pty::manager::{BackendWriteAuthority, PtyManager};
use crate::pty::menu_guard::MenuGuard;
use crate::pty::output::PtyScreenSnapshot;
use crate::resource_monitor::ResourceMonitorState;
use crate::session::maintenance::PendingSelfClear;
use crate::session::manager::SessionManager;
use crate::session::purge_guard::PurgeGuard;
use crate::session::selection::SelectionCoordinator;
use crate::session::warnings::new_session_warning_state;
use crate::shutdown::ShutdownSignal;
use crate::telegram::manager::{TelegramBridgeManager, TelegramBridgeState};
use crate::telegram::types::TelegramBotConfig;
use futures::future::BoxFuture;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;
use uuid::Uuid;

const CHILD_ENV: &str = "AC_ROOT_WAKE_ADAPTER_SUBPROCESS_CHILD";
const BOT_ID: &str = "bot-1";

#[derive(Default)]
struct CapturingRootPtyBackend {
    live: Mutex<HashSet<Uuid>>,
    spawns: Mutex<Vec<(Uuid, String, Vec<String>)>>,
    writes: Mutex<Vec<(Uuid, Vec<u8>)>>,
}

impl CapturingRootPtyBackend {
    fn mark_live(&self, id: Uuid) {
        self.live.lock().unwrap().insert(id);
    }

    fn spawn_count(&self) -> usize {
        self.spawns.lock().unwrap().len()
    }

    fn spawn_args_for(&self, id: Uuid) -> Vec<String> {
        self.spawns
            .lock()
            .unwrap()
            .iter()
            .find(|(sid, _, _)| *sid == id)
            .map(|(_, _, args)| args.clone())
            .expect("captured BackendSpawnSpec for session")
    }
}

impl PtyBackend for CapturingRootPtyBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(&self, spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), crate::errors::AppError>> {
        self.live.lock().unwrap().insert(spec.id);
        self.spawns
            .lock()
            .unwrap()
            .push((spec.id, spec.cmd, spec.args));
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _authority: &BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        self.writes.lock().unwrap().push((id, data.to_vec()));
        Ok(())
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn kill(&self, id: Uuid) -> Result<(), crate::errors::AppError> {
        self.live.lock().unwrap().remove(&id);
        Ok(())
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.live.lock().unwrap().contains(&id)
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

#[tokio::test]
async fn ensure_root_agent_session_for_wake_without_coordinator_returns_unavailable() {
    let app = tauri::test::mock_builder()
        .manage(AppOwners::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("minimal mock app");
    let err = MailboxHost::ensure_root_agent_session_for_wake(app.handle())
        .await
        .expect_err("absent coordinator must fail without panicking");
    assert_eq!(err, "selectionCoordinatorUnavailable");
}

#[test]
fn ensure_root_agent_session_for_wake_adapter_lifecycle_isolated_subprocess() {
    let temp_cfg = tempfile::tempdir().expect("isolated config dir");
    let exe = std::env::current_exe().expect("test binary path");
    let child_test = concat!(
        "commands::phone::mailbox::tests::root_wake::",
        "ensure_root_agent_session_for_wake_adapter_lifecycle_child"
    );
    let output = Command::new(exe)
        .arg("--exact")
        .arg(child_test)
        .arg("--nocapture")
        .env("AGENTSCOMMANDER_TEST_CONFIG_DIR", temp_cfg.path())
        .env(CHILD_ENV, "1")
        .output()
        .expect("spawn isolated adapter child");
    assert!(
        output.status.success(),
        "isolated adapter child failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

struct IsolatedAdapterHarness {
    _work_dir: tempfile::TempDir,
    user_room_cwd: PathBuf,
    app: tauri::App<tauri::test::MockRuntime>,
    coordinator: SelectionCoordinator,
    session_mgr: Arc<RwLock<SessionManager>>,
    pty_mgr: Arc<Mutex<PtyManager>>,
    backend: Arc<CapturingRootPtyBackend>,
    settings: SettingsState,
    tg_mgr: TelegramBridgeState,
}

fn pi_agent_settings(project_dir: &std::path::Path) -> AppSettings {
    AppSettings {
        project_paths: vec![project_dir.to_string_lossy().into_owned()],
        agents: vec![AgentConfig {
            preflight: None,
            preflight_timeout_seconds: None,
            id: "pi".to_string(),
            id_hash: None,
            id_hash_debug: None,
            label: "Pi".to_string(),
            command: "pi".to_string(),
            color: "#38bdf8".to_string(),
            order: None,
            envs: Vec::new(),
            isolated_home: false,
            instructions_filename: None,
            instructions_max_bytes: None,
            config_seed: None,
            context_regex: None,
            blocking_menus: None,
            backend: Default::default(),
        }],
        telegram_bots: vec![TelegramBotConfig {
            id: BOT_ID.to_string(),
            label: "OpsBot".to_string(),
            token: "123456:ROOT_WAKE_TEST_TOKEN".to_string(),
            chat_id: 990_001,
            color: "#229ED9".to_string(),
        }],
        ..AppSettings::default()
    }
}

async fn build_isolated_adapter_harness() -> IsolatedAdapterHarness {
    let work_dir = tempfile::tempdir().expect("temp workspace");
    let work_root = crate::path_utils::normalize_windows_verbatim_path_buf(
        &std::fs::canonicalize(work_dir.path()).expect("canonical workspace"),
    );
    let project_dir = work_root.join("proj-a");
    let user_room_cwd = project_dir
        .join(".ac")
        .join("room-1-dev-team")
        .join("__agent_tech-lead");
    std::fs::create_dir_all(&user_room_cwd).unwrap();

    let owners = AppOwners::new();
    let session_mgr = Arc::new(RwLock::new(SessionManager::with_activity_coalescer(
        owners.activity.clone(),
    )));
    let backend = Arc::new(CapturingRootPtyBackend::default());
    let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let settings = new_settings_state(pi_agent_settings(&project_dir));
    let shutdown = ShutdownSignal::new();
    let coordinator = SelectionCoordinator::new(Arc::clone(&session_mgr), shutdown.token().clone());
    let captures = Arc::new(CaptureRegistry::new());
    let tg_mgr: TelegramBridgeState = Arc::new(tokio::sync::Mutex::new(
        TelegramBridgeManager::with_captures(
            Arc::new(Mutex::new(HashMap::new())),
            Arc::clone(&captures),
        ),
    ));
    let config_seed_lock: ConfigSeedLockState = Arc::new(tokio::sync::Mutex::new(()));

    let store_dir = tempfile::tempdir().expect("store dir");
    let store_root = crate::path_utils::normalize_windows_verbatim_path_buf(
        &std::fs::canonicalize(store_dir.path()).expect("canonical store dir"),
    );
    let store = Arc::new(MessageStore::open(store_root.join(DB_FILENAME)).expect("open store"));
    let gate = PtyInputTargetGateState::for_root(store_root);

    let app = tauri::test::mock_builder()
        .manage(owners)
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(coordinator.clone())
        .manage(Arc::clone(&session_mgr))
        .manage(Arc::clone(&pty_mgr))
        .manage(Arc::clone(&settings))
        .manage(Arc::clone(&tg_mgr))
        .manage(DetachedSessionsState::default())
        .manage(OutboundNetwork::new_for_tests(1))
        .manage(Arc::new(ResourceMonitorState::new()))
        .manage(config_seed_lock)
        .manage(Arc::clone(&captures))
        .manage(new_session_warning_state())
        .manage(gate.clone())
        .manage(MessageStoreState::with_store_and_target_gate(
            Ok(store),
            gate.gate.clone(),
        ))
        .manage(store_dir)
        .manage(Arc::new(RestoreInProgress(AtomicBool::new(false))))
        .manage(Arc::new(PurgeGuard::default()))
        .manage(Arc::new(PendingSelfClear::default()))
        .manage(IdleDetector::new(|_| {}, |_| {}))
        .manage(Arc::new(MenuGuard::new()))
        .manage(shutdown)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build isolated adapter app");

    coordinator
        .start(app.handle().clone())
        .expect("start coordinator");
    coordinator
        .submit_restore_first()
        .await
        .expect("open restore barrier")
        .finish();
    coordinator.snapshot().await.expect("coordinator ready");

    IsolatedAdapterHarness {
        _work_dir: work_dir,
        user_room_cwd,
        app,
        coordinator,
        session_mgr,
        pty_mgr,
        backend,
        settings,
        tg_mgr,
    }
}

async fn seed_selected_user_room_with_bot(harness: &IsolatedAdapterHarness) -> Uuid {
    let user_id = {
        let mgr = harness.session_mgr.read().await;
        let session = mgr
            .create_session(
                "pi".to_string(),
                Vec::new(),
                harness.user_room_cwd.to_string_lossy().into_owned(),
                Some("pi".to_string()),
                Some("Pi".to_string()),
                Vec::new(),
                false,
                SessionBackendKind::LocalProcess,
            )
            .await
            .expect("create selected user room session");
        session.id
    };
    harness.backend.mark_live(user_id);
    harness
        .pty_mgr
        .lock()
        .unwrap()
        .record_route(user_id, SessionBackendKind::LocalProcess);
    {
        let mgr = harness.session_mgr.read().await;
        mgr.set_active_only(user_id)
            .await
            .expect("select user session");
        mgr.set_telegram_bot_id(user_id, Some(BOT_ID.to_string()))
            .await;
    }
    harness
        .tg_mgr
        .lock()
        .await
        .insert_test_bridge(user_id, BOT_ID);
    assert_eq!(
        harness.coordinator.snapshot().await.unwrap().id(),
        Some(user_id)
    );
    user_id
}

async fn seed_root_record(
    harness: &IsolatedAdapterHarness,
    agent_id: Option<&str>,
    exited: bool,
) -> Uuid {
    let root_dir = crate::config::root_agent::ensure_root_agent_dir().expect("root agent dir");
    let mgr = harness.session_mgr.read().await;
    let session = mgr
        .create_session(
            "pi".to_string(),
            Vec::new(),
            root_dir,
            agent_id.map(str::to_string),
            Some("Pi".to_string()),
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .expect("seed root record");
    mgr.set_is_root_agent(session.id, true).await;
    if exited {
        mgr.mark_exited(session.id, 0).await;
    }
    session.id
}

async fn remove_all_root_records(harness: &IsolatedAdapterHarness) {
    let root_ids: Vec<Uuid> = {
        let mgr = harness.session_mgr.read().await;
        mgr.list_sessions()
            .await
            .into_iter()
            .filter(|s| s.is_root_agent)
            .filter_map(|s| Uuid::parse_str(&s.id).ok())
            .collect()
    };
    let mgr = harness.session_mgr.read().await;
    for id in root_ids {
        let _ = harness.pty_mgr.lock().unwrap().kill(id);
        let _ = mgr.destroy_session(id).await;
    }
}

async fn assert_fail_fast_error_paths(harness: &IsolatedAdapterHarness) {
    // 5. Duplicate non-pending Root -> fails fast with Multiple Root Agent session records.
    let _dup = seed_root_record(harness, Some("pi"), false).await;
    let dup_err = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect_err("duplicate non-pending Root must fail fast");
    assert!(
        dup_err.starts_with("Multiple Root Agent session records"),
        "unexpected duplicate error: {dup_err}"
    );

    // 6a. Cold-start with cleared settings.agents -> fails fast with No resolvable coding agent.
    remove_all_root_records(harness).await;
    harness.settings.write().await.agents.clear();
    let cold_err = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect_err("cold start without agents must fail fast");
    assert!(
        cold_err.contains("No resolvable coding agent"),
        "unexpected cold-start error: {cold_err}"
    );

    // 6b. Dormant Root with cleared settings.agents -> unresolved_coding_agent_reference:.
    let _dormant = seed_root_record(harness, Some("pi"), true).await;
    let dormant_err = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect_err("dormant root without configured pi must fail fast");
    assert!(
        dormant_err.starts_with("unresolved_coding_agent_reference:"),
        "unexpected dormant-root error: {dormant_err}"
    );
}

#[tokio::test]
async fn ensure_root_agent_session_for_wake_adapter_lifecycle_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    assert!(
        std::env::var_os("AGENTSCOMMANDER_TEST_CONFIG_DIR").is_some(),
        "isolated config dir env must be set"
    );
    let harness = build_isolated_adapter_harness().await;
    let user_id = seed_selected_user_room_with_bot(&harness).await;

    // 2. Cold wake (P4=1): fresh conversation (no --continue), selection stays S.
    let outcome = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect("cold wake must succeed");
    let RootWakeOutcome::Started(r1) = outcome else {
        panic!("expected Started(r1), got {outcome:?}");
    };
    let r1_row = harness
        .session_mgr
        .read()
        .await
        .get_session(r1)
        .await
        .expect("r1 persisted in SessionManager");
    assert!(r1_row.is_root_agent);
    assert!(
        !harness
            .backend
            .spawn_args_for(r1)
            .iter()
            .any(|a| a == "--continue"),
        "cold wake must not inject --continue: {:?}",
        harness.backend.spawn_args_for(r1)
    );
    assert_eq!(
        harness.coordinator.snapshot().await.unwrap().id(),
        Some(user_id)
    );

    // 3. ReuseLive: returns ReusedLive(r1), zero new spawn, selection stays S.
    let spawns_before = harness.backend.spawn_count();
    let reused = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect("reuse live must succeed");
    assert_eq!(reused, RootWakeOutcome::ReusedLive(r1));
    assert_eq!(harness.backend.spawn_count(), spawns_before);
    assert_eq!(
        harness.coordinator.snapshot().await.unwrap().id(),
        Some(user_id)
    );

    // 4. Dormant wake (P4=1) + bot-1 non-usurpation: injects --continue, bot stays on S.
    let _ = harness.pty_mgr.lock().unwrap().kill(r1);
    {
        let mgr = harness.session_mgr.read().await;
        mgr.mark_exited(r1, 0).await;
        mgr.set_telegram_bot_id(r1, Some(BOT_ID.to_string())).await;
    }
    let woken = MailboxHost::ensure_root_agent_session_for_wake(harness.app.handle())
        .await
        .expect("dormant wake must succeed");
    let RootWakeOutcome::Started(r2) = woken else {
        panic!("expected Started(r2), got {woken:?}");
    };
    assert_ne!(r2, r1);
    assert!(
        harness
            .backend
            .spawn_args_for(r2)
            .iter()
            .any(|a| a == "--continue"),
        "dormant wake must inject --continue: {:?}",
        harness.backend.spawn_args_for(r2)
    );
    assert_eq!(
        harness.coordinator.snapshot().await.unwrap().id(),
        Some(user_id)
    );
    assert_eq!(
        harness.tg_mgr.lock().await.session_for_bot(BOT_ID),
        Some(user_id)
    );

    assert_fail_fast_error_paths(&harness).await;

    let shutdowns = harness.tg_mgr.lock().await.cancel_all();
    for handle in shutdowns {
        handle.abort_now();
    }
    harness.coordinator.close_and_join().await;
}
