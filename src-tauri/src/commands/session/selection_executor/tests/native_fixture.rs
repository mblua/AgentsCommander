//! Shared native lifecycle fixtures and forwarding observer.

use crate::commands::session::lifecycle::LifecycleEntryAuthority;
use crate::commands::session::selection_executor::NativeLifecycleLease;
use crate::pty::manager::PtyManager;
use crate::pty::response_close::{Blocker, DetachedWork, ServiceScope, WorkQuery};
use crate::session::manager::SessionManager;
use crate::session::selection::{
    DestroyOutcome, DestroyRequest, LifecycleAdmission, LifecycleEffectGuard,
    LifecycleEntryOutcome, LifecycleExecutor, LifecycleExecutorState, LifecycleFuture,
    LifecycleLease, OpaqueFixtureInput, OpaqueFixtureOutput, RestartJobRequest, RootJobRequest,
    SelectionCoordinator, SelectionTransaction, TrustedCreateIntent, TrustedRestartIntent,
};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tauri::test::MockRuntime;
use tauri::Manager;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(crate) fn test_busy(count: usize) -> DetachedWork {
    DetachedWork::Busy {
        count,
        first: Blocker {
            pid: 42,
            start: 7,
            label: "codebase-memory-mcp",
        },
    }
}

#[derive(Clone)]
pub(crate) struct ProbeCall {
    pub(crate) id: Uuid,
    pub(crate) token: Option<Uuid>,
    pub(crate) to: Option<String>,
    pub(crate) scope: Option<ServiceScope>,
}

type ProbeHook = Box<dyn FnOnce(Option<&WorkQuery>) -> DetachedWork + Send>;
type GatePair = (
    tokio::sync::oneshot::Receiver<()>,
    std::sync::mpsc::Sender<()>,
);

