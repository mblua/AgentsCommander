use super::*;
use crate::api::message_store::PtyInputTargetOwnership;
use crate::app_state::{AppOutbox, MasterToken, RestoreInProgress};
use crate::config::coordinator_clocks::CoordinatorClocksState;
use crate::config::root_agent::ROOT_AGENT_SENDER;
use crate::config::sessions_persistence::CreationGateEnforcement;
use crate::config::settings::{new_settings_state, AppSettings, SettingsState};
use crate::phone::events::{MailboxDeliveryEvents, MailboxRequestEvents, PtyInputEvents};
use crate::phone::mailbox::handoff::is_permanent_delivery_error;
use crate::phone::mailbox::host::{CoordinatorTicket, MailboxSessionCreate};
use crate::phone::mailbox::notice::ERR_INVALID_PEER_TEXT;
use crate::phone::mailbox::poller::ValidatedWake;
use crate::phone::mailbox::pty_observation::{
    PtyReadinessState, PtyTargetState, WakeDeliveryState,
};
use crate::phone::mailbox::refresh::ProjectRefreshEventPayload;
use crate::phone::mailbox::response_observation::{
    ResponseAdmissionState, ResponseCompletionState,
};
use crate::phone::mailbox::root_policy::ERR_NO_RESOLVABLE_ROOT_AGENT;
use crate::phone::messaging::format_file_notification;
use crate::phone::terminal_snapshot::task::{SnapshotTask, SnapshotTaskHost};
use crate::phone::terminal_snapshot::TerminalSnapshotHost;
use crate::phone::types::{outbox_message_file, outbox_rejected_reason, PtyInputResult};
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::pty::context_scrape::ScreenRowsRead;
use crate::pty::idle_detector::IdleDetector;
use crate::pty::inject::host::InjectionHost;
use crate::pty::inject::BoundaryMetadataOutcome;
use crate::pty::manager::{BackendWriteAuthority, PtyManager, ResponseCloseState};
use crate::pty::menu_guard::{MenuGuard, MenuGuardEvents};
use crate::pty::output::PtyScreenSnapshot;
use crate::session::create_contracts::{
    OwnedReplacementCreateRequest, OwnedReplacementCreateStep, PtyTargetCreateStep,
};
use crate::session::maintenance::PendingSelfClear;
use crate::session::manager::SessionManager;
use crate::session::profile::IdleTuning;
use crate::session::purge_guard::PurgeGuard;
use crate::session::selection::{
    OwnedReplacementContinuation, SelectionCoordinator, TrustedRestartIntent,
};
use crate::session::session::{SessionCommunication, SessionInfo};
use crate::session::warnings::{SessionWarning, SessionWarningEvents};
use crate::shutdown::ShutdownSignal;
use futures::future::BoxFuture;
use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use uuid::Uuid;

const ORCHESTRATOR_FQN: &str = "proj-a:wg-1-dev-team/tech-lead";
const SAMPLE_NOTICE_PATH: &str = "/abs/room/messaging/20261228-220000-r5-lead-to-root-wake.md";

type WakeScript =
    Arc<dyn Fn() -> BoxFuture<'static, Result<RootWakeOutcome, String>> + Send + Sync>;

#[derive(Default)]
struct LocalRootWakePtyBackend {
    live: Mutex<HashSet<Uuid>>,
    writes: Mutex<Vec<(Uuid, Vec<u8>)>>,
}

impl LocalRootWakePtyBackend {
    fn mark_live(&self, id: Uuid) {
        self.live.lock().unwrap().insert(id);
    }

    fn written_text(&self, id: Uuid) -> String {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(sid, _)| *sid == id)
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
            .collect::<Vec<_>>()
            .join("")
    }
}

