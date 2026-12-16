use super::*;
use crate::commands::web::board_questions;
use crate::config::settings::AppSettings;
use crate::pty::git_watcher::GitWatcher;
use crate::pty::idle_detector::IdleDetector;
use crate::web::broadcast::{WsBroadcaster, WsOutMsg};
use serde_json::{json, Value};

fn archive_test_session(
    name: &str,
    working_directory: &str,
    status: SessionStatus,
    is_root_agent: bool,
) -> SessionInfo {
    SessionInfo {
        id: Uuid::new_v4().to_string(),
        name: name.to_string(),
        shell: "shell".to_string(),
        shell_args: Vec::new(),
        backend_kind: crate::pty::backend::SessionBackendKind::LocalProcess,
        effective_shell_args: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        working_directory: working_directory.to_string(),
        status,
        waiting_for_input: false,
        communication: None,
        pending_review: false,
        last_prompt: None,
        agent_id: None,
        agent_label: None,
        git_repos: Vec::new(),
        workgroup_task: None,
        is_coordinator: false,
        is_root_agent,
        token: "token".to_string(),
        agent_kind: None,
        requested_profile: None,
        effective_profile: None,
        profile_fallback_chain: Vec::new(),
        profile_fallback_applied: false,
        match_tier: None,
        original_profile_letter: None,
        effective_codex_home: None,
        profile_content_hash: None,
        trusted_configured_spawn: false,
        profile_outdated: false,
        telegram_bot_id: None,
        was_detached: false,
        detached_geometry: None,
        start_fresh_on_restore: false,
        context_percent: None,
    }
}

fn archive_scope() -> (tempfile::TempDir, String, String, String) {
    let temp = tempfile::tempdir().expect("tempdir");
    let project = temp.path().join("project");
    let agent = project.join(".ac").join("wg-1").join("__agent_dev");
    let other = temp
        .path()
        .join("other")
        .join(".ac")
        .join("wg-1")
        .join("__agent_other");
    std::fs::create_dir_all(&agent).expect("agent");
    std::fs::create_dir_all(&other).expect("other");
    (
        temp,
        project.to_string_lossy().to_string(),
        agent.to_string_lossy().to_string(),
        other.to_string_lossy().to_string(),
    )
}

type ArchiveCommandApp = (
    tauri::App,
    SettingsState,
    tokio::sync::mpsc::Receiver<WsOutMsg>,
    Arc<tokio::sync::RwLock<SessionManager>>,
    Arc<Mutex<PtyManager>>,
);

fn archive_command_app(settings: AppSettings) -> ArchiveCommandApp {
    let settings_state: SettingsState = crate::config::settings::new_settings_state(settings);
    let broadcaster = WsBroadcaster::new();
    let receiver = broadcaster.subscribe();
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let app = crate::test_support::test_builder()
        .manage(settings_state.clone())
        .manage(broadcaster.clone())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build archive command test app");
    let app_handle = app.handle().clone();
    let idle_detector = IdleDetector::new(|_| {}, |_| {});
    let git_watcher = GitWatcher::new(Arc::clone(&session_mgr), app_handle);
    let pty_mgr = Arc::new(Mutex::new(PtyManager::new(
        Arc::new(Mutex::new(HashMap::new())),
        idle_detector,
        git_watcher,
        Some(broadcaster),
        None,
    )));
    (app, settings_state, receiver, session_mgr, pty_mgr)
}

#[derive(Default)]
struct FlippingLiveBackend {
    calls: std::sync::atomic::AtomicUsize,
}

impl crate::pty::backend::PtyBackend for FlippingLiveBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        _spec: crate::pty::backend::BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), crate::errors::AppError>> {
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _authority: &crate::pty::manager::BackendWriteAuthority,
        _id: Uuid,
        _data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn kill(&self, _id: Uuid) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn has_session(&self, _id: Uuid) -> bool {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _id: Uuid) -> Option<(u16, u16)> {
        None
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

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

fn recv_ws_event(rx: &mut tokio::sync::mpsc::Receiver<WsOutMsg>) -> Value {
    match rx.try_recv().expect("broadcast event") {
        WsOutMsg::Text(text) => serde_json::from_str::<Value>(&text).expect("parse event"),
        other @ WsOutMsg::Binary(_) => panic!("expected text event, got {other:?}"),
    }
}

/// The display-canonical form of an existing directory - exactly what
/// the six-field decoder selects for a valid project. Storing this (instead
/// of the raw temp path) keeps the runtime-path assertions platform-robust:
/// on Windows it equals the raw path, on Linux/CI it is the symlink-resolved
/// canonical path the decoder actually publishes.
fn canonical_display(dir: &Path) -> String {
    crate::config::projects::display_canonical(
        &std::fs::canonicalize(dir).unwrap().to_string_lossy(),
    )
}

/// The Windows 8.3 short-name form of an existing path, or the path itself
/// when the volume has 8.3 generation disabled.
#[cfg(windows)]
fn short_path(p: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is a live NUL-terminated UTF-16 path; GetShortPathNameW permits
    // a null output buffer with size zero to query the required length.
    let len = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if len == 0 {
        return p.to_path_buf();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `wide` remains live and NUL-terminated; `buf` has the queried `len` u16
    // elements, and GetShortPathNameW receives that exact writable capacity.
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), len) };
    if written == 0 {
        return p.to_path_buf();
    }
    buf.truncate(written as usize);
    PathBuf::from(std::ffi::OsString::from_wide(&buf))
}