struct PauseGate<K> {
    key: K,
    entered: tokio::sync::oneshot::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

fn pause_gate<K>(key: K) -> (PauseGate<K>, GatePair) {
    let (entered, reached) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    (
        PauseGate {
            key,
            entered,
            release: wait,
        },
        (reached, release),
    )
}

#[derive(Default)]
struct ProbeState {
    default: Option<DetachedWork>,
    script: VecDeque<DetachedWork>,
    calls: Vec<ProbeCall>,
    exempt_token: Option<Uuid>,
    pause: Option<PauseGate<usize>>,
    hook: Option<(Option<usize>, ProbeHook)>,
    writes: Vec<(Uuid, Vec<u8>)>,
    fail_write_at: Option<usize>,
}

#[derive(Default)]
pub(crate) struct PortTestBackend {
    kill_pause: Mutex<Option<PauseGate<Uuid>>>,
    spawn_pause: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<Uuid>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    spawns: AtomicUsize,
    live: Mutex<HashSet<Uuid>>,
    kills: Mutex<std::collections::HashMap<Uuid, usize>>,
    native_exits: Mutex<std::collections::HashMap<Uuid, NativeExitMode>>,
    probes: Mutex<ProbeState>,
    probes_done: AtomicUsize,
}

/// What the next `kill_observed` of a session proves about its native child.
pub(crate) enum NativeExitMode {
    Observed,
    Reaping(std::sync::mpsc::Receiver<()>),
    ReapFails,
}

impl PortTestBackend {
    pub(crate) fn set_native_exit(&self, id: Uuid, mode: NativeExitMode) {
        self.native_exits.lock().unwrap().insert(id, mode);
    }
    pub(crate) fn gate_kill(&self, session: Uuid) -> GatePair {
        let (gate, pair) = pause_gate(session);
        assert!(self.kill_pause.lock().unwrap().replace(gate).is_none());
        pair
    }
    pub(crate) fn gate_spawn(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<Uuid>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, entered) = tokio::sync::oneshot::channel();
        let (resume, wait) = tokio::sync::oneshot::channel();
        assert!(self
            .spawn_pause
            .lock()
            .unwrap()
            .replace((reached, wait))
            .is_none());
        (entered, resume)
    }
    pub(crate) fn set_live(&self, session_id: Uuid, live: bool) {
        let mut sessions = self.live.lock().unwrap();
        if live {
            sessions.insert(session_id);
        } else {
            sessions.remove(&session_id);
        }
    }
    pub(crate) fn spawn_count(&self) -> usize {
        self.spawns.load(Ordering::Acquire)
    }
    pub(crate) fn kill_count(&self, session_id: Uuid) -> usize {
        self.kills
            .lock()
            .unwrap()
            .get(&session_id)
            .copied()
            .unwrap_or_default()
    }
    pub(crate) fn set_work(&self, work: DetachedWork) {
        self.probes.lock().unwrap().default = Some(work);
    }
    pub(crate) fn script_work(&self, items: impl IntoIterator<Item = DetachedWork>) {
        self.probes.lock().unwrap().script.extend(items);
    }
    pub(crate) fn set_exempt_token(&self, token: Option<Uuid>) {
        self.probes.lock().unwrap().exempt_token = token;
    }
    pub(crate) fn probe_calls(&self) -> Vec<ProbeCall> {
        self.probes.lock().unwrap().calls.clone()
    }
    pub(crate) fn probe_count(&self) -> usize {
        self.probes.lock().unwrap().calls.len()
    }
    pub(crate) fn probes_done(&self) -> usize {
        self.probes_done.load(Ordering::Acquire)
    }
    pub(crate) fn pause_probe(&self, nth: usize) -> GatePair {
        let (gate, pair) = pause_gate(nth);
        assert!(self.probes.lock().unwrap().pause.replace(gate).is_none());
        pair
    }
    pub(crate) fn hook_probe(
        &self,
        nth: Option<usize>,
        hook: impl FnOnce(Option<&WorkQuery>) -> DetachedWork + Send + 'static,
    ) {
        assert!(self
            .probes
            .lock()
            .unwrap()
            .hook
            .replace((nth, Box::new(hook)))
            .is_none());
    }
    pub(crate) fn written_bytes(&self, id: Uuid) -> Vec<Vec<u8>> {
        self.probes
            .lock()
            .unwrap()
            .writes
            .iter()
            .filter(|(wid, _)| *wid == id)
            .map(|(_, bytes)| bytes.clone())
            .collect()
    }
    #[allow(dead_code, reason = "shared with P04 blocker-notice tests")]
    pub(crate) fn set_fail_write_at(&self, index: Option<usize>) {
        self.probes.lock().unwrap().fail_write_at = index;
    }
    pub(crate) fn probe_live_input(
        &self,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        use crate::pty::backend::PtyBackend;
        self.write(
            &crate::pty::manager::BackendWriteAuthority::for_backend_test(),
            id,
            data,
        )
    }
}