impl PtyBackend for LocalRootWakePtyBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(&self, spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), crate::errors::AppError>> {
        self.live.lock().unwrap().insert(spec.id);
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

struct LocalSnapshotTask(tokio::task::JoinHandle<()>);

impl Future for LocalSnapshotTask {
    type Output = Result<(), String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.0).poll(cx) {
            Poll::Ready(Ok(())) => Poll::Ready(Ok(())),
            Poll::Ready(Err(err)) => Poll::Ready(Err(err.to_string())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl SnapshotTask for LocalSnapshotTask {
    fn abort(&self) {
        self.0.abort();
    }
}

struct LocalCoordinatorTicket;

impl CoordinatorTicket for LocalCoordinatorTicket {
    fn succeeded(self) {}
    fn failed(self) {}
}

struct FakeRootWakeState {
    session_mgr: Arc<RwLock<SessionManager>>,
    pty_mgr: Arc<Mutex<PtyManager>>,
    pty_backend: Arc<LocalRootWakePtyBackend>,
    settings: SettingsState,
    idle: Arc<IdleDetector>,
    restore: Arc<RestoreInProgress>,
    purge: Arc<PurgeGuard>,
    pending_clear: Arc<PendingSelfClear>,
    master: MasterToken,
    outbox: AppOutbox,
    selection: SelectionCoordinator,
    wake_calls: AtomicUsize,
    wake_script: Mutex<WakeScript>,
}

#[derive(Clone)]
struct FakeRootWakeHost(Arc<FakeRootWakeState>);

impl FakeRootWakeHost {
    fn new(project_paths: Vec<String>, outbox_dir: PathBuf) -> Self {
        let session_mgr = Arc::new(RwLock::new(SessionManager::new()));
        let pty_backend = Arc::new(LocalRootWakePtyBackend::default());
        let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(pty_backend.clone())));
        let settings = new_settings_state(AppSettings {
            project_paths,
            ..Default::default()
        });
        let idle = IdleDetector::new(|_| {}, |_| {});
        let shutdown = ShutdownSignal::new();
        let selection =
            SelectionCoordinator::new(Arc::clone(&session_mgr), shutdown.token().clone());
        let default_script: WakeScript = Arc::new(|| {
            Box::pin(async { Err("unscripted ensure_root_agent_session_for_wake".to_string()) })
        });
        Self(Arc::new(FakeRootWakeState {
            session_mgr,
            pty_mgr,
            pty_backend,
            settings,
            idle,
            restore: Arc::new(RestoreInProgress(AtomicBool::new(false))),
            purge: Arc::new(PurgeGuard::default()),
            pending_clear: Arc::new(PendingSelfClear::default()),
            master: MasterToken::new("fake-master-token".to_string()),
            outbox: AppOutbox::new(outbox_dir.to_string_lossy().into_owned()),
            selection,
            wake_calls: AtomicUsize::new(0),
            wake_script: Mutex::new(default_script),
        }))
    }

    fn set_wake_script<F, Fut>(&self, f: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<RootWakeOutcome, String>> + Send + 'static,
    {
        *self.0.wake_script.lock().unwrap() = Arc::new(move || Box::pin(f()));
    }

    fn wake_calls(&self) -> usize {
        self.0.wake_calls.load(Ordering::SeqCst)
    }

    fn set_restoring(&self, restoring: bool) {
        self.0.restore.0.store(restoring, Ordering::SeqCst);
    }

    async fn create_live_session(
        &self,
        cwd: &Path,
        is_root: bool,
        mark_idle: bool,
        alive_age: Option<Duration>,
    ) -> Uuid {
        let id = {
            let mgr = self.0.session_mgr.read().await;
            let session = mgr
                .create_session(
                    "bash".to_string(),
                    Vec::new(),
                    cwd.to_string_lossy().into_owned(),
                    None,
                    None,
                    Vec::new(),
                    false,
                    SessionBackendKind::LocalProcess,
                )
                .await
                .expect("create fake session");
            if is_root {
                mgr.set_is_root_agent(session.id, true).await;
            }
            if mark_idle {
                mgr.mark_idle(session.id).await;
            }
            session.id
        };
        self.0.pty_backend.mark_live(id);
        self.0
            .pty_mgr
            .lock()
            .unwrap()
            .record_route(id, SessionBackendKind::LocalProcess);
        if let Some(age) = alive_age {
            self.0
                .idle
                .register_session_at(id, IdleTuning::DEFAULT, Some(Instant::now() - age));
        }
        id
    }
}

impl PtyAuthorityState for FakeRootWakeHost {
    fn pty_sessions(&self) -> &Arc<RwLock<SessionManager>> {
        &self.0.session_mgr
    }
    fn pty_routes(&self) -> &Arc<Mutex<PtyManager>> {
        &self.0.pty_mgr
    }
    fn pty_settings(&self) -> &SettingsState {
        &self.0.settings
    }
}

impl PtyTargetState for FakeRootWakeHost {
    fn pty_readiness(&self) -> &Arc<IdleDetector> {
        &self.0.idle
    }
    fn pty_restore(&self) -> Option<&Arc<RestoreInProgress>> {
        Some(&self.0.restore)
    }
    fn pty_purge(&self) -> Option<&Arc<PurgeGuard>> {
        Some(&self.0.purge)
    }
}

impl PtyReadinessState for FakeRootWakeHost {
    fn pty_menu(&self) -> Option<&Arc<MenuGuard>> {
        None
    }
}

impl WakeDeliveryState for FakeRootWakeHost {
    fn message_store(&self) -> Option<&crate::api::message_store::MessageStoreState> {
        None
    }
    fn master_token(&self) -> Option<&MasterToken> {
        Some(&self.0.master)
    }
    fn selection(&self) -> &SelectionCoordinator {
        &self.0.selection
    }
    fn pty_routes_opt(&self) -> Option<&Arc<Mutex<PtyManager>>> {
        Some(&self.0.pty_mgr)
    }
    fn pty_readiness_opt(&self) -> Option<&Arc<IdleDetector>> {
        Some(&self.0.idle)
    }
}

impl ResponseAdmissionState for FakeRootWakeHost {
    fn response_tracker(&self) -> Option<&ResponseCloseState> {
        None
    }
}

impl ResponseCompletionState for FakeRootWakeHost {
    fn response_selection(&self) -> Option<&SelectionCoordinator> {
        Some(&self.0.selection)
    }
}

impl TerminalSnapshotHost for FakeRootWakeHost {
    fn snapshot_state_opt(
        &self,
    ) -> Option<&Arc<crate::pty::terminal_snapshot::TerminalSnapshotState>> {
        None
    }
    fn session_manager_opt(&self) -> Option<&Arc<RwLock<SessionManager>>> {
        Some(&self.0.session_mgr)
    }
    fn pty_manager_opt(&self) -> Option<&Arc<Mutex<PtyManager>>> {
        Some(&self.0.pty_mgr)
    }
    fn settings_opt(&self) -> Option<&SettingsState> {
        Some(&self.0.settings)
    }
    fn restore_opt(&self) -> Option<&Arc<crate::pty::terminal_snapshot::RestoreInProgress>> {
        None
    }
    fn purge_opt(&self) -> Option<&Arc<PurgeGuard>> {
        Some(&self.0.purge)
    }
}

impl SnapshotTaskHost for FakeRootWakeHost {
    fn spawn_snapshot_task(&self, future: BoxFuture<'static, ()>) -> Pin<Box<dyn SnapshotTask>> {
        Box::pin(LocalSnapshotTask(tokio::spawn(future)))
    }
}

impl InjectionHost for FakeRootWakeHost {
    fn sessions(&self) -> &Arc<RwLock<SessionManager>> {
        &self.0.session_mgr
    }
    fn routes(&self) -> &Arc<Mutex<PtyManager>> {
        &self.0.pty_mgr
    }
    fn menu(&self) -> Option<&Arc<MenuGuard>> {
        None
    }
    async fn typing_hold_defers_injection(&self, _id: Uuid) -> bool {
        false
    }
    fn note_held_wake(&self, _id: Uuid, _message: &str) {}
    fn clear_held_wake(&self, _id: Uuid, _message: &str) {}
    async fn mark_successful_pty_write_busy(&self, _id: Uuid, _bytes: usize) {}
    fn clear_control_write_mark(&self, _id: Uuid) {}
}

impl PtyInputEvents for FakeRootWakeHost {
    fn pty_input_status(&self, _result: &PtyInputResult) -> bool {
        true
    }
}

impl MailboxDeliveryEvents for FakeRootWakeHost {
    fn message_delivered(&self, _payload: &serde_json::Value) -> bool {
        true
    }
}

impl MailboxRequestEvents for FakeRootWakeHost {
    fn project_refresh(&self, _payload: &ProjectRefreshEventPayload) -> bool {
        true
    }
    fn coding_agent_settings_updated(&self, _payload: &serde_json::Value) -> bool {
        true
    }
}

impl MenuGuardEvents for FakeRootWakeHost {
    fn publish(&self, _id: Uuid, _communication: Option<&SessionCommunication>) {}
}

impl SessionWarningEvents for FakeRootWakeHost {
    fn session_warning(&self, _warning: SessionWarning) {}
}

impl MailboxHost for FakeRootWakeHost {
    type CoordinatorTicket = LocalCoordinatorTicket;

    fn begin_coordinator_create(&self, _cwd: &str) -> Option<Self::CoordinatorTicket> {
        None
    }
    fn master_required(&self) -> &MasterToken {
        &self.0.master
    }
    fn selection_opt(&self) -> Option<&SelectionCoordinator> {
        Some(&self.0.selection)
    }
    fn restore_required(&self) -> &Arc<RestoreInProgress> {
        &self.0.restore
    }
    fn purge_required(&self) -> &Arc<PurgeGuard> {
        &self.0.purge
    }
    fn pending_clear(&self) -> &Arc<PendingSelfClear> {
        &self.0.pending_clear
    }
    fn clocks(&self) -> Option<&CoordinatorClocksState> {
        None
    }
    fn shutdown_opt(&self) -> Option<&ShutdownSignal> {
        None
    }
    fn outbox(&self) -> &AppOutbox {
        &self.0.outbox
    }
    async fn create_session_inner<'a>(
        &'a self,
        _request: MailboxSessionCreate<'a>,
    ) -> Result<SessionInfo, String> {
        Err("unused in root_wake tests".to_string())
    }
    async fn create_session_inner_with_pty_target_ownership<'a, 'guard>(
        &'a self,
        _request: MailboxSessionCreate<'a>,
        _target_ownership: &'a PtyInputTargetOwnership<'guard>,
    ) -> Result<PtyTargetCreateStep, String>
    where
        'guard: 'a,
    {
        Err("unused in root_wake tests".to_string())
    }
    async fn create_owned_response_replacement<'a, 'guard>(
        &'a self,
        _request: OwnedReplacementCreateRequest,
        _continuation: OwnedReplacementContinuation,
        _target: &'a PtyInputTargetOwnership<'guard>,
    ) -> Result<OwnedReplacementCreateStep, String>
    where
        'guard: 'a,
    {
        Err("unused in root_wake tests".to_string())
    }
    async fn background_destroy_session_inner(&self, _uuid: Uuid) -> Result<(), String> {
        Err("unused in root_wake tests".to_string())
    }
    async fn restart_session_inner_with_intent<'a>(
        &'a self,
        _session_mgr: &'a Arc<RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _settings: &'a SettingsState,
        _uuid: Uuid,
        _agent_id: Option<String>,
        _requested_profile: Option<String>,
        _skip_auto_resume: Option<bool>,
        _activate_after: bool,
        _intent: TrustedRestartIntent,
        _communication_override: Option<SessionCommunication>,
        _enforcement: CreationGateEnforcement,
    ) -> Result<SessionInfo, String> {
        Err("unused in root_wake tests".to_string())
    }
    async fn attach_persisted_telegram_if_configured<'a>(
        &'a self,
        _session_id: Uuid,
        _bot_id: Option<&'a str>,
    ) {
    }
    async fn stamp_fresh_boundary_to_session(&self, _session_id: Uuid) -> BoundaryMetadataOutcome {
        BoundaryMetadataOutcome::Unchanged
    }
    async fn note_post_boundary_content_to_session(
        &self,
        _session_id: Uuid,
    ) -> BoundaryMetadataOutcome {
        BoundaryMetadataOutcome::Unchanged
    }
    async fn ensure_root_agent_session_for_wake(&self) -> Result<RootWakeOutcome, String> {
        self.0.wake_calls.fetch_add(1, Ordering::SeqCst);
        let script = Arc::clone(&self.0.wake_script.lock().unwrap());
        script().await
    }
    fn spawn_background(&self, future: BoxFuture<'static, ()>) {
        drop(tokio::spawn(future));
    }
}

