use super::*;
use crate::config::coordinator_clocks::CoordinatorClocks;
use crate::config::sessions_persistence::{
    confirmed_rows_for_test, load_sessions_raw_from_dir_for_test, persist_initial_carrier,
    save_replacement_for_test, InitialCarrierIntent, LegacyHook, LegacyStep, PersistedSession,
    PublishedCarrier,
};
use crate::errors::AppError;
use crate::phone::mailbox::host::{LegacyBoundary, LegacyBoundaryError, LegacyMark, MailboxHost};
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::session::manager::{acquire_carrier_mutation_permit, CarrierDisposition};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use tokio::time::timeout;
use BoundaryMetadataOutcome::{Applied, Failed, Unchanged};
use LegacyBoundaryError::{IdentityLost, Unavailable};
use LegacyMark::{Cleared, Content};

const WAIT: Duration = Duration::from_secs(15);
const LOCAL: SessionBackendKind = SessionBackendKind::LocalProcess;
type Outcome = Result<BoundaryMetadataOutcome, LegacyBoundaryError>;

pub(crate) struct Destination {
    pub(crate) dir: PathBuf,
    pub(crate) clock_path: PathBuf,
    roots: Vec<String>,
    hook: Mutex<Option<Arc<LegacyHook>>>,
}

impl Destination {
    pub(crate) fn storage(&self) -> LegacyStorage {
        LegacyStorage {
            dir: Some(self.dir.clone()),
            roots: Ok(self.roots.clone()),
            hook: self.hook.lock().unwrap().take(),
        }
    }
}

// Keep transport death independent of route removal. Any additional write is a replay.
#[derive(Default)]
struct Backend {
    live: Mutex<HashSet<Uuid>>,
    writes: AtomicUsize,
}

impl PtyBackend for Backend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(&self, _: BackendSpawnSpec) -> futures::future::BoxFuture<'_, Result<(), AppError>> {
        unreachable!()
    }

    fn write(
        &self,
        _: &crate::pty::manager::BackendWriteAuthority,
        _: Uuid,
        _: &[u8],
    ) -> Result<(), AppError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn resize(&self, _: Uuid, _: u16, _: u16) -> Result<(), AppError> {
        unreachable!()
    }

    fn kill(&self, id: Uuid) -> Result<(), AppError> {
        self.live.lock().unwrap().remove(&id);
        Ok(())
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.live.lock().unwrap().contains(&id)
    }

    fn get_screen_snapshot(&self, _: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _: Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _: Uuid) -> crate::pty::context_scrape::ScreenRowsRead {
        unreachable!()
    }

    fn register_response_watcher(&self, _: Uuid, _: String, _: PathBuf) {}

    fn terminate_job_for_session(&self, _: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Coordinator,
    Member,
    RootFlag,
    RootPath,
}

struct Fixture {
    app: tauri::App<tauri::test::MockRuntime>,
    sessions: SessionManager,
    routes: Arc<Mutex<PtyManager>>,
    backend: Arc<Backend>,
    clocks: CoordinatorClocksState,
    activity: SubstantiveInputState,
    binding: LegacyBoundary,
    mark: LegacyMark,
    fqn: String,
    advances: Arc<AtomicUsize>,
    temp: tempfile::TempDir,
}

async fn create(sessions: &SessionManager, cwd: &Path, coordinator: bool) -> Session {
    fs::create_dir_all(cwd).unwrap();
    sessions
        .create_session(
            "codex".into(),
            vec![],
            cwd.to_string_lossy().into_owned(),
            Some("codex".into()),
            None,
            vec![],
            coordinator,
            LOCAL,
        )
        .await
        .unwrap()
}