/// Restores the process CWD on Drop. Tests that change it run in their own
/// child process (`crate::test_support::run_case`).
struct CwdGuard(PathBuf);
impl Drop for CwdGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

fn archive_snapshot(
    sessions: Vec<(SessionInfo, bool)>,
    pending: Vec<PendingSpawn>,
) -> ArchiveSnapshot {
    ArchiveSnapshot { sessions, pending }
}

// Instructions-filename rows shared by discovery and gitignore_layout.
fn floor_names() -> Vec<String> {
    vec!["CLAUDE.md".into(), "AGENTS.md".into()]
}

// Discovery sends the Unleash flag as camelCase `unleashed`.
#[test]
fn p04_replica_wire_has_unleashed_field() {
    let replica = AcAgentReplica {
        name: "dev".into(),
        path: "C:/p/.ac/room-1-t/__agent_dev".into(),
        identity_path: None,
        origin_project: None,
        preferred_agent_id: None,
        current_coding_agent_id: None,
        current_profile: None,
        repo_paths: Vec::new(),
        repo_branch: None,
        is_coordinator: false,
        last_user_message_at: None,
        auto_closed_at: None,
        manually_closed_at: None,
        saved_pair: None,
        selection_state: None,
        selection_error: None,
        unleashed: true,
    };
    let value = serde_json::to_value(&replica).expect("serialize replica");
    assert_eq!(value["unleashed"], true);
}

mod archive;
mod discovery;
mod discovery_payload;
mod gitignore_layout;
mod gitignore_rules;
mod project;
mod snapshot_null;
mod snapshot_refresh;

use crate::config::project_settings::{load_project_color, PROJECT_SETTINGS_FILE};
use crate::question_board::{store::QuestionStore, NewQuestion, Owner};

fn board_fixture() -> (tempfile::TempDir, QuestionStore, String) {
    let tmp = tempfile::tempdir().unwrap();
    let store = QuestionStore::open(tmp.path().join("board.db")).unwrap();
    let project = tmp.path().join("project");
    std::fs::create_dir_all(project.join(".ac/room-1")).unwrap();
    let path = project.to_str().unwrap().to_owned();
    let owner = Owner {
        fqn: "p:room-1/a".into(),
        root: format!("{path}/.ac/room-1/__agent_a"),
    };
    let question = NewQuestion {
        question: "Choose?".into(),
        level1: "First".into(),
        level2: "Second".into(),
        options: vec!["yes".into(), "no".into(), "other".into()],
        multiple: false,
        blocking: false,
    };
    store.post(&owner, &question, chrono::Utc::now()).unwrap();
    (tmp, store, path)
}

fn board_list(store: &QuestionStore, active: Vec<String>, archived: Vec<String>) -> Value {
    let rows = board_questions(
        store.list_with_roots().unwrap(),
        active,
        archived,
        |path| load_project_color(path).ok().flatten(),
        read_board_task,
    );
    serde_json::to_value(&rows[0]).unwrap()
}