struct CoreRootWakeFixture {
    _temp: tempfile::TempDir,
    project_dir: PathBuf,
    lead_dir: PathBuf,
    root_dir: PathBuf,
    outbox_dir: PathBuf,
}

impl CoreRootWakeFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("create temp workspace");
        let base = crate::path_utils::normalize_windows_verbatim_path_buf(
            &std::fs::canonicalize(temp.path()).expect("canonical temp"),
        );
        let project_dir = base.join("proj-a");
        let ac = project_dir.join(".ac");
        let team_dir = ac.join("_team_dev-team");
        std::fs::create_dir_all(&team_dir).unwrap();
        for name in ["tech-lead", "dev-rust"] {
            std::fs::create_dir_all(ac.join(format!("_agent_{name}"))).unwrap();
            let replica = ac.join("wg-1-dev-team").join(format!("__agent_{name}"));
            std::fs::create_dir_all(&replica).unwrap();
            std::fs::write(
                replica.join(concat!("config", ".", "json")),
                format!("{{\"identity\":\"../../_agent_{name}\"}}"),
            )
            .unwrap();
        }
        std::fs::write(
            team_dir.join(concat!("config", ".", "json")),
            concat!(
                r#"{"agents":["../_agent_tech-lead","../_agent_dev-rust"],"#,
                r#""coordinator":"../_agent_tech-lead"}"#,
            ),
        )
        .unwrap();
        let root_dir = base.join("ac-root-agent");
        let outbox_dir = base.join("outbox");
        std::fs::create_dir_all(&root_dir).unwrap();
        std::fs::create_dir_all(&outbox_dir).unwrap();
        let lead_dir = ac.join("wg-1-dev-team").join("__agent_tech-lead");
        Self {
            _temp: temp,
            project_dir,
            lead_dir,
            root_dir,
            outbox_dir,
        }
    }

    fn host(&self, include_project_in_settings: bool) -> FakeRootWakeHost {
        let paths = if include_project_in_settings {
            vec![self.project_dir.to_string_lossy().into_owned()]
        } else {
            Vec::new()
        };
        FakeRootWakeHost::new(paths, self.outbox_dir.clone())
    }
}

