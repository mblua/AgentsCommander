use super::*;
use crate::commands::session::tests::{
    close_test_coordinator, create_scripted_session, session_test_app_with_store, test_settings,
    ScriptedSpawnBackend, SessionTestStoreState,
};
use crate::commands::session::{create_session_inner, CreateSelectionIntent};
use crate::config::coordinator_clocks::{load_from, save_map_to, CoordinatorClocks};
use crate::errors::AppError;
use crate::pty::{
    backend::{BackendSpawnSpec, PtyBackend},
    context_scrape::ScreenRowsRead,
    manager::{BackendWriteAuthority, PtyManager},
    output::PtyScreenSnapshot,
};
use crate::session::session::SessionInfo;
use crate::test_support::{case_child, case_done, run_case};
use std::path::Path;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};
use tauri::Listener;

const ROTATION_SENTINEL: &str = "remembered bytes";
const DIRTY_TASK_BODY: &str = "---\ntitle: 'Active Work'\n---\nInvestigating #6242\n";
type TestApp = tauri::App<tauri::test::MockRuntime>;

fn ensure_test_root_agent_dir() {
    let root = crate::config::root_agent::root_agent_dir().expect("resolve root agent dir");
    std::fs::create_dir_all(root).expect("create test root agent dir");
}
fn vanish_dir(path: &str) {
    let gone = format!("{path}.gone");
    std::fs::rename(path, &gone).expect("rename dir away atomically");
    let _ = std::fs::remove_dir_all(&gone);
}
fn clean_outcome() -> ResetCleanCloseOutcome {
    ResetCleanCloseOutcome {
        closed: true,
        working_count: 0,
        task_cleaned: true,
        task_error: None,
        clocks_warning: None,
    }
}

struct CoordinatorForceGuard(String);
impl CoordinatorForceGuard {
    fn new(cwd: &str) -> Self {
        crate::commands::session::coordinator_create_seam::force(cwd);
        Self(cwd.to_string())
    }
}
impl Drop for CoordinatorForceGuard {
    fn drop(&mut self) {
        crate::commands::session::coordinator_create_seam::unforce(&self.0);
    }
}

#[derive(Default)]
struct FailingKillBackend(Mutex<Vec<Uuid>>);
impl PtyBackend for FailingKillBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn spawn(&self, s: BackendSpawnSpec) -> futures::future::BoxFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            s.launch_witness.mark();
            self.0.lock().unwrap().push(s.id);
            Ok(())
        })
    }
    fn write(&self, _: &BackendWriteAuthority, _: Uuid, _: &[u8]) -> Result<(), AppError> {
        Ok(())
    }
    fn resize(&self, _: Uuid, _: u16, _: u16) -> Result<(), AppError> {
        Ok(())
    }
    fn kill(&self, _: Uuid) -> Result<(), AppError> {
        Err(AppError::PtyError("synthetic kill failure".into()))
    }
    fn has_session(&self, id: Uuid) -> bool {
        self.0.lock().unwrap().contains(&id)
    }
    fn get_screen_snapshot(&self, _: Uuid) -> Option<PtyScreenSnapshot> {
        None
    }
    fn get_pty_size(&self, _: Uuid) -> Option<(u16, u16)> {
        None
    }
    fn get_screen_rows(&self, _: Uuid) -> ScreenRowsRead {
        ScreenRowsRead::SessionOver
    }
    fn register_response_watcher(&self, _: Uuid, _: String, _: PathBuf) {}
    fn terminate_job_for_session(&self, _: Uuid) -> bool {
        false
    }
    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

fn write_team_room_layout(
    ac_root: &Path,
    team: &str,
    room: &str,
    coord: &str,
    members: &[&str],
) -> PathBuf {
    let team_dir = ac_root.join(format!("_team_{team}"));
    let wg_root = ac_root.join(room);
    std::fs::create_dir_all(&team_dir).unwrap();
    let mut refs = Vec::new();
    for agent in std::iter::once(coord).chain(members.iter().copied()) {
        let replica = wg_root.join(format!("__agent_{agent}"));
        std::fs::create_dir_all(ac_root.join(format!("_agent_{agent}"))).unwrap();
        std::fs::create_dir_all(&replica).unwrap();
        let id_json = format!(
            r#"{{"identity":"../../_agent_{agent}","context":["$AGENTSCOMMANDER_CONTEXT"]}}"#
        );
        std::fs::write(replica.join("config.json"), id_json).unwrap();
        refs.push(format!("\"../_agent_{agent}\""));
    }
    let cfg = format!(
        r#"{{"agents":[{}],"coordinator":"../_agent_{coord}"}}"#,
        refs.join(",")
    );
    std::fs::write(team_dir.join("config.json"), cfg).unwrap();
    wg_root
}