#[test]
fn board_history_follows_current_registration_and_never_migrates() {
    use std::fs;
    let (_tmp, store, path) = board_fixture();
    let ac = Path::new(&path).join(".ac");
    let task = ac.join("room-1/TASK.md");
    let legacy = ac.join("project-settings.json");
    let current = ac.join(PROJECT_SETTINGS_FILE);
    fs::write(&legacy, r#"{"projectColor":"blue"}"#).unwrap();
    fs::write(ac.join(".gitignore"), "keep").unwrap();
    fs::write(ac.join("journal"), "old").unwrap();
    let inventory = || {
        fs::read_dir(&ac)
            .unwrap()
            .map(|entry| {
                let file = entry.unwrap().path();
                let bytes = fs::read(&file).ok();
                (file, bytes)
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = inventory();
    let missing = board_list(&store, vec![], vec![path.clone()]);
    assert_eq!(before, inventory());
    assert!(missing.get("taskTitle").is_none() && missing.get("projectColor").is_none());
    for (archived, title, color) in [
        (false, "First", "rose"),
        (true, "Archived", "blue"),
        (false, "Restored", "green"),
    ] {
        fs::write(&task, format!("---\ntitle: '{title}'\n---\n")).unwrap();
        fs::write(&current, json!({"projectColor":color}).to_string()).unwrap();
        let before = inventory();
        let paths = vec![path.clone()];
        let row = if archived {
            board_list(&store, vec![], paths)
        } else {
            board_list(&store, paths, vec![])
        };
        assert_eq!(before, inventory());
        assert_eq!(row["taskTitle"], title);
        assert_eq!(row["projectColor"], color);
        for key in ["roomKey", "projectKey"] {
            assert_eq!(row[key].as_str().unwrap().len(), 32);
            assert_eq!(row[key], missing[key]);
        }
        assert!(!row.to_string().contains("__agent_"));
        assert!(row.get("ownerRoot").is_none());
    }
    let removed = board_list(&store, vec![], vec![]);
    assert_eq!(removed, missing);
    fs::remove_dir_all(ac).unwrap();
    assert_eq!(board_list(&store, vec![path], vec![]), missing);
}

#[test]
fn board_title_matches_snapshot_with_bounded_utf8() {
    use std::fs;
    let (_tmp, store, path) = board_fixture();
    let room = Path::new(&path).join(".ac/room-1");
    let task = room.join("TASK.md");
    let list = || board_list(&store, vec![path.clone()], vec![]);
    for (title, size) in [
        ("USER: O''Brien", 65561),
        ("USER: A --- B", 262143),
        ("Title", 262144),
    ] {
        let mut text = format!("---\ntitle: '{title}'\n---\n").into_bytes();
        text.resize(size, b'a');
        fs::write(&task, text).unwrap();
        let expected = crate::cli::task_ops::read_snapshot(&room).unwrap();
        assert_eq!(list()["taskTitle"], expected.task_title.unwrap());
    }
    let mut excess = b"---\ntitle: 'Excess'\n---\n".to_vec();
    excess.resize(262145, b'x');
    for bytes in [
        vec![0xff],
        vec![],
        b"---\ntitle: '   '\n---\n".to_vec(),
        excess,
    ] {
        fs::write(&task, bytes).unwrap();
        assert!(list().get("taskTitle").is_none());
    }
    fs::remove_file(&task).unwrap();
    fs::create_dir(task).unwrap();
    assert!(list().get("taskTitle").is_none());
}

#[test]
fn board_paths_reject_invalid_owners_and_cache_failed_reads() {
    use std::cell::Cell;
    let (_tmp, store, path) = board_fixture();
    let row = store.list_with_roots().unwrap().remove(0).0;
    let mut origin = row.clone();
    origin.room = None;
    let mut legacy = row.clone();
    legacy.room = Some("wg-old".into());
    std::fs::create_dir(Path::new(&path).join(".ac/wg-old")).unwrap();
    let colors = Cell::new(0);
    let reads = Cell::new(0);
    let rows = board_questions(
        vec![
            (origin, format!("{path}/.ac/_agent_a")),
            (legacy, format!("{path}/.ac/wg-old/__agent_a")),
            (row.clone(), format!("{path}/.ac/room-1/__agent_a")),
            (row.clone(), format!("{path}/.ac/room-1/__agent_b")),
            (
                row.clone(),
                format!("{path}/../project/.ac/room-1/__agent_a"),
            ),
            (row.clone(), format!("{path}/other/room-1/__agent_a")),
            (row.clone(), format!("{path}/.ac/room-2/__agent_a")),
            (row.clone(), "relative/.ac/room-1/__agent_a".into()),
            (row, format!("{path}/nested/.ac/room-1/__agent_a")),
        ],
        vec![path.clone()],
        vec![path],
        |_| {
            colors.set(colors.get() + 1);
            None
        },
        |_| {
            reads.set(reads.get() + 1);
            None
        },
    );
    assert_eq!((colors.get(), reads.get()), (1, 2));
    assert!(rows[0].room_key.is_none());
    assert_eq!(rows[0].project_key, rows[1].project_key);
    assert_ne!(rows[1].room_key, rows[2].room_key);
    assert_eq!(rows[2].room_key, rows[3].room_key);
    for q in &rows[4..8] {
        assert!(q.room_key.is_none() && q.project_key.is_none());
    }
    assert_ne!(rows[8].project_key, rows[0].project_key);
}

#[test]
fn board_refuses_links_before_open_and_rechecks_handle() {
    use crate::filesystem::tasks::{board_text, BoardFileType};
    use std::cell::Cell;
    let (_tmp, store, path) = board_fixture();
    let kind = |symlink, reparse| BoardFileType {
        regular: true,
        symlink,
        reparse,
    };
    for (link, reparse, handle) in [
        (true, false, false),
        (false, true, false),
        (false, true, true),
    ] {
        let opens = Cell::new(0);
        let rows = board_questions(
            store.list_with_roots().unwrap(),
            vec![path.clone()],
            vec![],
            |_| None,
            |_| {
                board_text(kind(link, reparse && !handle), || {
                    opens.set(opens.get() + 1);
                    Some((&b"---\ntitle: forbidden\n---\n"[..], kind(false, handle)))
                })
            },
        );
        assert_eq!(opens.get(), usize::from(handle));
        assert!(serde_json::to_value(rows).unwrap()[0]
            .get("taskTitle")
            .is_none());
    }
}