fn root_wake_message(from: &str, body: String) -> OutboxMessage {
    OutboxMessage {
        id: Uuid::new_v4().to_string(),
        token: Some("live-session-token".to_string()),
        from: from.to_string(),
        to: ROOT_AGENT_SENDER.to_string(),
        body,
        mode: "wake".to_string(),
        get_output: false,
        request_id: None,
        sender_agent: None,
        preferred_agent: "auto".to_string(),
        requested_profile: None,
        effective_agent_id: None,
        effective_profile: None,
        profile_fallback_applied: false,
        dispatch_not_applied: None,
        priority: "normal".to_string(),
        timestamp: "2026-12-28T22:00:00Z".to_string(),
        command: None,
        action: None,
        target: None,
        force: None,
        timeout_secs: None,
        switch_coding_agent: None,
        switch_profile: None,
        dry_run: None,
        quiet_period_ms: None,
        pty_input: None,
    }
}

fn write_outbox_message(outbox_dir: &Path, msg: &OutboxMessage) -> PathBuf {
    let path = outbox_message_file(outbox_dir, &msg.id);
    std::fs::write(&path, serde_json::to_string_pretty(msg).unwrap()).unwrap();
    path
}

#[tokio::test]
async fn root_wake_started_positive_control_and_cwd_discovery_delivers_into_pty() {
    let fx = CoreRootWakeFixture::new();
    // Leave settings.project_paths empty to prove canonicalized live CWD discovery works.
    let host = fx.host(false);
    let _lead_id = host
        .create_live_session(&fx.lead_dir, false, true, None)
        .await;

    let spawned_id = Arc::new(Mutex::new(None));
    let host_for_wake = host.clone();
    let root_dir = fx.root_dir.clone();
    let spawned_ref = Arc::clone(&spawned_id);
    host.set_wake_script(move || {
        let host = host_for_wake.clone();
        let root_dir = root_dir.clone();
        let spawned_ref = Arc::clone(&spawned_ref);
        async move {
            let id = host.create_live_session(&root_dir, true, true, None).await;
            *spawned_ref.lock().unwrap() = Some(id);
            Ok(RootWakeOutcome::Started(id))
        }
    });

    let poller = MailboxPoller::default();
    let msg = root_wake_message(
        ORCHESTRATOR_FQN,
        format_file_notification(SAMPLE_NOTICE_PATH),
    );
    let delivered = tokio::time::timeout(Duration::from_secs(8), poller.deliver_wake(&host, &msg))
        .await
        .expect("Started wake must settle in ~2s, not 90s")
        .expect("verified Room orchestrator wake must succeed");

    assert_eq!(delivered.id, msg.id);
    assert_eq!(host.wake_calls(), 1);
    let root_id = spawned_id.lock().unwrap().expect("root session spawned");
    let written = host.0.pty_backend.written_text(root_id);
    assert!(
        written.contains("[Message from proj-a:wg-1-dev-team/tech-lead]")
            && written.contains(SAMPLE_NOTICE_PATH),
        "unexpected PTY payload: {written:?}"
    );
}