type AppBundle = (
    TestApp,
    Arc<tokio::sync::RwLock<SessionManager>>,
    Arc<Mutex<PtyManager>>,
    CoordinatorClocksState,
);

fn build_test_app_with_paths(
    cascade: bool,
    backend: Arc<dyn PtyBackend>,
    manage_clocks: bool,
    project_paths: Vec<String>,
) -> AppBundle {
    let mut settings = test_settings();
    settings.coordinator_cascade_close_enabled = cascade;
    settings.project_paths = project_paths;
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(backend)));
    let app = session_test_app_with_store(
        settings,
        Arc::clone(&session_mgr),
        Arc::clone(&pty_mgr),
        SessionTestStoreState::Ready,
    );
    let clocks: CoordinatorClocksState = Arc::new(Mutex::new(CoordinatorClocks::default()));
    if manage_clocks {
        app.manage(Arc::clone(&clocks));
    }
    (app, session_mgr, pty_mgr, clocks)
}

fn build_test_app(cascade: bool, backend: Arc<dyn PtyBackend>, manage_clocks: bool) -> AppBundle {
    build_test_app_with_paths(cascade, backend, manage_clocks, Vec::new())
}

async fn spawn_codex(b: &AppBundle, cwd: &str, label: &str, skip_auto_resume: bool) -> SessionInfo {
    create_session_inner(
        b.0.handle(),
        &b.1,
        &b.2,
        "codex".into(),
        Vec::new(),
        cwd.into(),
        Some(label.into()),
        Some("codex".into()),
        Some("Codex".into()),
        true,
        Vec::new(),
        skip_auto_resume,
        None,
        None,
        None,
        CreateSelectionIntent::User,
    )
    .await
    .expect("spawn codex session")
}

struct RoomFixture {
    _temp: tempfile::TempDir,
    wg_root: PathBuf,
    coord_cwd: String,
    member_cwd: String,
    fqn: String,
    clocks_path: PathBuf,
    b: AppBundle,
    events: std::sync::mpsc::Receiver<(String, serde_json::Value)>,
}