impl Fixture {
    async fn new(mark: LegacyMark, role: Role) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("config");
        fs::create_dir(&dir).unwrap();
        let cwd = if role == Role::RootPath {
            dir.join(crate::config::root_agent::ROOT_AGENT_DIR_NAME)
        } else {
            temp.path().join("project/.ac/wg-1-team/__agent_lead")
        };
        let sessions = SessionManager::new();
        let row = create(&sessions, &cwd, role == Role::Coordinator).await;
        let id = row.id;
        if role == Role::RootFlag {
            sessions.set_is_root_agent(id, true).await;
        }
        sessions
            .set_start_fresh_on_restore(id, mark == Content)
            .await;
        let original = SessionInfo::from(&sessions.get_session(id).await.unwrap());
        let fqn = crate::config::teams::agent_fqn_from_path(&original.working_directory);
        let backend = Arc::new(Backend::default());
        backend.live.lock().unwrap().insert(id);
        let routes = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
        routes.lock().unwrap().try_record_route(id, LOCAL).unwrap();
        let binding = LegacyBoundary {
            session_id: id,
            clear: resolve_logical_command_text(&original.shell, LogicalPtyCommand::Clear).unwrap(),
            original,
            route: Arc::new(PtyManager::authority_route_proof(&routes, id).unwrap()),
        };
        let clocks = Arc::new(Mutex::new(CoordinatorClocks::default()));
        let activity = crate::pty::input_activity::new_state();
        activity.lock().unwrap().feed(id, b"draft");
        let app = tauri::test::mock_builder()
            .manage(Arc::new(tokio::sync::RwLock::new(sessions.clone())))
            .manage(routes.clone())
            .manage(clocks.clone())
            .manage(activity.clone())
            .manage(Destination {
                clock_path: dir.join("clocks.json"),
                dir,
                roots: vec![temp.path().to_string_lossy().into_owned()],
                hook: Mutex::new(None),
            })
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let fixture = Self {
            app,
            sessions,
            routes,
            backend,
            clocks,
            activity,
            binding,
            mark,
            fqn,
            temp,
            advances: Arc::default(),
        };
        fixture.set_mirror(mark == Content);
        fixture
    }

    fn dest(&self) -> tauri::State<'_, Destination> {
        self.app.state::<Destination>()
    }

    fn id(&self) -> Uuid {
        self.binding.session_id
    }

    fn mirror(&self) -> bool {
        self.clocks
            .lock()
            .unwrap()
            .start_fresh_at(&self.fqn)
            .is_some()
    }

    fn set_mirror(&self, fresh: bool) {
        let map = {
            let mut clocks = self.clocks.lock().unwrap();
            if fresh {
                clocks.mark_start_fresh(&self.fqn, chrono::Utc::now());
            } else {
                clocks.clear_start_fresh(&self.fqn);
            }
            clocks.snapshot()
        };
        coordinator_clocks::save_map_to(&self.dest().clock_path, &map).unwrap();
    }

    fn assert_mirror(&self, fresh: bool) {
        assert_eq!(self.mirror(), fresh);
        let path = self.dest().clock_path.clone();
        assert!(path.is_file());
        let disk = coordinator_clocks::load_from(&path);
        assert_eq!(disk.start_fresh_at(&self.fqn).is_some(), fresh);
    }

    async fn record(&self, id: Uuid) -> bool {
        self.sessions
            .get_session(id)
            .await
            .unwrap()
            .start_fresh_on_restore
    }

    fn pending(&self) -> bool {
        self.activity
            .lock()
            .unwrap()
            .pending_within(self.id(), WAIT)
    }

    fn start(&self) -> tokio::task::JoinHandle<Outcome> {
        let handle = self.app.handle().clone();
        let binding = self.binding.clone();
        let mark = self.mark;
        let advances = self.advances.clone();
        tokio::spawn(async move {
            let result = handle.mark_legacy_boundary(binding, mark).await;
            if matches!(result, Ok(Applied | Unchanged)) {
                advances.fetch_add(1, Ordering::SeqCst);
            }
            result
        })
    }

    async fn run(&self) -> Outcome {
        finish(self.start()).await
    }

    fn stopped(&self) {
        assert_eq!(self.advances.load(Ordering::SeqCst), 0);
        assert_eq!(self.backend.writes.load(Ordering::SeqCst), 0);
    }

    async fn protect_member(&self) -> PublishedCarrier {
        let cwd = self.temp.path().join("other/.ac/wg-2-team/__agent_member");
        let member = create(&self.sessions, &cwd, false).await;
        let permit = acquire_carrier_mutation_permit().await;
        let version = self
            .sessions
            .with_current_carrier_snapshot(&permit, |snapshot| snapshot.versions[&member.id])
            .await;
        drop(permit);
        let intent = InitialCarrierIntent::new(
            format!("fixture-{}:wg-2-team/member", member.id),
            member.id,
            member.token,
            version,
            fs::canonicalize(cwd).unwrap(),
        );
        let dest = self.dest();
        persist_initial_carrier(&self.sessions, dest.dir.clone(), dest.roots.clone(), intent)
            .await
            .unwrap()
            .expect("confirmed protection for C")
    }

    async fn replace(&self, fresh: bool) -> Uuid {
        let permit = acquire_carrier_mutation_permit().await;
        let id = self.id();
        self.routes.lock().unwrap().kill(id).unwrap();
        self.sessions.mark_exited(id, 0).await;
        let removed = self
            .sessions
            .remove_exited_sessions_with_carrier_permit(&[id], &permit, |_, _| {
                CarrierDisposition::Foreign
            })
            .await;
        assert_eq!(removed, 1);
        drop(permit);
        let cwd = Path::new(&self.binding.original.working_directory);
        let b = create(&self.sessions, cwd, true).await;
        assert_ne!(id, b.id);
        assert_eq!(
            crate::config::teams::agent_fqn_from_path(&b.working_directory),
            self.fqn
        );
        self.backend.live.lock().unwrap().insert(b.id);
        self.routes
            .lock()
            .unwrap()
            .try_record_route(b.id, LOCAL)
            .unwrap();
        self.set_mirror(fresh);
        self.sessions
            .set_start_fresh_on_restore(b.id, self.mirror())
            .await;
        let dest = self.dest();
        save_replacement_for_test(&self.sessions, &dest.dir, &dest.roots)
            .await
            .unwrap();
        b.id
    }

    async fn assert_published(&self, id: Uuid, fresh: bool) {
        assert_eq!(self.record(id).await, fresh);
        if id != self.id() {
            assert!(self.sessions.get_session(self.id()).await.is_none());
        }
        self.assert_mirror(fresh);
        let dest = self.dest();
        let dir = &dest.dir;
        let disk = load_sessions_raw_from_dir_for_test(dir);
        let checkpoint = confirmed_rows_for_test(dir).expect("current confirmed checkpoint");
        for rows in [&disk, &checkpoint] {
            assert_eq!(coordinators(rows), vec![(id, fresh)]);
        }
    }
}