#[tokio::test]
async fn root_wake_reused_live_uses_established_live_settle_without_90s_stall() {
    let fx = CoreRootWakeFixture::new();
    let host = fx.host(true);

    let reused_id = Arc::new(Mutex::new(None));
    let host_for_wake = host.clone();
    let root_dir = fx.root_dir.clone();
    let reused_ref = Arc::clone(&reused_id);
    host.set_wake_script(move || {
        let host = host_for_wake.clone();
        let root_dir = root_dir.clone();
        let reused_ref = Arc::clone(&reused_ref);
        async move {
            // Busy session (`waiting_for_input = false`) registered 60s ago so
            // `alive_age >= STARTUP_SETTLE_THRESHOLD (20s)` (`LiveWakeRoute::Established`).
            let id = host
                .create_live_session(&root_dir, true, false, Some(Duration::from_secs(60)))
                .await;
            *reused_ref.lock().unwrap() = Some(id);
            Ok(RootWakeOutcome::ReusedLive(id))
        }
    });

    let poller = MailboxPoller::default();
    let msg = root_wake_message(
        ORCHESTRATOR_FQN,
        format_file_notification(SAMPLE_NOTICE_PATH),
    );
    tokio::time::timeout(Duration::from_secs(3), poller.deliver_wake(&host, &msg))
        .await
        .expect("ReusedLive wake must settle via live path well under 3s")
        .expect("ReusedLive delivery must succeed");

    assert_eq!(host.wake_calls(), 1);
    let root_id = reused_ref_id(&reused_id);
    let written = host.0.pty_backend.written_text(root_id);
    assert!(written.contains("[Message from proj-a:wg-1-dev-team/tech-lead]"));
}