impl crate::pty::backend::PtyBackend for PortTestBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        spec: crate::pty::backend::BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), crate::errors::AppError>> {
        Box::pin(async move {
            self.spawns.fetch_add(1, Ordering::AcqRel);
            let gate = self.spawn_pause.lock().unwrap().take();
            if let Some((reached, resume)) = gate {
                let _ = reached.send(spec.id);
                let _ = resume.await;
            }
            self.set_live(spec.id, true);
            Ok(())
        })
    }

    fn write(
        &self,
        _authority: &crate::pty::manager::BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        if !self.live.lock().unwrap().contains(&id) {
            return Err(crate::errors::AppError::SessionNotFound(id.to_string()));
        }
        if !data.is_empty() {
            let mut state = self.probes.lock().unwrap();
            let index = state.writes.len();
            if state.fail_write_at == Some(index) {
                return Err(crate::errors::AppError::PtyError(
                    "scripted_write_failure".to_string(),
                ));
            }
            state.writes.push((id, data.to_vec()));
        }
        Ok(())
    }

    fn resize(&self, id: Uuid, _cols: u16, _rows: u16) -> Result<(), crate::errors::AppError> {
        self.write(
            &crate::pty::manager::BackendWriteAuthority::for_backend_test(),
            id,
            &[],
        )
    }

    fn kill(&self, id: Uuid) -> Result<(), crate::errors::AppError> {
        let gate = {
            let mut pause = self.kill_pause.lock().unwrap();
            pause.take_if(|gate| gate.key == id)
        };
        if let Some(gate) = gate {
            gate.entered
                .send(())
                .expect("kill gate observer must remain");
            gate.release
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("kill gate requires explicit release before its deadline");
        }
        *self.kills.lock().unwrap().entry(id).or_default() += 1;
        self.set_live(id, false);
        Ok(())
    }

    fn kill_observed(
        &self,
        id: Uuid,
    ) -> Result<crate::pty::backend::NativeExit, crate::errors::AppError> {
        use crate::pty::backend::NativeExit;
        self.kill(id)?;
        let mode = self.native_exits.lock().unwrap().remove(&id);
        Ok(match mode {
            None => NativeExit::Unobserved,
            Some(NativeExitMode::Observed) => NativeExit::Observed,
            Some(NativeExitMode::Reaping(gate)) => {
                NativeExit::Reaping(std::thread::spawn(move || {
                    let _ = gate.recv();
                    Ok(())
                }))
            }
            Some(NativeExitMode::ReapFails) => {
                NativeExit::Reaping(std::thread::spawn(|| Err("reap failed".to_owned())))
            }
        })
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.live.lock().unwrap().contains(&id)
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, id: Uuid) -> Option<(u16, u16)> {
        self.has_session(id).then_some((30, 120))
    }

    fn get_screen_rows(&self, _id: Uuid) -> crate::pty::context_scrape::ScreenRowsRead {
        crate::pty::context_scrape::ScreenRowsRead::SessionOver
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

    fn detached_work(&self, id: Uuid, query: Option<&WorkQuery>) -> Option<DetachedWork> {
        let (hook, scripted, exempt, pause) = {
            let mut state = self.probes.lock().unwrap();
            state.calls.push(ProbeCall {
                id,
                token: query.map(|q| q.token),
                to: query.map(|q| q.to.clone()),
                scope: query.and_then(|q| q.scope.clone()),
            });
            let n = state.calls.len();
            let hook = state
                .hook
                .take_if(|(nth, _)| nth.is_none_or(|k| k == n))
                .map(|(_, h)| h);
            let scripted = if hook.is_none() {
                state
                    .script
                    .pop_front()
                    .unwrap_or_else(|| state.default.unwrap_or(DetachedWork::Clear))
            } else {
                DetachedWork::Clear
            };
            let pause = state.pause.take_if(|g| g.key == n);
            (hook, scripted, state.exempt_token, pause)
        };
        let mut result = hook.map_or(scripted, |hook| hook(query));
        if exempt.is_some_and(|tok| {
            matches!(result, DetachedWork::Clear) && query.map(|q| q.token) != Some(tok)
        }) {
            result = test_busy(1);
        }
        if let Some(pause) = pause {
            let _ = pause.entered.send(());
            let _ = pause
                .release
                .recv_timeout(std::time::Duration::from_secs(30));
        }
        self.probes_done.fetch_add(1, Ordering::AcqRel);
        Some(result)
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

#[derive(Clone)]
pub(crate) struct NativeReceiptRecord {
    pub(crate) trace: crate::session::selection::SelectionPortTestTrace,
    pub(crate) operation: Uuid,
    pub(crate) source: Option<Uuid>,
    pub(crate) root: bool,
    pub(crate) receipt: Arc<AtomicU8>,
    pub(crate) initial: u8,
    pub(crate) claimed: bool,
    pub(crate) outcome: Option<(bool, bool)>,
}

struct NativePause {
    reached: tokio::sync::oneshot::Sender<(bool, bool, u8)>,
    resume: tokio::sync::oneshot::Receiver<()>,
}
struct RootDirectoryRecord {
    operation: Uuid,
    nonce: Uuid,
    result: Result<String, String>,
}
#[derive(Default)]
pub(crate) struct NativeSchedule {
    before: Mutex<Option<NativePause>>,
    after: Mutex<Option<NativePause>>,
    root_outcomes: Mutex<Vec<RootDirectoryRecord>>,
    traces:
        Mutex<std::collections::HashMap<Uuid, crate::session::selection::SelectionPortTestTrace>>,
    waiting: tokio::sync::Notify,
}
impl NativeSchedule {
    fn trace(&self, operation: Uuid) -> crate::session::selection::SelectionPortTestTrace {
        self.traces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(operation)
            .or_insert_with(|| Arc::new(Mutex::new(Vec::new())))
            .clone()
    }
    pub(crate) async fn waiting(&self) {
        self.waiting.notified().await;
    }
    pub(crate) fn root_outcomes(&self) -> Vec<(Uuid, Uuid, Result<String, String>)> {
        self.root_outcomes
            .lock()
            .unwrap()
            .iter()
            .map(|record| (record.operation, record.nonce, record.result.clone()))
            .collect()
    }
    pub(crate) fn gate(
        &self,
        after: bool,
    ) -> (
        tokio::sync::oneshot::Receiver<(bool, bool, u8)>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, observation) = tokio::sync::oneshot::channel();
        let (resume, wait) = tokio::sync::oneshot::channel();
        let gate = NativePause {
            reached,
            resume: wait,
        };
        let slot = if after { &self.after } else { &self.before };
        assert!(slot.lock().unwrap().replace(gate).is_none());
        (observation, resume)
    }
}
struct NativeReceiptObserver {
    original: Arc<dyn LifecycleExecutor<SelectionTransaction<MockRuntime>>>,
    records: Arc<Mutex<Vec<NativeReceiptRecord>>>,
    schedule: Arc<NativeSchedule>,
}

impl NativeReceiptObserver {
    async fn pause(
        &self,
        after: bool,
        t: &SelectionTransaction<MockRuntime>,
        lease: &LifecycleLease,
    ) {
        let slot = if after {
            &self.schedule.after
        } else {
            &self.schedule.before
        };
        let gate = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(gate) = gate {
            let receipt = lease
                .downcast_ref::<NativeLifecycleLease>()
                .map_or(255, |n| n.release_receipt.load(Ordering::Acquire));
            let _ = gate.reached.send((
                t.has_accepted_lifecycle_core(),
                self.original.has_claim(lease),
                receipt,
            ));
            let _ = gate.resume.await;
        }
    }
    fn observe(&self, lease: &LifecycleLease, outcome: &LifecycleEntryOutcome) {
        let Some(native) = lease.downcast_ref::<NativeLifecycleLease>() else {
            return;
        };
        let mut records = self
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(record) = records
            .iter_mut()
            .find(|record| Arc::ptr_eq(&record.receipt, &native.release_receipt))
        {
            record.outcome = Some(match outcome {
                LifecycleEntryOutcome::Interrupted => (false, false),
                LifecycleEntryOutcome::Returned(result) => (true, result.is_ok()),
            });
        }
    }
}

impl LifecycleExecutor<SelectionTransaction<MockRuntime>> for NativeReceiptObserver {
    fn prepare<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        operation: Uuid,
        source: Option<Uuid>,
        root: bool,
        directory: Option<&'a str>,
    ) -> LifecycleFuture<'a, Result<LifecycleAdmission, String>> {
        Box::pin(async move {
            let mut admission = self
                .original
                .prepare(t, operation, source, root, directory)
                .await?;
            if let LifecycleAdmission::Ready(lease) = &mut admission {
                if let Some(native) = lease.downcast_ref::<NativeLifecycleLease>() {
                    let record = NativeReceiptRecord {
                        operation,
                        source,
                        root,
                        receipt: native.release_receipt.clone(),
                        initial: native.release_receipt.load(Ordering::Acquire),
                        claimed: native
                            .authority
                            .as_ref()
                            .is_some_and(LifecycleEntryAuthority::has_owned_claim),
                        outcome: None,
                        trace: self.schedule.trace(operation),
                    };
                    lease.port_test_attach_trace(record.trace.clone());
                    self.records
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(record);
                }
            }
            if matches!(admission, LifecycleAdmission::Waiting) {
                self.schedule.waiting.notify_one();
            }
            Ok(admission)
        })
    }

    fn validate<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        lease: &'a mut LifecycleLease,
    ) -> LifecycleFuture<'a, bool> {
        self.original.validate(t, lease)
    }

    fn has_claim(&self, lease: &LifecycleLease) -> bool {
        self.original.has_claim(lease)
    }

    fn release(&self, lease: LifecycleLease) -> bool {
        self.original.release(lease)
    }

    fn ensure_root_directory(&self, effect: LifecycleEffectGuard) -> Result<String, String> {
        let identity = effect.port_test_identity();
        let result = self.original.ensure_root_directory(effect);
        self.schedule
            .trace(identity.0)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((
                identity.0,
                identity.1,
                crate::session::selection::SelectionPortTestEvent::RootDirectoryComplete(
                    result.is_ok(),
                ),
            ));
        self.schedule
            .root_outcomes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(RootDirectoryRecord {
                operation: identity.0,
                nonce: identity.1,
                result: result.clone(),
            });
        result
    }

    fn destroy<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        request: DestroyRequest,
    ) -> LifecycleFuture<'a, Result<DestroyOutcome, String>> {
        self.original.destroy(t, request)
    }

    fn restart<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        request: RestartJobRequest,
        lease: &'a LifecycleLease,
    ) -> LifecycleFuture<'a, LifecycleEntryOutcome> {
        Box::pin(async move {
            self.pause(false, t, lease).await;
            let outcome = self.original.restart(t, request, lease).await;
            self.observe(lease, &outcome);
            self.pause(true, t, lease).await;
            outcome
        })
    }

    fn root<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        request: RootJobRequest,
        lease: &'a LifecycleLease,
    ) -> LifecycleFuture<'a, LifecycleEntryOutcome> {
        Box::pin(async move {
            self.pause(false, t, lease).await;
            let outcome = self.original.root(t, request, lease).await;
            self.observe(lease, &outcome);
            self.pause(true, t, lease).await;
            outcome
        })
    }

    fn conditional_close<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        ticket: crate::pty::manager::ResponseCloseTicket,
    ) -> LifecycleFuture<'a, Result<(), String>> {
        self.original.conditional_close(t, ticket)
    }

    fn reconcile<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
    ) -> LifecycleFuture<'a, ()> {
        self.original.reconcile(t)
    }

    fn complete_retirement<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        id: Uuid,
    ) -> LifecycleFuture<'a, ()> {
        self.original.complete_retirement(t, id)
    }

    fn execute_fixture<'a>(
        &'a self,
        t: &'a SelectionTransaction<MockRuntime>,
        input: OpaqueFixtureInput,
    ) -> LifecycleFuture<'a, OpaqueFixtureOutput> {
        self.original.execute_fixture(t, input)
    }
}