impl RoomFixture {
    fn ready(cascade: bool) -> Self {
        ensure_test_root_agent_dir();
        Self::new(cascade, Arc::new(ScriptedSpawnBackend::default()), true)
    }
    fn new(cascade: bool, backend: Arc<dyn PtyBackend>, manage_clocks: bool) -> Self {
        Self::build(cascade, backend, manage_clocks, false)
    }
    fn with_registered_project(
        cascade: bool,
        backend: Arc<dyn PtyBackend>,
        manage_clocks: bool,
    ) -> Self {
        Self::build(cascade, backend, manage_clocks, true)
    }
    fn build(
        cascade: bool,
        backend: Arc<dyn PtyBackend>,
        manage_clocks: bool,
        register_project: bool,
    ) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        let ac_root = project.join(".ac");
        let wg_root = if register_project {
            write_team_room_layout(&ac_root, "team", "room-1-team", "lead", &["dev"])
        } else {
            let root = ac_root.join("room-1-team");
            std::fs::create_dir_all(root.join("__agent_lead")).unwrap();
            std::fs::create_dir_all(root.join("__agent_dev")).unwrap();
            root
        };
        std::fs::write(wg_root.join("TASK.md"), DIRTY_TASK_BODY).unwrap();
        let snap = task_ops::read_snapshot(&wg_root).unwrap();
        let req_id = Uuid::new_v4().to_string();
        task_ops::append_status(&wg_root, &snap.revision, &req_id, "Active", "project/lead")
            .unwrap();
        let norm =
            |p: PathBuf| crate::path_utils::normalize_windows_verbatim_path(&p.to_string_lossy());
        let (coord_cwd, member_cwd) = (
            norm(wg_root.join("__agent_lead")),
            norm(wg_root.join("__agent_dev")),
        );
        let fqn = crate::config::teams::agent_fqn_from_path(&coord_cwd);
        let clocks_path = temp.path().join("clocks.json");
        let paths = if register_project {
            vec![project.to_string_lossy().into_owned()]
        } else {
            Vec::new()
        };
        let b = build_test_app_with_paths(cascade, backend, manage_clocks, paths);
        let (tx, rx) = std::sync::mpsc::channel();
        for name in [
            "coordinator_manual_close_changed",
            "coordinator_auto_close_changed",
            "workgroup_task_updated",
        ] {
            let tx = tx.clone();
            b.0.listen_any(name, move |ev| {
                let p: serde_json::Value = serde_json::from_str(ev.payload()).unwrap();
                let _ = tx.send((name.to_string(), p));
            });
        }
        Self {
            _temp: temp,
            wg_root,
            coord_cwd,
            member_cwd,
            fqn,
            clocks_path,
            b,
            events: rx,
        }
    }
    async fn spawn_at(&self, cwd: &str) -> Uuid {
        Uuid::parse_str(
            &create_scripted_session(&self.b.0, &self.b.1, &self.b.2, cwd)
                .await
                .id,
        )
        .unwrap()
    }
    async fn set_coord(&self, id: Uuid) {
        self.b.1.read().await.set_is_coordinator(id, true).await;
    }
    async fn spawn_coord(&self) -> Uuid {
        let id = self.spawn_at(&self.coord_cwd).await;
        let mgr = self.b.1.read().await;
        mgr.set_is_coordinator(id, true).await;
        mgr.mark_idle(id).await;
        id
    }
    async fn spawn_member(&self, working: bool) -> Uuid {
        let ac_root = self.wg_root.parent().unwrap();
        write_team_room_layout(ac_root, "team", "room-1-team", "lead", &["dev"]);
        let id =
            Uuid::parse_str(&spawn_codex(&self.b, &self.member_cwd, "m", true).await.id).unwrap();
        let mgr = self.b.1.read().await;
        if working {
            mgr.mark_busy(id).await;
        } else {
            mgr.mark_idle(id).await;
        }
        id
    }
    async fn has_session(&self, id: Uuid) -> bool {
        self.b.1.read().await.get_session(id).await.is_some()
    }
    fn task_bytes(&self) -> Vec<u8> {
        std::fs::read(self.wg_root.join("TASK.md")).unwrap()
    }
    fn task_title(&self) -> Option<String> {
        task_ops::read_snapshot(&self.wg_root).unwrap().task_title
    }
    fn disk_clocks(&self) -> CoordinatorClocks {
        load_from(&self.clocks_path)
    }
    fn assert_clocks_persisted(&self) {
        let saved = self.disk_clocks();
        assert!(saved.start_fresh_at(&self.fqn).is_some());
        assert!(saved.manually_closed_at(&self.fqn).is_some());
        assert!(saved.auto_closed_at(&self.fqn).is_none());
    }
    fn assert_clocks_rolled_back(&self) {
        let g = self.b.3.lock().unwrap();
        assert!(g.start_fresh_at(&self.fqn).is_none() && g.manually_closed_at(&self.fqn).is_none());
        drop(g);
        assert!(self.disk_clocks().start_fresh_at(&self.fqn).is_none());
    }
    fn drain_events(&self) -> Vec<(String, serde_json::Value)> {
        self.events.try_iter().collect()
    }
    async fn run_with_save<F>(
        &self,
        id: &str,
        confirmed: bool,
        save: F,
    ) -> Result<ResetCleanCloseOutcome, String>
    where
        F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    {
        execute_reset_clean_close_coordinator_with_save(
            self.b.0.handle().clone(),
            id.to_string(),
            confirmed,
            save,
        )
        .await
    }
    async fn run_default(
        &self,
        id: Uuid,
        confirmed: bool,
    ) -> Result<ResetCleanCloseOutcome, String> {
        let path = self.clocks_path.clone();
        self.run_with_save(&id.to_string(), confirmed, move |m| save_map_to(&path, m))
            .await
    }
    async fn run_counting(
        &self,
        id: &str,
        confirmed: bool,
    ) -> (Result<ResetCleanCloseOutcome, String>, usize) {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let path = self.clocks_path.clone();
        let res = self
            .run_with_save(id, confirmed, move |map| {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                save_map_to(&path, map)
            })
            .await;
        (res, calls.load(Ordering::SeqCst))
    }
    async fn run_at_with_save<F>(
        &self,
        replica_path: &str,
        confirmed: bool,
        save: F,
    ) -> Result<ResetCleanCloseOutcome, String>
    where
        F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    {
        execute_reset_clean_close_coordinator_at_with_save(
            self.b.0.handle().clone(),
            replica_path.to_string(),
            confirmed,
            save,
        )
        .await
    }
    async fn run_at_default(
        &self,
        replica_path: &str,
        confirmed: bool,
    ) -> Result<ResetCleanCloseOutcome, String> {
        let path = self.clocks_path.clone();
        self.run_at_with_save(replica_path, confirmed, move |m| save_map_to(&path, m))
            .await
    }
    async fn run_at_counting(
        &self,
        replica_path: &str,
        confirmed: bool,
    ) -> (Result<ResetCleanCloseOutcome, String>, usize) {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let path = self.clocks_path.clone();
        let res = self
            .run_at_with_save(replica_path, confirmed, move |map| {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                save_map_to(&path, map)
            })
            .await;
        (res, calls.load(Ordering::SeqCst))
    }
    async fn close(self) {
        close_test_coordinator(&self.b.0).await;
    }
}