fn reused_ref_id(slot: &Mutex<Option<Uuid>>) -> Uuid {
    slot.lock().unwrap().expect("reused root session id")
}

#[tokio::test]
async fn root_wake_live_only_and_authority_gates_reject_permanently_without_waking() {
    let fx = CoreRootWakeFixture::new();
    let host = fx.host(true);
    let poller = MailboxPoller::default();
    let valid_body = format_file_notification(SAMPLE_NOTICE_PATH);

    // 1. Co-managed notification (comanaged = true).
    let validated = ValidatedWake {
        message: root_wake_message(ORCHESTRATOR_FQN, valid_body.clone()),
        response: None,
    };
    let err = poller
        .deliver_validated_wake(&host, &validated, true, None)
        .await
        .expect_err("co-managed must be refused");
    assert_permanent_not_allowed(&err, &host, "comanaged");

    // 2. Non-FilesystemPoller transport (DbQueue).
    let db_msg = root_wake_message(ORCHESTRATOR_FQN, valid_body.clone());
    let err = poller
        .deliver_wake_with_origin(&host, &db_msg, WakeDeliveryOrigin::DbQueue)
        .await
        .expect_err("DbQueue must be refused");
    assert_permanent_not_allowed(&err, &host, "db_queue");

    // 3. Temporary Room, non-coordinator worker, and origin agent.
    for (case, sender) in [
        ("temp_room", "agentscommander://temp-room/tr01"),
        ("worker", "proj-a:wg-1-dev-team/dev-rust"),
        ("origin_agent", "proj-a/tech-lead"),
    ] {
        let msg = root_wake_message(sender, valid_body.clone());
        let err = poller
            .deliver_wake(&host, &msg)
            .await
            .expect_err("non-orchestrator sender must be refused");
        assert_permanent_not_allowed(&err, &host, case);
    }

    // 4. Non-file-notification payload defense-in-depth.
    let plain_msg = root_wake_message(ORCHESTRATOR_FQN, "inline text".to_string());
    let err = poller
        .deliver_wake(&host, &plain_msg)
        .await
        .expect_err("non-file body must be refused");
    assert_permanent_not_allowed(&err, &host, "non_file_body");
}