pub(crate) struct NativeFixture {
    pub(crate) app: tauri::App<MockRuntime>,
    pub(crate) coordinator: SelectionCoordinator,
    pub(crate) manager: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(crate) pty: Arc<Mutex<PtyManager>>,
    pub(crate) source: Uuid,
    pub(crate) cwd: tempfile::TempDir,
    records: Arc<Mutex<Vec<NativeReceiptRecord>>>,
    pub(crate) schedule: Arc<NativeSchedule>,
    pub(crate) backend: Arc<PortTestBackend>,
}

/// Child-process identity and designated test configuration every native fixture requires.
fn assert_native_fixture_environment() {
    let marker = std::env::var("AC_P17_CARRIER_CHILD").unwrap();
    let identity = std::env::var("AC_P17_CARRIER_IDENTITY").unwrap();
    let (id, name) = identity.split_once('\n').unwrap();
    assert_eq!(name, marker);
    assert!(!Uuid::parse_str(id).unwrap().is_nil());
    let configured = std::env::var("AGENTSCOMMANDER_TEST_CONFIG_DIR")
        .expect("native fixtures require designated test configuration");
    assert_eq!(
        crate::config::config_dir().unwrap(),
        PathBuf::from(configured)
    );
}

async fn archived_source_session(
    manager: &Arc<tokio::sync::RwLock<SessionManager>>,
    cwd: &tempfile::TempDir,
) -> Uuid {
    manager
        .read()
        .await
        .create_session(
            "shell".into(),
            Vec::new(),
            cwd.path().to_string_lossy().into_owned(),
            None,
            None,
            Vec::new(),
            false,
            crate::pty::backend::SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap()
        .id
}

fn native_message_store() -> (
    tempfile::TempDir,
    crate::api::message_store::PtyInputTargetGateState,
    Arc<crate::api::message_store::MessageStore>,
) {
    let store_dir = tempfile::tempdir().unwrap();
    let store_root = crate::path_utils::normalize_windows_verbatim_path_buf(
        &std::fs::canonicalize(store_dir.path()).unwrap(),
    );
    let gate = crate::api::message_store::PtyInputTargetGateState::for_root(store_root.clone());
    let store = Arc::new(
        crate::api::message_store::MessageStore::open(
            store_root.join(crate::api::message_store::DB_FILENAME),
        )
        .unwrap(),
    );
    (store_dir, gate, store)
}

impl NativeFixture {
    pub(crate) fn receipt_records(&self) -> Vec<NativeReceiptRecord> {
        self.records.lock().unwrap().clone()
    }
    pub(crate) async fn new() -> Self {
        Self::build(true).await
    }
    pub(crate) async fn build(archived: bool) -> Self {
        Self::build_with_monitor(
            archived,
            Arc::new(crate::resource_monitor::ResourceMonitorState::new()),
        )
        .await
    }

    pub(crate) async fn build_with_monitor(
        archived: bool,
        monitor: Arc<crate::resource_monitor::ResourceMonitorState>,
    ) -> Self {
        assert_native_fixture_environment();
        let cwd = tempfile::tempdir().unwrap();
        let owners = crate::app_state::AppOwners::new();
        let manager = Arc::new(tokio::sync::RwLock::new(
            SessionManager::with_activity_coalescer(owners.activity.clone()),
        ));
        let source = if archived {
            archived_source_session(&manager, &cwd).await
        } else {
            Uuid::nil()
        };
        let backend = Arc::new(PortTestBackend::default());
        let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
        let coordinator = SelectionCoordinator::new(manager.clone(), CancellationToken::new());
        let settings = crate::config::settings::new_settings_state(
            crate::config::settings::AppSettings::default(),
        );
        settings.write().await.agents.clear();
        settings.write().await.project_paths = vec![cwd.path().to_string_lossy().into_owned()];
        if archived {
            settings.write().await.archived_project_paths =
                vec![cwd.path().to_string_lossy().into_owned()];
        }
        let schedule = Arc::new(NativeSchedule::default());
        let records = Arc::new(Mutex::new(Vec::new()));
        let original = crate::commands::session::selection_executor::state::<MockRuntime>()
            .get()
            .clone();
        let observer: Arc<dyn LifecycleExecutor<SelectionTransaction<MockRuntime>>> =
            Arc::new(NativeReceiptObserver {
                original,
                records: records.clone(),
                schedule: schedule.clone(),
            });
        let captures = Arc::new(crate::capture::registry::CaptureRegistry::new());
        let telegram: crate::telegram::manager::TelegramBridgeState =
            Arc::new(tokio::sync::Mutex::new(
                crate::telegram::manager::TelegramBridgeManager::with_captures(
                    Arc::new(Mutex::new(std::collections::HashMap::new())),
                    captures.clone(),
                ),
            ));
        let (store_dir, gate, store) = native_message_store();
        let app = tauri::test::mock_builder()
            .manage(owners)
            .manage(manager.clone())
            .manage(pty.clone())
            .manage(coordinator.clone())
            .manage(settings)
            .manage(monitor)
            .manage(crate::DetachedSessionsState::default())
            .manage(telegram)
            .manage(captures)
            .manage(crate::network::OutboundNetwork::new_for_tests(1))
            .manage(crate::session::warnings::new_session_warning_state())
            .manage(Arc::new(crate::pty::menu_guard::MenuGuard::new()))
            .manage(gate.clone())
            .manage(
                crate::api::message_store::MessageStoreState::with_store_and_target_gate(
                    Ok(store),
                    gate.gate.clone(),
                ),
            )
            .manage(store_dir)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        assert!(app.manage(LifecycleExecutorState::new(observer.clone())));
        assert!(Arc::ptr_eq(
            app.state::<LifecycleExecutorState<SelectionTransaction<MockRuntime>>>()
                .get(),
            &observer,
        ));
        Self {
            app,
            coordinator,
            manager,
            pty,
            source,
            cwd,
            records,
            schedule,
            backend,
        }
    }

    pub(crate) async fn running() -> Self {
        let mut f = Self::build(false).await;
        f.coordinator.start(f.app.handle().clone()).unwrap();
        f.coordinator.submit_restore_first().await.unwrap().finish();
        f.coordinator.snapshot().await.unwrap();
        f.source = f.create_source().await;
        f
    }
    pub(crate) async fn restore_source(
        &self,
        transaction: &SelectionTransaction<MockRuntime>,
    ) -> Uuid {
        let info = crate::commands::session::create_session_inner_for_restore(
            transaction,
            &self.manager,
            &self.pty,
            "test-shell".into(),
            Vec::new(),
            self.cwd.path().to_string_lossy().into_owned(),
            Some("restore source".into()),
            None,
            None,
            true,
            Vec::new(),
            true,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
        Uuid::parse_str(&info.id).unwrap()
    }
    pub(crate) async fn create_source(&self) -> Uuid {
        self.create_source_at(self.cwd.path()).await
    }
    pub(crate) async fn create_source_at(&self, cwd: &std::path::Path) -> Uuid {
        self.create_session_at(cwd, "test-shell", None).await
    }
    pub(crate) async fn create_codex_at(&self, cwd: &std::path::Path) -> Uuid {
        let settings = self.app.state::<crate::config::settings::SettingsState>();
        let mut cfg = settings.write().await;
        if !cfg.agents.iter().any(|agent| agent.id == "codex") {
            let json = serde_json::json!({
                "id": "codex", "label": "Codex", "command": "codex", "color": "#445566",
                "responseCloseHelpers": [{ "pattern": "codex-helper" }]
            });
            cfg.agents.push(serde_json::from_value(json).unwrap());
        }
        drop(cfg);
        self.create_session_at(cwd, "codex", Some("codex".into()))
            .await
    }
    async fn create_session_at(
        &self,
        cwd: &std::path::Path,
        shell: &str,
        agent_id: Option<String>,
    ) -> Uuid {
        let info = crate::commands::session::create_session_inner(
            self.app.handle(),
            &self.manager,
            &self.pty,
            shell.to_string(),
            Vec::new(),
            cwd.to_string_lossy().into_owned(),
            Some("native port source".into()),
            agent_id,
            None,
            true,
            Vec::new(),
            true,
            None,
            None,
            None,
            crate::commands::session::CreateSelectionIntent::User,
        )
        .await
        .unwrap();
        Uuid::parse_str(&info.id).unwrap()
    }
    pub(crate) fn executor(&self) -> Arc<dyn LifecycleExecutor<SelectionTransaction<MockRuntime>>> {
        self.app
            .state::<LifecycleExecutorState<SelectionTransaction<MockRuntime>>>()
            .get()
            .clone()
    }

    pub(crate) fn transaction(&self) -> SelectionTransaction<MockRuntime> {
        self.coordinator
            .port_test_transaction(self.app.handle().clone())
            .with_lifecycle_executor(self.executor())
    }

    pub(crate) fn request(&self) -> RestartJobRequest {
        RestartJobRequest {
            session_id: self.source,
            ..restart_request()
        }
    }

    pub(crate) async fn prepare(&self, operation: Uuid) -> LifecycleLease {
        let t = self.transaction();
        let LifecycleAdmission::Ready(lease) = self
            .executor()
            .prepare(&t, operation, Some(self.source), false, None)
            .await
            .unwrap()
        else {
            panic!("real original target claim required")
        };
        let records = self.records.lock().unwrap();
        let matched: Vec<_> = records
            .iter()
            .filter(|r| r.operation == operation)
            .collect();
        assert_eq!(matched.len(), 1);
        let record = matched[0];
        assert_eq!(
            (record.source, record.root, record.initial),
            (Some(self.source), false, 0)
        );
        assert!(record.claimed);
        assert!(Arc::ptr_eq(&record.receipt, &native_receipt(&lease)));
        lease
    }
}

pub(crate) fn native_receipt(lease: &LifecycleLease) -> Arc<AtomicU8> {
    lease
        .downcast_ref::<NativeLifecycleLease>()
        .unwrap()
        .release_receipt
        .clone()
}

pub(crate) fn restart_request() -> RestartJobRequest {
    RestartJobRequest {
        session_id: Uuid::new_v4(),
        agent_id: None,
        requested_profile: None,
        skip_auto_resume: None,
        activate_after: false,
        intent: TrustedRestartIntent::User,
        communication_override: None,
        enforcement: crate::config::sessions_persistence::CreationGateEnforcement::Enforce,
    }
}

pub(crate) fn root_request() -> RootJobRequest {
    RootJobRequest {
        requested_agent_id: None,
        requested_profile: None,
        skip_auto_resume_for_new_session: false,
        intent: TrustedCreateIntent::User,
        select_after: false,
    }
}