fn rotated_memory_dirs(matrix: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(matrix.join("memory-archive")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with("memory_"))
        .collect();
    names.sort();
    names
}

fn assert_memory_pristine(matrix: &Path) {
    assert!(rotated_memory_dirs(matrix).is_empty());
    let content = std::fs::read_to_string(matrix.join("memory").join("MEMORY.md")).unwrap();
    assert_eq!(content, ROTATION_SENTINEL);
}

fn assert_memory_rotated_once(matrix: &Path) {
    let rotated = rotated_memory_dirs(matrix);
    assert_eq!(rotated.len(), 1, "expected 1 rotation, got {rotated:?}");
    let archived = matrix
        .join("memory-archive")
        .join(&rotated[0])
        .join("MEMORY.md");
    assert_eq!(
        std::fs::read_to_string(archived).unwrap(),
        ROTATION_SENTINEL
    );
    assert_eq!(std::fs::read_dir(matrix.join("memory")).unwrap().count(), 0);
}

fn seed_differential_arm(
    ac_root: &Path,
    team: &str,
    room: &str,
    agent: &str,
) -> (PathBuf, String, PathBuf) {
    let wg = write_team_room_layout(ac_root, team, room, agent, &[]);
    std::fs::write(wg.join("TASK.md"), DIRTY_TASK_BODY).unwrap();
    let matrix = ac_root.join(format!("_agent_{agent}"));
    std::fs::create_dir_all(matrix.join("memory")).unwrap();
    std::fs::write(matrix.join("memory").join("MEMORY.md"), ROTATION_SENTINEL).unwrap();
    let replica = wg.join(format!("__agent_{agent}"));
    let cwd = crate::path_utils::normalize_windows_verbatim_path(&replica.to_string_lossy());
    (wg, cwd, matrix)
}

async fn spawn_initial_coord(b: &AppBundle, cwd: &str) -> Uuid {
    let id = Uuid::parse_str(&create_scripted_session(&b.0, &b.1, &b.2, cwd).await.id).unwrap();
    b.1.read().await.set_is_coordinator(id, true).await;
    id
}

fn assert_reopen_polarity(reopened: &SessionInfo, cwd: &str, expect_resume: bool) {
    let args = reopened
        .effective_shell_args
        .as_deref()
        .unwrap_or(&reopened.shell_args);
    assert_eq!(
        args.iter().any(|a| a == "resume"),
        expect_resume,
        "{args:?}"
    );
    assert_eq!(reopened.start_fresh_on_restore, !expect_resume);
    assert!(Path::new(cwd).join("AGENTS.md").is_file());
}

// 1. Idle live coordinator happy path (cascade ON & OFF)
async fn run_idle_live_happy_path(cascade: bool) {
    let f = RoomFixture::ready(cascade);
    let (coord_id, member_id) = (f.spawn_coord().await, f.spawn_member(false).await);

    assert_eq!(
        f.run_default(coord_id, false).await.unwrap(),
        clean_outcome()
    );
    assert!(!f.has_session(coord_id).await && !f.has_session(member_id).await == cascade);
    assert!(!f.b.2.lock().unwrap().has_session(coord_id));
    assert_eq!(!f.b.2.lock().unwrap().has_session(member_id), cascade);
    f.assert_clocks_persisted();

    let events = f.drain_events();
    assert!(events
        .iter()
        .any(|(n, _)| n == "coordinator_manual_close_changed"));
    assert!(events
        .iter()
        .any(|(n, p)| n == "coordinator_auto_close_changed" && p["autoClosedAt"].is_null()));
    assert!(events
        .iter()
        .any(|(n, p)| n == "workgroup_task_updated" && p["taskTitle"] == "Clean"));

    let snap = task_ops::read_snapshot(&f.wg_root).unwrap();
    assert_eq!(
        (snap.task_title.as_deref(), snap.status),
        (Some("Clean"), None)
    );
    f.close().await;
}

#[tokio::test]
async fn idle_live_coordinator_happy_path_cascade_on_and_off() {
    run_idle_live_happy_path(true).await;
    run_idle_live_happy_path(false).await;
}

// 2. Exited coordinator happy path
#[tokio::test]
async fn exited_coordinator_happy_path_cleans_task_and_destroys_both() {
    let f = RoomFixture::ready(true);
    let (coord_id, member_id) = (f.spawn_coord().await, f.spawn_member(false).await);
    f.b.1.read().await.mark_exited(coord_id, 0).await;
    let _ = f.b.2.lock().unwrap().kill(coord_id);

    assert_eq!(
        f.run_default(coord_id, false).await.unwrap(),
        clean_outcome()
    );
    assert!(!f.has_session(coord_id).await && !f.has_session(member_id).await);
    f.assert_clocks_persisted();
    assert_eq!(f.task_title().as_deref(), Some("Clean"));
    f.close().await;
}