fn assert_permanent_not_allowed(err: &str, host: &FakeRootWakeHost, case: &str) {
    assert!(
        err.starts_with(ERR_ROOT_WAKE_NOT_ALLOWED),
        "{case}: expected {ERR_ROOT_WAKE_NOT_ALLOWED}, got {err}"
    );
    assert!(is_permanent_delivery_error(err), "{case}: {err}");
    assert_eq!(host.wake_calls(), 0, "{case}: wake must not be invoked");
}

#[tokio::test]
async fn root_wake_pre_wake_text_admission_blocks_control_chars_before_wake() {
    let fx = CoreRootWakeFixture::new();
    let host = fx.host(true);
    let poller = MailboxPoller::default();

    for bad_path in [
        "/abs/room/messaging/bad\x1b[2J.md",
        "/abs/room/messaging/bad\u{202E}rtl.md",
    ] {
        let msg = root_wake_message(ORCHESTRATOR_FQN, format_file_notification(bad_path));
        let err = poller
            .deliver_wake(&host, &msg)
            .await
            .expect_err("illegal control/bidi scalar must fail pre-wake admission");
        assert!(err.starts_with(ERR_INVALID_PEER_TEXT), "{err}");
        assert!(is_permanent_delivery_error(&err), "{err}");
        assert_eq!(host.wake_calls(), 0, "wake must not run after bad text");
    }
}