fn coordinators(rows: &[PersistedSession]) -> Vec<(Uuid, bool)> {
    rows.iter()
        .filter(|row| row.is_coordinator)
        .map(|row| {
            let id = Uuid::parse_str(row.id.as_deref().unwrap()).unwrap();
            (id, row.start_fresh_on_restore)
        })
        .collect()
}

async fn finish(operation: tokio::task::JoinHandle<Outcome>) -> Outcome {
    timeout(WAIT, operation)
        .await
        .expect("mark timed out")
        .unwrap()
}

// The only inaccessible path during the probe is this fixture's config directory.
// On unwinding, restore it before the operation's release sender is dropped.
struct MovedConfig(PathBuf);

impl Drop for MovedConfig {
    fn drop(&mut self) {
        let _ = fs::rename(self.0.with_extension("away"), &self.0);
    }
}

#[derive(Default)]
struct Observations {
    effects: usize,
    prepared: Vec<Vec<(Uuid, bool)>>,
    saves: Vec<Vec<(Uuid, bool)>>,
}

struct Pause {
    release: mpsc::Sender<()>,
    operation: tokio::task::JoinHandle<Outcome>,
    observed: Arc<Mutex<Observations>>,
}

impl Pause {
    fn at(f: &Fixture, target: LegacyStep, fail_prepare: bool) -> Self {
        let dir = f.dest().dir.clone();
        let (reached, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let barrier = Mutex::new(Some((reached, resume)));
        let observed = Arc::new(Mutex::new(Observations::default()));
        let trace = observed.clone();
        let moved = Mutex::new(None);
        let forced = std::sync::atomic::AtomicBool::new(false);
        *f.dest().hook.lock().unwrap() = Some(Arc::new(move |path, step, rows| {
            if path != dir {
                return Err("unexpected fixture directory".into());
            }
            match step {
                LegacyStep::Effect => trace.lock().unwrap().effects += 1,
                LegacyStep::BeforeProbe
                    if target == LegacyStep::UnknownSlot
                        && !forced.swap(true, Ordering::SeqCst) =>
                {
                    fs::rename(path, path.with_extension("away")).map_err(|e| e.to_string())?;
                    *moved.lock().unwrap() = Some(MovedConfig(path.to_path_buf()));
                }
                LegacyStep::BeforeSave => {
                    trace.lock().unwrap().saves.push(coordinators(rows));
                    if target == LegacyStep::Recapture && !forced.swap(true, Ordering::SeqCst) {
                        return Ok(true);
                    }
                }
                LegacyStep::Preparing if fail_prepare => return Err("preparation failed".into()),
                LegacyStep::Prepared => trace.lock().unwrap().prepared.push(coordinators(rows)),
                _ => {}
            }
            if step == target {
                let once = barrier.lock().unwrap().take();
                if let Some((send, resume)) = once {
                    send.send((coordinators(rows), moved.lock().unwrap().take()))
                        .map_err(|_| "observer dropped")?;
                    tokio::task::block_in_place(|| resume.recv_timeout(WAIT))
                        .map_err(|_| "release timed out")?;
                }
            }
            Ok(false)
        }));
        let operation = f.start();
        let (rows, moved) = waiting.recv_timeout(WAIT).expect("operation never paused");
        if matches!(target, LegacyStep::UnknownSlot | LegacyStep::Recapture) {
            assert_eq!(rows, vec![(f.id(), f.mark == Cleared)]);
        }
        if target == LegacyStep::UnknownSlot {
            assert!(!f.dest().dir.exists());
            drop(moved.expect("probe ran while directory was unavailable"));
            assert!(f.dest().dir.is_dir());
        }
        Self {
            release,
            operation,
            observed,
        }
    }

    async fn resume(self, expected: Outcome, effects: usize) -> Arc<Mutex<Observations>> {
        self.release.send(()).unwrap();
        assert_eq!(finish(self.operation).await, expected);
        assert_eq!(self.observed.lock().unwrap().effects, effects);
        self.observed
    }
}

#[derive(Clone, Copy, PartialEq)]
enum AfterDrop {
    Replace,
    Retain,
    Fail,
    Reroute,
}

async fn recapture(mark: LegacyMark, target: LegacyStep, action: AfterDrop) {
    let f = Fixture::new(mark, Role::Coordinator).await;
    let fresh = mark == Cleared;
    let carrier = f.protect_member().await;
    f.assert_published(f.id(), !fresh).await;
    let pause = Pause::at(&f, target, action == AfterDrop::Fail);
    drop(carrier);
    assert_eq!(f.record(f.id()).await, fresh);
    f.assert_mirror(fresh);
    assert_eq!(f.pending(), !fresh);
    // A reset replay would erase this newer input.
    f.activity.lock().unwrap().feed(f.id(), b"after");
    let (id, value, result) = match action {
        AfterDrop::Replace => {
            let b = f.replace(!fresh).await;
            f.assert_published(b, !fresh).await;
            (b, !fresh, Err(IdentityLost))
        }
        AfterDrop::Retain => (f.id(), fresh, Ok(Applied)),
        AfterDrop::Fail => (f.id(), fresh, Ok(Failed)),
        AfterDrop::Reroute => {
            let routes = f.routes.lock().unwrap();
            routes.remove_route_if_kind(f.id(), LOCAL);
            routes.try_record_route(f.id(), LOCAL).unwrap();
            (f.id(), fresh, Err(IdentityLost))
        }
    };
    let observed = pause.resume(result, 1).await;
    assert!(f.pending());
    if action != AfterDrop::Retain {
        f.stopped();
    }
    if action == AfterDrop::Fail {
        assert!(observed.lock().unwrap().prepared.is_empty());
        assert_eq!(f.record(id).await, fresh);
        f.assert_mirror(fresh);
        let dest = f.dest();
        let dir = &dest.dir;
        for rows in [
            load_sessions_raw_from_dir_for_test(dir),
            confirmed_rows_for_test(dir).unwrap(),
        ] {
            assert_eq!(coordinators(&rows), vec![(id, !fresh)]);
        }
        return;
    }
    {
        let trace = observed.lock().unwrap();
        let skip = usize::from(target == LegacyStep::Recapture);
        assert!(!trace.prepared.is_empty());
        assert!(trace.saves.len() > skip);
        for rows in trace.prepared.iter().chain(&trace.saves[skip..]) {
            assert_eq!(rows, &[(id, value)]);
        }
    }
    f.assert_published(id, value).await;
    if action == AfterDrop::Retain {
        assert_eq!(f.run().await, Ok(Unchanged));
        f.assert_published(id, value).await;
        assert_eq!(f.advances.load(Ordering::SeqCst), 2);
        assert_eq!(f.backend.writes.load(Ordering::SeqCst), 0);
    }
}

async fn check_recapture(target: LegacyStep) {
    for mark in [Cleared, Content] {
        for action in [
            AfterDrop::Replace,
            AfterDrop::Retain,
            AfterDrop::Fail,
            AfterDrop::Reroute,
        ] {
            timeout(WAIT, recapture(mark, target, action))
                .await
                .expect("recapture timed out");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_unknown_directory_rebuilds_current_rows() {
    check_recapture(LegacyStep::UnknownSlot).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_stale_epoch_rebuilds_current_rows() {
    check_recapture(LegacyStep::Recapture).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_replacement_before_permit_leaves_successor_intact() {
    for mark in [Cleared, Content] {
        let f = Fixture::new(mark, Role::Coordinator).await;
        let pause = Pause::at(&f, LegacyStep::BeforePermit, false);
        let b = timeout(WAIT, f.replace(mark == Content)).await.unwrap();
        f.assert_published(b, mark == Content).await;
        pause.resume(Err(IdentityLost), 0).await;
        f.assert_published(b, mark == Content).await;
        assert!(f.pending());
        f.stopped();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_dead_backend_before_route_removal_cannot_mark() {
    for mark in [Cleared, Content] {
        let f = Fixture::new(mark, Role::Coordinator).await;
        let pause = Pause::at(&f, LegacyStep::BeforeManager, false);
        // Kill has returned, but A's session and original route still exist.
        f.routes
            .lock()
            .unwrap()
            .backend_for_kind(LOCAL)
            .kill(f.id())
            .unwrap();
        assert_eq!(f.routes.lock().unwrap().backend_kind(f.id()), Some(LOCAL));
        let inherited = f.mirror();
        let cwd = Path::new(&f.binding.original.working_directory);
        let mut publication = Box::pin(create(&f.sessions, cwd, true));
        assert!(futures::poll!(&mut publication).is_pending());
        pause.resume(Err(IdentityLost), 0).await;
        let b = timeout(WAIT, publication).await.unwrap();
        assert_ne!(b.id, f.id());
        f.sessions.set_start_fresh_on_restore(b.id, inherited).await;
        assert_eq!(f.record(f.id()).await, mark == Content);
        assert_eq!(f.record(b.id).await, mark == Content);
        f.assert_mirror(mark == Content);
        assert!(f.pending());
        f.stopped();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_winning_mark_is_visible_before_retirement() {
    for mark in [Cleared, Content] {
        let f = Fixture::new(mark, Role::Coordinator).await;
        let pause = Pause::at(&f, LegacyStep::BeforeManager, false);
        let mut retirement = Box::pin(acquire_carrier_mutation_permit());
        assert!(futures::poll!(&mut retirement).is_pending());
        pause.release.send(()).unwrap();
        let permit = timeout(WAIT, retirement).await.unwrap();
        f.routes.lock().unwrap().kill(f.id()).unwrap();
        let inherited = f.mirror();
        assert_eq!(inherited, mark == Cleared);
        assert_eq!(f.record(f.id()).await, inherited);
        drop(permit);
        // The original effect won. Losing the route during save still stops continuation.
        assert_eq!(finish(pause.operation).await, Err(IdentityLost));
        assert_eq!(pause.observed.lock().unwrap().effects, 1);
        let b = timeout(WAIT, f.replace(inherited)).await.unwrap();
        f.assert_published(b, mark == Cleared).await;
        f.stopped();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_rejects_missing_or_republished_route() {
    for mark in [Cleared, Content] {
        for republish in [false, true] {
            let f = Fixture::new(mark, Role::Coordinator).await;
            let pause = Pause::at(&f, LegacyStep::BeforeManager, false);
            {
                let routes = f.routes.lock().unwrap();
                routes.remove_route_if_kind(f.id(), LOCAL);
                if republish {
                    routes.try_record_route(f.id(), LOCAL).unwrap();
                }
            }
            pause.resume(Err(IdentityLost), 0).await;
            assert_eq!(f.record(f.id()).await, mark == Content);
            f.assert_mirror(mark == Content);
            assert!(f.pending());
            f.stopped();
        }
    }
}

#[tokio::test]
async fn session_fifo_handoff_same_uuid_does_not_authorize_changed_binding() {
    for mark in [Cleared, Content] {
        let mut f = Fixture::new(mark, Role::Coordinator).await;
        let original = f.binding.clone();
        let mutations: &[fn(&mut LegacyBoundary)] = &[
            |b| b.original.token = Uuid::new_v4().to_string(),
            |b| b.original.created_at = "2000-01-01T00:00:00+00:00".into(),
            |b| b.original.id = Uuid::new_v4().to_string(),
            |b| b.original.status = SessionStatus::Exited(0),
            |b| b.original.agent_id = None,
            |b| b.original.working_directory.push_str("/other"),
            |b| b.original.backend_kind = SessionBackendKind::ContainerTransport,
            |b| b.original.shell = "pi".into(),
            |b| b.original.shell_args.push("changed".into()),
            |b| b.original.effective_shell_args = Some(vec![]),
            |b| b.original.is_coordinator = false,
            |b| b.original.is_root_agent = true,
            |b| b.clear = "/new",
        ];
        for mutate in mutations {
            f.binding = original.clone();
            mutate(&mut f.binding);
            assert_eq!(f.run().await, Err(IdentityLost));
        }
        f.binding = original;
        let permit = acquire_carrier_mutation_permit().await;
        f.sessions.mark_exited(f.id(), 0).await;
        drop(permit);
        assert_eq!(f.run().await, Err(IdentityLost));
        assert_eq!(f.record(f.id()).await, mark == Content);
        f.assert_mirror(mark == Content);
        assert!(f.pending());
        f.stopped();
    }
}

// Block only the test driver thread. The operation runs on the runtime workers.
fn assert_busy(f: &Fixture) {
    let operation = f.start();
    let (send, receive) = mpsc::channel();
    tokio::spawn(async move {
        let _ = send.send(operation.await);
    });
    assert_eq!(
        receive.recv_timeout(WAIT).unwrap().unwrap(),
        Err(Unavailable)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_fifo_handoff_busy_guards_do_not_wait_or_change_either_half() {
    for mark in [Cleared, Content] {
        let f = Fixture::new(mark, Role::Coordinator).await;
        {
            let _manager = f.routes.lock().unwrap();
            assert_busy(&f);
        }
        {
            let _clocks = f.clocks.lock().unwrap();
            assert_busy(&f);
        }
        {
            let writer = PtyManager::acquire_input_writer(&f.routes, f.id())
                .await
                .unwrap();
            let _route = PtyManager::lock_route_for_write(&writer).unwrap();
            assert_busy(&f);
        }
        f.routes.lock().unwrap().poison_route_registry_for_test();
        assert_busy(&f);
        f.routes
            .lock()
            .unwrap()
            .clear_route_registry_poison_for_test();
        assert_eq!(f.record(f.id()).await, mark == Content);
        f.assert_mirror(mark == Content);
        assert!(f.pending());
        f.stopped();
    }
}

#[tokio::test]
async fn session_fifo_handoff_root_skips_only_clear_and_members_skip_mirror() {
    for role in [Role::RootPath, Role::RootFlag, Role::Member] {
        for mark in [Cleared, Content] {
            let f = Fixture::new(mark, role).await;
            let skipped = mark == Cleared && role != Role::Member;
            assert_eq!(f.run().await, Ok(if skipped { Unchanged } else { Applied }));
            assert_eq!(f.record(f.id()).await, mark == Cleared && !skipped);
            f.assert_mirror(mark == Content);
            assert_eq!(f.pending(), mark == Content);
            assert_eq!(f.run().await, Ok(Unchanged));
        }
    }
}

#[tokio::test]
async fn session_fifo_handoff_independent_save_failures_dominate_without_rollback() {
    for mark in [Cleared, Content] {
        for mirror_fails in [false, true] {
            let f = Fixture::new(mark, Role::Coordinator).await;
            let dest = f.dest();
            let sessions = dest.dir.join("sessions.json");
            if mirror_fails {
                fs::remove_file(&dest.clock_path).unwrap();
                fs::create_dir(&dest.clock_path).unwrap();
            } else {
                fs::create_dir(&sessions).unwrap();
            }
            assert_eq!(f.run().await, Ok(Failed));
            assert_eq!(f.mirror(), mark == Cleared);
            assert_eq!(f.record(f.id()).await, mark == Cleared);
            if mirror_fails {
                let saved = load_sessions_raw_from_dir_for_test(&dest.dir);
                assert_eq!(coordinators(&saved), vec![(f.id(), mark == Cleared)]);
            } else {
                f.assert_mirror(mark == Cleared);
                assert!(confirmed_rows_for_test(&dest.dir).is_none());
            }
            f.stopped();
        }
    }
}

#[tokio::test]
async fn session_fifo_handoff_suppression_preserves_successful_no_write() {
    use crate::config::instance_artifacts::AGENTS_INSTANCE_FILE_NAME;
    use crate::config::settings::{
        agents_layer_unreadable_for_dir, load_settings_from_path, settings_fixture_path,
    };
    for mark in [Cleared, Content] {
        let f = Fixture::new(mark, Role::Coordinator).await;
        let dest = f.dest();
        let dir = &dest.dir;
        let settings = settings_fixture_path(dir);
        let agents = dir.join(AGENTS_INSTANCE_FILE_NAME);
        fs::write(
            &settings,
            r#"{"defaultShell":"codex","defaultShellArgs":[]}"#,
        )
        .unwrap();
        fs::write(&agents, "{").unwrap();
        load_settings_from_path(&settings);
        assert!(agents_layer_unreadable_for_dir(dir));
        let outcome = f.run().await;
        fs::write(agents, r#"{"agents":[]}"#).unwrap();
        load_settings_from_path(&settings);
        assert!(!agents_layer_unreadable_for_dir(dir));
        assert_eq!(outcome, Ok(Applied));
        assert!(!dir.join("sessions.json").exists());
        assert!(confirmed_rows_for_test(dir).is_none());
        f.assert_mirror(mark == Cleared);
        assert_eq!(f.record(f.id()).await, mark == Cleared);
    }
}

#[tokio::test]
async fn session_fifo_handoff_pending_rows_never_reach_the_effect() {
    let f = Fixture::new(Cleared, Role::Coordinator).await;
    let pending = f
        .sessions
        .insert_pending_session_for_test(f.temp.path().to_string_lossy().into_owned())
        .await;
    for value in [true, false] {
        let result = persist_legacy_boundary(
            f.sessions.clone(),
            f.dest().storage(),
            pending,
            Some(value),
            |_| true,
            |_| Ok(()),
        )
        .await;
        assert_eq!(result, Err(LegacyMarkError::IdentityLost));
    }
    assert!(!f.dest().dir.join("sessions.json").exists());
}

#[tokio::test]
async fn session_fifo_handoff_route_checks_session_and_backend_inside_original_generation() {
    let f = Fixture::new(Cleared, Role::Coordinator).await;
    let route = &f.binding.route;
    let container = SessionBackendKind::ContainerTransport;
    for (id, kind) in [(Uuid::new_v4(), LOCAL), (f.id(), container)] {
        assert_eq!(
            route.try_legacy_boundary(id, kind, || panic!("wrong route")),
            Ok(None::<()>)
        );
    }
    assert_eq!(
        route.try_legacy_boundary(f.id(), LOCAL, || true),
        Ok(Some(true))
    );
}