// 3. Matched two-arm differential reopen-fresh proof
#[tokio::test]
async fn matched_differential_reopen_fresh_vs_plain_close() {
    ensure_test_root_agent_dir();
    let temp = tempfile::tempdir().unwrap();
    let ac_root = temp.path().join("project").join(".ac");
    let (_, ctrl_cwd, ctrl_matrix) =
        seed_differential_arm(&ac_root, "control", "room-1-control", "lead-control");
    let (treat_room, treat_cwd, treat_matrix) =
        seed_differential_arm(&ac_root, "treatment", "room-2-treatment", "lead-treatment");
    let ctrl_fqn = crate::config::teams::agent_fqn_from_path(&ctrl_cwd);
    let treat_fqn = crate::config::teams::agent_fqn_from_path(&treat_cwd);
    let clocks_path = temp.path().join("diff-clocks.json");
    let b = build_test_app(true, Arc::new(ScriptedSpawnBackend::default()), true);

    let ctrl_id = spawn_initial_coord(&b, &ctrl_cwd).await;
    let treat_id = spawn_initial_coord(&b, &treat_cwd).await;
    let _guard_ctrl = CoordinatorForceGuard::new(&ctrl_cwd);
    let _guard_treat = CoordinatorForceGuard::new(&treat_cwd);

    // Control arm: plain close without start_fresh_at -> reopen resumes.
    destroy::execute_manual_coordinator_destroy(b.0.handle(), ctrl_id, Vec::new(), true)
        .await
        .expect("control destroy");
    assert_eq!(
        destroy::record_coordinator_manual_close_with_save(
            b.0.handle(),
            &ctrl_fqn,
            &ctrl_cwd,
            false,
            |map| save_map_to(&clocks_path, map),
        ),
        None
    );
    let ctrl_reopened = spawn_codex(&b, &ctrl_cwd, "reopen", false).await;
    assert_reopen_polarity(&ctrl_reopened, &ctrl_cwd, true);
    assert_memory_pristine(&ctrl_matrix);
    assert_memory_pristine(&treat_matrix);

    // Treatment arm: reset_clean_close_coordinator -> reopen starts fresh and rotates once.
    let treat_path = clocks_path.clone();
    let outcome = execute_reset_clean_close_coordinator_with_save(
        b.0.handle().clone(),
        treat_id.to_string(),
        false,
        move |map| save_map_to(&treat_path, map),
    )
    .await
    .expect("treatment reset-clean-close");
    assert_eq!(outcome, clean_outcome());
    assert!(b.3.lock().unwrap().start_fresh_at(&treat_fqn).is_some());
    assert_eq!(
        task_ops::read_snapshot(&treat_room)
            .unwrap()
            .task_title
            .as_deref(),
        Some("Clean")
    );

    let treat_reopened = spawn_codex(&b, &treat_cwd, "reopen", false).await;
    assert_reopen_polarity(&treat_reopened, &treat_cwd, false);
    assert_memory_rotated_once(&treat_matrix);
    assert_memory_pristine(&ctrl_matrix);
    close_test_coordinator(&b.0).await;
}

// 4. Already-clean task & already-set start_fresh_at / manually_closed_at idempotence
#[tokio::test]
async fn already_clean_task_and_existing_markers_are_idempotent_and_still_save() {
    let f = RoomFixture::ready(true);
    task_ops::perform(&f.wg_root, TaskOp::Clean).unwrap();
    let is_bak = |p: &Path| {
        p.file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|n| n.contains(".bak."))
    };
    for p in std::fs::read_dir(&f.wg_root)
        .unwrap()
        .map(|e| e.unwrap().path())
    {
        if is_bak(&p) {
            std::fs::remove_file(p).unwrap();
        }
    }
    let t0 = chrono::DateTime::from_timestamp(1_700_000_100, 0).unwrap();
    let t1 = chrono::DateTime::from_timestamp(1_700_000_200, 0).unwrap();
    {
        let mut g = f.b.3.lock().unwrap();
        assert!(g.mark_start_fresh(&f.fqn, t0) && g.mark_manually_closed(&f.fqn, t1));
    }

    let coord_id = f.spawn_coord().await;
    let (res, save_calls) = f.run_counting(&coord_id.to_string(), false).await;
    assert_eq!(res.expect("idempotent ok"), clean_outcome());
    assert_eq!(save_calls, 2);
    let saved = f.disk_clocks();
    assert_eq!(saved.start_fresh_at(&f.fqn), Some(t0));
    assert_eq!(saved.manually_closed_at(&f.fqn), Some(t1));
    assert!(!std::fs::read_dir(&f.wg_root)
        .unwrap()
        .any(|e| is_bak(&e.unwrap().path())));
    f.close().await;
}