#[tokio::test]
async fn root_wake_transient_deferrals_do_not_burn_retries_or_reject() {
    let fx = CoreRootWakeFixture::new();
    let host = fx.host(true);
    let mut poller = MailboxPoller::default();

    // Case A: RestoreInProgress == true -> ERR_ROOT_WAKE_RESTORE_DEFERRED, wake_calls == 0.
    host.set_restoring(true);
    let msg_restore = root_wake_message(
        ORCHESTRATOR_FQN,
        format_file_notification(SAMPLE_NOTICE_PATH),
    );
    let file_restore = write_outbox_message(&fx.outbox_dir, &msg_restore);
    let err_restore = poller
        .deliver_wake(&host, &msg_restore)
        .await
        .expect_err("restore barrier must defer wake");
    assert!(
        err_restore.starts_with(ERR_ROOT_WAKE_RESTORE_DEFERRED),
        "{err_restore}"
    );
    assert_eq!(host.wake_calls(), 0);
    poller
        .record_message_outcome(file_restore.clone(), Err(err_restore))
        .await;
    assert!(poller.retry_tracker.is_empty());
    assert!(file_restore.exists());
    assert!(!outbox_rejected_reason(&fx.outbox_dir, &msg_restore.id).exists());

    // Case B: selectionCoordinatorBusy -> zero retry burn, outbox file untouched.
    host.set_restoring(false);
    host.set_wake_script(|| async { Err("selectionCoordinatorBusy".to_string()) });
    let msg_busy = root_wake_message(
        ORCHESTRATOR_FQN,
        format_file_notification(SAMPLE_NOTICE_PATH),
    );
    let file_busy = write_outbox_message(&fx.outbox_dir, &msg_busy);
    let err_busy = poller
        .deliver_wake(&host, &msg_busy)
        .await
        .expect_err("busy coordinator must defer wake");
    assert_eq!(err_busy, "selectionCoordinatorBusy");
    assert_eq!(host.wake_calls(), 1);
    poller
        .record_message_outcome(file_busy.clone(), Err(err_busy))
        .await;
    assert!(poller.retry_tracker.is_empty());
    assert!(file_busy.exists());
    assert!(!outbox_rejected_reason(&fx.outbox_dir, &msg_busy.id).exists());
}

#[tokio::test]
async fn root_wake_permanent_config_and_duplicate_errors_reject_on_attempt_one() {
    let fx = CoreRootWakeFixture::new();
    let host = fx.host(true);
    let mut poller = MailboxPoller::default();

    let permanent_errors = [
        ERR_NO_RESOLVABLE_ROOT_AGENT,
        "Multiple Root Agent session records (2) exist; close duplicate Root sessions and retry.",
        "unresolved_coding_agent_reference: 'pi' matches no configured coding agent",
        "Cannot start this coding agent: AgentsCommander could not read /tmp/agents.json. \
         Fix or delete that file and restart.",
    ];

    for (idx, scripted_error) in permanent_errors.into_iter().enumerate() {
        let error_owned = scripted_error.to_string();
        host.set_wake_script(move || {
            let err = error_owned.clone();
            async move { Err(err) }
        });
        let msg = root_wake_message(
            ORCHESTRATOR_FQN,
            format_file_notification(SAMPLE_NOTICE_PATH),
        );
        let file = write_outbox_message(&fx.outbox_dir, &msg);
        let err = poller
            .deliver_wake(&host, &msg)
            .await
            .expect_err("permanent config/duplicate error must fail");
        assert_eq!(err, scripted_error);
        assert_eq!(host.wake_calls(), idx + 1);

        poller.record_message_outcome(file.clone(), Err(err)).await;
        assert!(poller.retry_tracker.is_empty(), "case {idx}");
        assert!(!file.exists(), "case {idx}: outbox file must move");
        let reason_path = outbox_rejected_reason(&fx.outbox_dir, &msg.id);
        let reason = std::fs::read_to_string(&reason_path).expect("rejected reason written");
        assert!(reason.contains(scripted_error), "case {idx}: {reason}");
    }
}