// 5. Busy-member confirmation gate (cascade = true, confirmed = false)
#[tokio::test]
async fn busy_member_confirmation_gate_makes_zero_mutations() {
    let f = RoomFixture::ready(true);
    let (coord_id, member_id) = (f.spawn_coord().await, f.spawn_member(true).await);
    let task_before = f.task_bytes();

    let (res, save_calls) = f.run_counting(&coord_id.to_string(), false).await;
    assert_eq!(
        res.expect("busy gate returns Ok(closed: false)"),
        ResetCleanCloseOutcome {
            closed: false,
            working_count: 1,
            task_cleaned: false,
            task_error: None,
            clocks_warning: None,
        }
    );
    assert_eq!(save_calls, 0);
    assert!(f.b.3.lock().unwrap().snapshot().is_empty());
    assert_eq!(f.task_bytes(), task_before);
    assert!(f.has_session(coord_id).await && f.has_session(member_id).await);
    assert!(f.drain_events().is_empty());
    f.close().await;
}

// 6. Confirmed busy close (cascade = true, confirmed = true)
#[tokio::test]
async fn confirmed_busy_close_destroys_team_cleans_task_and_persists_clocks() {
    let f = RoomFixture::ready(true);
    let (coord_id, member_id) = (f.spawn_coord().await, f.spawn_member(true).await);

    assert_eq!(
        f.run_default(coord_id, true).await.unwrap(),
        clean_outcome()
    );
    assert!(!f.has_session(coord_id).await && !f.has_session(member_id).await);
    f.assert_clocks_persisted();
    assert_eq!(f.task_title().as_deref(), Some("Clean"));
    f.close().await;
}

// 7a. In-process refusal guards (zero mutations)
#[tokio::test]
async fn refusal_guards_make_zero_mutations() {
    let f = RoomFixture::ready(true);
    let member_id = f.spawn_member(false).await;
    let root_flag_id = f.spawn_coord().await;
    f.b.1
        .read()
        .await
        .set_is_root_agent(root_flag_id, true)
        .await;

    let root_dir = crate::config::root_agent::root_agent_dir().unwrap();
    let root_path_id = f.spawn_at(&root_dir).await;
    f.set_coord(root_path_id).await;

    let plain_dir = f._temp.path().join("not-a-room");
    std::fs::create_dir_all(&plain_dir).unwrap();
    let non_wg_id = f.spawn_at(&plain_dir.to_string_lossy()).await;
    f.set_coord(non_wg_id).await;

    let task_before = f.task_bytes();
    for (id, expected) in [
        ("not-a-uuid".to_string(), "invalid"),
        (Uuid::new_v4().to_string(), "session not found"),
        (member_id.to_string(), "orchestrator session"),
        (root_flag_id.to_string(), "root agent"),
        (root_path_id.to_string(), "root agent"),
        (non_wg_id.to_string(), "room directory"),
    ] {
        let (res, calls) = f.run_counting(&id, true).await;
        let err = res.expect_err("guard must reject");
        assert!(err.to_lowercase().contains(expected), "got '{err}'");
        assert_eq!(calls, 0);
    }
    assert_eq!(f.task_bytes(), task_before);
    assert!(f.b.3.lock().unwrap().snapshot().is_empty());
    f.close().await;

    let no_clocks = RoomFixture::new(true, Arc::new(ScriptedSpawnBackend::default()), false);
    let coord_id = no_clocks.spawn_coord().await;
    let before = no_clocks.task_bytes();
    let err = no_clocks
        .run_default(coord_id, true)
        .await
        .expect_err("fails closed");
    assert!(err.contains("Coordinator clocks state is unavailable"));
    assert!(no_clocks.has_session(coord_id).await && no_clocks.task_bytes() == before);
    no_clocks.close().await;
}

// 7b. Subprocess-isolated root_agent_path_requires_protection (absent root & missing cwd)
#[tokio::test]
async fn refusal_guard_root_protection_subprocess_isolated() {
    const PATH: &str = concat!(
        module_path!(),
        "::refusal_guard_root_protection_subprocess_isolated"
    );
    let Some(scenario) = case_child(PATH, &["missing-root", "missing-cwd"]) else {
        for scenario in ["missing-root", "missing-cwd"] {
            run_case(PATH, scenario, Vec::new(), |_| {});
        }
        return;
    };
    let configured = std::env::var("AGENTSCOMMANDER_TEST_CONFIG_DIR").unwrap();
    assert_eq!(crate::config::config_dir().unwrap(), Path::new(&configured));
    let root = Path::new(&configured).join(crate::config::ROOT_AGENT_DIR_NAME);
    if scenario == "missing-cwd" {
        std::fs::create_dir(&root).unwrap();
    } else {
        assert!(!root.exists());
    }
    let f = RoomFixture::new(true, Arc::new(ScriptedSpawnBackend::default()), true);
    let coord_id = f.spawn_coord().await;
    if scenario == "missing-cwd" {
        vanish_dir(&f.coord_cwd);
    } else {
        assert!(!root.exists());
    }
    let task_before = f.task_bytes();
    let (res, save_calls) = f.run_counting(&coord_id.to_string(), true).await;
    let err = res.expect_err("protection guard must fail closed");
    assert!(err.contains("Root Agent protection"), "{err}");
    assert_eq!(save_calls, 0);
    assert!(f.has_session(coord_id).await && f.task_bytes() == task_before);
    assert!(f.b.3.lock().unwrap().snapshot().is_empty());
    if scenario == "missing-root" {
        assert!(!root.exists());
    }
    f.close().await;
    if scenario == "missing-root" {
        assert!(!root.exists());
    }
    case_done(PATH, scenario);
}

// 8a. Pre-destroy save_clocks error rolls back only own transition
#[tokio::test]
async fn pre_destroy_save_clocks_error_rolls_back_only_new_stamp() {
    let ts = chrono::DateTime::from_timestamp(1_700_000_500, 0).unwrap();
    for preexisting in [None, Some(ts)] {
        let f = RoomFixture::ready(true);
        if let Some(t) = preexisting {
            assert!(f.b.3.lock().unwrap().mark_start_fresh(&f.fqn, t));
        }
        let (coord_id, task_before) = (f.spawn_coord().await, f.task_bytes());
        let err = f
            .run_with_save(&coord_id.to_string(), false, |_| {
                Err("pre-destroy disk full".into())
            })
            .await
            .expect_err("pre-destroy save failure aborts");
        assert!(err.contains("pre-destroy disk full"), "{err}");
        assert_eq!(f.b.3.lock().unwrap().start_fresh_at(&f.fqn), preexisting);
        assert!(f.has_session(coord_id).await && f.task_bytes() == task_before);
        f.close().await;
    }
}

// 8b. Destroy failure AND retained-not-destroyed roll back newly set start_fresh_at
#[tokio::test]
async fn destroy_failure_and_retained_session_roll_back_start_fresh() {
    ensure_test_root_agent_dir();
    let f = RoomFixture::new(true, Arc::new(FailingKillBackend::default()), true);
    let (coord_id, task_before) = (f.spawn_coord().await, f.task_bytes());
    let err = f
        .run_default(coord_id, false)
        .await
        .expect_err("kill fails");
    assert!(err.contains("synthetic kill failure"), "{err}");
    f.assert_clocks_rolled_back();
    assert!(f.has_session(coord_id).await && f.task_bytes() == task_before);
    f.close().await;

    // Coordinator cwd vanishes between Step 1 and Step 3 -> retained_exited_ids.
    let f = RoomFixture::ready(true);
    let (coord_id, task_before) = (f.spawn_coord().await, f.task_bytes());
    let (path, vanished_cwd, mut save_count) = (f.clocks_path.clone(), f.coord_cwd.clone(), 0usize);
    let err = f
        .run_with_save(&coord_id.to_string(), false, move |map| {
            save_count += 1;
            if save_count == 1 {
                vanish_dir(&vanished_cwd);
            }
            save_map_to(&path, map)
        })
        .await
        .expect_err("retained coordinator fails closed");
    assert!(err.contains("retained instead of destroyed"), "{err}");
    f.assert_clocks_rolled_back();
    assert!(f.has_session(coord_id).await && f.task_bytes() == task_before);
    assert!(f.drain_events().is_empty());
    f.close().await;
}

// 8c. Post-destroy save_clocks failure returns clocks_warning and still cleans task
#[tokio::test]
async fn post_destroy_save_clocks_failure_warns_and_still_cleans_task() {
    let f = RoomFixture::ready(true);
    let coord_id = f.spawn_coord().await;
    let (path, mut call) = (f.clocks_path.clone(), 0usize);
    let outcome = f
        .run_with_save(&coord_id.to_string(), false, move |map| {
            call += 1;
            if call == 1 {
                save_map_to(&path, map)
            } else {
                Err("post-destroy io error".into())
            }
        })
        .await
        .expect("post-destroy clock save failure returns partial Ok");
    assert!(outcome.closed && outcome.task_cleaned && outcome.working_count == 0);
    assert!(outcome.task_error.is_none());
    assert!(outcome
        .clocks_warning
        .as_deref()
        .is_some_and(|w| w.contains("post-destroy io error")));
    assert!(!f.has_session(coord_id).await && f.task_title().as_deref() == Some("Clean"));
    f.close().await;
}

// 8d. Post-destroy task_ops::perform failure (corrupt TASK-clean.pending.json)
#[tokio::test]
async fn post_destroy_task_clean_failure_returns_partial_outcome() {
    let f = RoomFixture::ready(true);
    let coord_id = f.spawn_coord().await;
    std::fs::write(f.wg_root.join("TASK-clean.pending.json"), "{corrupt").unwrap();
    let outcome = f.run_default(coord_id, false).await.expect("partial Ok");
    assert!(outcome.closed && !outcome.task_cleaned && outcome.working_count == 0);
    assert!(outcome.task_error.is_some() && outcome.clocks_warning.is_none());
    assert!(!f.has_session(coord_id).await);
    f.assert_clocks_persisted();
    f.close().await;
}

// 8e. Post-destroy publish_committed_task failure (authentic MutationCommitted)
#[tokio::test]
async fn post_destroy_publish_committed_task_failure_keeps_task_cleaned_true() {
    let f = RoomFixture::ready(true);
    let (coord_id, path) = (f.spawn_coord().await, f.clocks_path.clone());
    let outcome = execute_reset_clean_close_coordinator_with_hooks(
        f.b.0.handle().clone(),
        coord_id.to_string(),
        false,
        move |map| save_map_to(&path, map),
        |wg_root| std::fs::write(wg_root.join("TASK-status.jsonl"), "not-valid-json\n").unwrap(),
    )
    .await
    .expect("post-commit publish failure returns partial Ok");
    assert!(outcome.closed && outcome.task_cleaned && outcome.working_count == 0);
    assert!(outcome
        .task_error
        .as_deref()
        .is_some_and(|m| m.contains("already committed")));
    assert!(outcome.clocks_warning.is_none());
    f.close().await;
}

// 9. Dispatch & lib.rs wiring guard
#[test]
fn dispatch_routes_reset_clean_close_and_forwards_other_commands() {
    for (cmd, payload) in [
        (
            "reset_clean_close_coordinator",
            serde_json::json!({ "id": "not-a-uuid", "confirmed": false }),
        ),
        (
            "reset_clean_close_coordinator_at",
            serde_json::json!({ "replicaPath": "", "confirmed": false }),
        ),
    ] {
        let (response, calls) = crate::test_support::invoke_counting_fallback(
            tauri::test::mock_builder(),
            |invoke, fallback| dispatch(invoke, &fallback),
            cmd,
            payload,
        );
        assert!(calls == 0 && response.is_err(), "{cmd} should route");
    }

    for result in [false, true] {
        for cmd in [
            "list_sessions",
            "close_coordinator",
            "reset_clean_close_coordinators",
            "reset_clean_close_coordinator_ats",
        ] {
            let calls = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&calls);
            let fb = move |inv: tauri::ipc::Invoke<tauri::test::MockRuntime>| {
                counted.fetch_add(1, Ordering::SeqCst);
                if result {
                    inv.resolver.resolve("fallback");
                }
                result
            };
            let res = crate::test_support::mock_ipc_response(
                tauri::test::mock_builder().invoke_handler(move |i| dispatch(i, &fb)),
                cmd,
                serde_json::json!({}),
            );
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert_eq!(
                res.ok()
                    .and_then(|v| v.deserialize::<String>().ok())
                    .as_deref(),
                result.then_some("fallback")
            );
        }
    }
}

#[test]
fn lib_routes_reset_clean_close_between_web_remote_and_history() {
    let lib = include_str!("../../../lib.rs");
    let start = lib.find("fn observe_invokes").expect("observer");
    let obs = &lib[start..start + lib[start..].find("\n    }\n").expect("end")];
    let pos = |needle| obs.find(needle).expect(needle);
    assert!(
        pos("commands::config::dispatch_web_remote(")
            < pos("commands::session::dispatch_reset_clean_close(")
    );
    assert!(
        pos("commands::session::dispatch_reset_clean_close(")
            < pos("commands::context_history::dispatch(invoke, &generated)")
    );
    assert_eq!(
        lib.matches("commands::session::dispatch_reset_clean_close(")
            .count(),
        1
    );
    let handler = &lib[lib.find("fn invoke_handler(").expect("handler")..];
    let handler_body = &handler[..handler.find("\n}\n").expect("end")];
    assert!(!handler_body.contains("reset_clean_close_coordinator"));
    assert!(!handler_body.contains("reset_clean_close_coordinator_at"));
}

mod inactive;
