use super::*;
use crate::test_support::CASE_FIXTURE;

fn ready_registered(cascade: bool) -> RoomFixture {
    ensure_test_root_agent_dir();
    RoomFixture::with_registered_project(cascade, Arc::new(ScriptedSpawnBackend::default()), true)
}

fn assert_no_close_marker_events(events: &[(String, serde_json::Value)]) {
    assert!(
        !events
            .iter()
            .any(|(name, _)| name == "coordinator_manual_close_changed"),
        "unexpected manual-close event: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|(name, _)| name == "coordinator_auto_close_changed"),
        "unexpected auto-close event: {events:?}"
    );
}

fn assert_task_clean_and_event(f: &RoomFixture, events: &[(String, serde_json::Value)]) {
    let snap = task_ops::read_snapshot(&f.wg_root).unwrap();
    assert_eq!(
        (snap.task_title.as_deref(), snap.status),
        (Some("Clean"), None)
    );
    assert!(events
        .iter()
        .any(|(n, p)| n == "workgroup_task_updated" && p["taskTitle"] == "Clean"));
}

fn is_bak_file(p: &Path) -> bool {
    p.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|n| n.contains(".bak."))
}

// 1. Cold room, no live sessions (never closed / auto-closed / manually-closed)
async fn run_cold_room_marker_preservation(
    pre_auto: Option<chrono::DateTime<chrono::Utc>>,
    pre_manual: Option<chrono::DateTime<chrono::Utc>>,
) {
    let f = ready_registered(true);
    {
        let mut g = f.b.3.lock().unwrap();
        if let Some(ts) = pre_auto {
            assert!(g.mark_auto_closed(&f.fqn, ts));
        }
        if let Some(ts) = pre_manual {
            assert!(g.mark_manually_closed(&f.fqn, ts));
        }
    }

    assert_eq!(
        f.run_at_default(&f.coord_cwd, false).await.unwrap(),
        clean_outcome()
    );
    let saved = f.disk_clocks();
    assert!(saved.start_fresh_at(&f.fqn).is_some());
    assert_eq!(saved.auto_closed_at(&f.fqn), pre_auto);
    assert_eq!(saved.manually_closed_at(&f.fqn), pre_manual);

    let events = f.drain_events();
    assert_no_close_marker_events(&events);
    assert_task_clean_and_event(&f, &events);
    f.close().await;
}

#[tokio::test]
async fn cold_room_no_live_sessions_preserves_close_markers_and_cleans_task() {
    let t_auto = chrono::DateTime::from_timestamp(1_700_001_000, 0).unwrap();
    let t_manual = chrono::DateTime::from_timestamp(1_700_002_000, 0).unwrap();
    run_cold_room_marker_preservation(None, None).await;
    run_cold_room_marker_preservation(Some(t_auto), None).await;
    run_cold_room_marker_preservation(None, Some(t_manual)).await;
}

// 2. Already-clean task & existing start_fresh_at idempotence
#[tokio::test]
async fn cold_room_already_clean_and_existing_start_fresh_is_idempotent() {
    let f = ready_registered(true);
    task_ops::perform(&f.wg_root, TaskOp::Clean).unwrap();
    for entry in std::fs::read_dir(&f.wg_root).unwrap() {
        let path = entry.unwrap().path();
        if is_bak_file(&path) {
            std::fs::remove_file(path).unwrap();
        }
    }
    let t0 = chrono::DateTime::from_timestamp(1_700_000_100, 0).unwrap();
    let t_auto = chrono::DateTime::from_timestamp(1_700_000_200, 0).unwrap();
    {
        let mut g = f.b.3.lock().unwrap();
        assert!(g.mark_start_fresh(&f.fqn, t0) && g.mark_auto_closed(&f.fqn, t_auto));
    }

    let (res, save_calls) = f.run_at_counting(&f.coord_cwd, false).await;
    assert_eq!(res.expect("idempotent ok"), clean_outcome());
    assert_eq!(save_calls, 1);
    let saved = f.disk_clocks();
    assert_eq!(saved.start_fresh_at(&f.fqn), Some(t0));
    assert_eq!(saved.auto_closed_at(&f.fqn), Some(t_auto));
    assert!(!std::fs::read_dir(&f.wg_root)
        .unwrap()
        .any(|e| is_bak_file(&e.unwrap().path())));
    f.close().await;
}

// 3. Cold room with idle live member (cascade ON & OFF)
async fn run_cold_room_idle_member(cascade: bool) {
    let f = ready_registered(cascade);
    let member_id = f.spawn_member(false).await;

    assert_eq!(
        f.run_at_default(&f.coord_cwd, false).await.unwrap(),
        clean_outcome()
    );
    assert_eq!(!f.has_session(member_id).await, cascade);
    assert_eq!(!f.b.2.lock().unwrap().has_session(member_id), cascade);
    let saved = f.disk_clocks();
    assert!(saved.start_fresh_at(&f.fqn).is_some());
    assert!(saved.manually_closed_at(&f.fqn).is_none());

    let events = f.drain_events();
    assert_no_close_marker_events(&events);
    assert_task_clean_and_event(&f, &events);
    f.close().await;
}

#[tokio::test]
async fn cold_room_with_idle_live_member_respects_cascade_setting() {
    run_cold_room_idle_member(true).await;
    run_cold_room_idle_member(false).await;
}

// 4. Cold room with busy live member (confirmed: false vs confirmed: true)
#[tokio::test]
async fn cold_room_with_busy_live_member_gates_then_closes_when_confirmed() {
    let f = ready_registered(true);
    let member_id = f.spawn_member(true).await;
    let task_before = f.task_bytes();

    let (res, save_calls) = f.run_at_counting(&f.coord_cwd, false).await;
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
    assert!(f.has_session(member_id).await);
    assert!(f.drain_events().is_empty());

    assert_eq!(
        f.run_at_default(&f.coord_cwd, true).await.unwrap(),
        clean_outcome()
    );
    assert!(!f.has_session(member_id).await);
    assert!(f.disk_clocks().start_fresh_at(&f.fqn).is_some());
    assert_eq!(f.task_title().as_deref(), Some("Clean"));
    f.close().await;
}

// 5. Matched two-arm differential reopen-fresh proof (cold auto-closed room)
#[tokio::test]
async fn cold_auto_closed_differential_reopen_fresh_vs_plain_auto_close() {
    ensure_test_root_agent_dir();
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let ac_root = project.join(".ac");
    let (_, ctrl_cwd, ctrl_matrix) =
        seed_differential_arm(&ac_root, "control", "room-1-control", "lead-control");
    let (treat_room, treat_cwd, treat_matrix) =
        seed_differential_arm(&ac_root, "treatment", "room-2-treatment", "lead-treatment");
    let ctrl_fqn = crate::config::teams::agent_fqn_from_path(&ctrl_cwd);
    let treat_fqn = crate::config::teams::agent_fqn_from_path(&treat_cwd);
    let clocks_path = temp.path().join("diff-clocks.json");
    let b = build_test_app_with_paths(
        true,
        Arc::new(ScriptedSpawnBackend::default()),
        true,
        vec![project.to_string_lossy().into_owned()],
    );
    let t_auto = chrono::DateTime::from_timestamp(1_700_003_000, 0).unwrap();
    {
        let mut g = b.3.lock().unwrap();
        assert!(g.mark_auto_closed(&ctrl_fqn, t_auto));
        assert!(g.mark_auto_closed(&treat_fqn, t_auto));
    }
    let _guard_ctrl = CoordinatorForceGuard::new(&ctrl_cwd);
    let _guard_treat = CoordinatorForceGuard::new(&treat_cwd);

    // Control arm: plain auto-closed room without start_fresh_at -> reopen resumes.
    let ctrl_reopened = spawn_codex(&b, &ctrl_cwd, "reopen", false).await;
    assert_reopen_polarity(&ctrl_reopened, &ctrl_cwd, true);
    assert_memory_pristine(&ctrl_matrix);
    assert_memory_pristine(&treat_matrix);

    // Treatment arm: auto-closed room after reset_clean_close_coordinator_at -> reopen fresh.
    let treat_path = clocks_path.clone();
    let outcome = execute_reset_clean_close_coordinator_at_with_save(
        b.0.handle().clone(),
        treat_cwd.clone(),
        false,
        move |map| save_map_to(&treat_path, map),
    )
    .await
    .expect("treatment inactive reset-clean-close");
    assert_eq!(outcome, clean_outcome());
    {
        let g = b.3.lock().unwrap();
        assert_eq!(g.auto_closed_at(&treat_fqn), Some(t_auto));
        assert!(g.start_fresh_at(&treat_fqn).is_some());
    }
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

// 6. Race-caught live coordinator at replica_path
#[tokio::test]
async fn race_caught_live_coordinator_delegates_to_active_pipeline() {
    let f = ready_registered(true);
    let (coord_id, member_id) = (f.spawn_coord().await, f.spawn_member(false).await);

    assert_eq!(
        f.run_at_default(&f.coord_cwd, false).await.unwrap(),
        clean_outcome()
    );
    assert!(!f.has_session(coord_id).await && !f.has_session(member_id).await);
    f.assert_clocks_persisted();

    let events = f.drain_events();
    assert!(events
        .iter()
        .any(|(n, _)| n == "coordinator_manual_close_changed"));
    assert_task_clean_and_event(&f, &events);
    f.close().await;
}

// 7. Multi-session & non-coordinator refusal at canonical_replica
async fn assert_occupant_refusal(f: &RoomFixture, ids: &[Uuid], expected: &str) {
    let task_before = f.task_bytes();
    let (res, save_calls) = f.run_at_counting(&f.coord_cwd, true).await;
    let err = res.expect_err("occupant refusal must fail closed");
    assert!(err.to_lowercase().contains(expected), "got '{err}'");
    assert_eq!(save_calls, 0);
    assert_eq!(f.task_bytes(), task_before);
    assert!(f.b.3.lock().unwrap().snapshot().is_empty());
    for id in ids {
        assert!(f.has_session(*id).await, "session {id} must stay intact");
    }
}

#[tokio::test]
async fn multi_session_and_non_coordinator_occupants_refused_fail_closed() {
    // Single non-coordinator at coord_cwd.
    let f = ready_registered(true);
    let non_coord = f.spawn_at(&f.coord_cwd).await;
    assert_occupant_refusal(&f, &[non_coord], "orchestrator session").await;
    f.close().await;

    // Mixed coordinator + non-coordinator in both insertion orders.
    for coord_first in [true, false] {
        let f = ready_registered(true);
        let ids = if coord_first {
            vec![f.spawn_coord().await, f.spawn_at(&f.coord_cwd).await]
        } else {
            vec![f.spawn_at(&f.coord_cwd).await, f.spawn_coord().await]
        };
        assert_occupant_refusal(&f, &ids, "orchestrator session").await;
        f.close().await;
    }

    // Duplicate coordinator sessions occupying the same replica.
    let f = ready_registered(true);
    let (c1, c2) = (f.spawn_coord().await, f.spawn_coord().await);
    assert_occupant_refusal(&f, &[c1, c2], "multiple sessions").await;
    f.close().await;

    // Root-flagged session occupying coord_cwd (mixed with coordinator).
    let f = ready_registered(true);
    let (c1, root_id) = (f.spawn_coord().await, f.spawn_coord().await);
    f.b.1.read().await.set_is_root_agent(root_id, true).await;
    assert_occupant_refusal(&f, &[c1, root_id], "root agent").await;
    f.close().await;
}

// 8a. Security refusal matrix (non-symlink, in-process, zero mutations)
async fn assert_rejected_zero_mutations(f: &RoomFixture, candidate: &str, label: &str) {
    let task_before = f.task_bytes();
    let (res, calls) = f.run_at_counting(candidate, true).await;
    assert!(
        res.is_err(),
        "{label}: expected Err for '{candidate}', got {res:?}"
    );
    assert_eq!(calls, 0, "{label}: zero clock saves allowed");
    assert_eq!(f.task_bytes(), task_before, "{label}: TASK.md untouched");
    assert!(f.b.3.lock().unwrap().snapshot().is_empty(), "{label}");
}

fn seed_boundary_fixtures(
    f: &RoomFixture,
    project: &Path,
    ac_root: &Path,
) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let file_replica = f.wg_root.join("__agent_file");
    std::fs::write(&file_replica, "not-a-dir").unwrap();
    let nested_dir = Path::new(&f.coord_cwd).join("nested");
    std::fs::create_dir_all(&nested_dir).unwrap();
    let non_ac_room = project.join("sub").join("room-1-team").join("__agent_lead");
    std::fs::create_dir_all(&non_ac_room).unwrap();

    // Room whose team config has no coordinator.
    let no_coord_team = ac_root.join("_team_solo");
    let no_coord_room = ac_root.join("room-2-solo");
    let no_coord_rep = no_coord_room.join("__agent_solo");
    std::fs::create_dir_all(&no_coord_team).unwrap();
    std::fs::create_dir_all(ac_root.join("_agent_solo")).unwrap();
    std::fs::create_dir_all(&no_coord_rep).unwrap();
    std::fs::write(
        no_coord_team.join("config.json"),
        r#"{"agents":["../_agent_solo"]}"#,
    )
    .unwrap();
    (file_replica, nested_dir, non_ac_room, no_coord_rep)
}

#[tokio::test]
async fn security_refusal_matrix_basic_and_project_boundaries() {
    let f = ready_registered(true);
    let member_id = f.spawn_member(false).await;
    let project = f._temp.path().join("project");
    let ac_root = project.join(".ac");
    let (file_replica, nested_dir, non_ac_room, no_coord_rep) =
        seed_boundary_fixtures(&f, &project, &ac_root);

    // Unregistered external project with valid team config.
    let other_temp = tempfile::tempdir().unwrap();
    let other_wg = write_team_room_layout(
        &other_temp.path().join("other").join(".ac"),
        "team",
        "room-1-team",
        "lead",
        &[],
    );
    let root_dir = crate::config::root_agent::root_agent_dir().unwrap();
    let wg_disp = f.wg_root.display();
    let candidates = [
        ("empty", String::new()),
        ("whitespace", "   \t ".to_string()),
        ("nul-byte", format!("{}\0", f.coord_cwd)),
        ("rel-room", "room-1-team/__agent_lead".to_string()),
        ("rel-ac", ".ac/room-1-team/__agent_lead".to_string()),
        ("interior-dot-replica", format!("{wg_disp}/./__agent_lead")),
        (
            "interior-dot-ac",
            format!("{}/./room-1-team/__agent_lead", ac_root.display()),
        ),
        (
            "dotdot-same-room",
            format!("{wg_disp}/../room-1-team/__agent_lead"),
        ),
        (
            "dotdot-escape",
            format!("{wg_disp}/../../../other/.ac/room-1-team/__agent_lead"),
        ),
        (
            "nonexistent",
            f.wg_root
                .join("__agent_missing")
                .to_string_lossy()
                .into_owned(),
        ),
        ("file-not-dir", file_replica.to_string_lossy().into_owned()),
        (
            "unregistered-project",
            other_wg.join("__agent_lead").to_string_lossy().into_owned(),
        ),
        ("not-under-ac", non_ac_room.to_string_lossy().into_owned()),
        (
            "origin-matrix",
            ac_root.join("_agent_lead").to_string_lossy().into_owned(),
        ),
        ("replica-subdir", nested_dir.to_string_lossy().into_owned()),
        ("worker-replica", f.member_cwd.clone()),
        (
            "team-no-coordinator",
            no_coord_rep.to_string_lossy().into_owned(),
        ),
        ("root-agent-dir", root_dir),
    ];
    for (label, path) in &candidates {
        assert_rejected_zero_mutations(&f, path, label).await;
    }
    assert!(f.has_session(member_id).await);
    f.close().await;

    // Empty project_paths rejects even a valid coordinator layout.
    let empty_paths = RoomFixture::ready(true);
    let ac = empty_paths.wg_root.parent().unwrap();
    write_team_room_layout(ac, "team", "room-1-team", "lead", &["dev"]);
    assert_rejected_zero_mutations(&empty_paths, &empty_paths.coord_cwd, "empty-paths").await;
    empty_paths.close().await;
}

// 8b. Unix symlink alias refusals & positive registered symlinked project root
#[cfg(unix)]
#[tokio::test]
async fn security_refusal_matrix_symlinks_and_positive_registered_symlink_root() {
    use std::os::unix::fs::symlink;

    let f = ready_registered(true);
    let project = f._temp.path().join("project");
    let ac_root = project.join(".ac");

    // Escaping symlink (replica inside room points to another project's replica).
    let ext_temp = tempfile::tempdir().unwrap();
    let ext_wg = write_team_room_layout(
        &ext_temp.path().join("ext").join(".ac"),
        "team",
        "room-1-team",
        "lead",
        &[],
    );
    let escape_link = f.wg_root.join("__agent_escape");
    symlink(ext_wg.join("__agent_lead"), &escape_link).unwrap();

    // Same-room replica symlink alias: worker -> coord and coord -> worker.
    let worker_to_coord = f.wg_root.join("__agent_alias");
    symlink(&f.coord_cwd, &worker_to_coord).unwrap();
    let swap_wg = ac_root.join("room-3-swap");
    std::fs::create_dir_all(swap_wg.join("__agent_dev")).unwrap();
    let coord_to_worker = swap_wg.join("__agent_lead");
    symlink(swap_wg.join("__agent_dev"), &coord_to_worker).unwrap();

    // Room-level symlink aliases (inside .ac and external dir).
    let room_alias = ac_root.join("room-2-alias");
    symlink(&f.wg_root, &room_alias).unwrap();
    let ext_room_alias = f._temp.path().join("alias");
    symlink(&f.wg_root, &ext_room_alias).unwrap();

    // .ac-level symlink alias under a sibling project dir.
    let fake_ac_proj = f._temp.path().join("fake-ac-proj");
    std::fs::create_dir_all(&fake_ac_proj).unwrap();
    symlink(&ac_root, fake_ac_proj.join(".ac")).unwrap();

    // External project-dir symlink alias (unregistered outside/fake-proj -> project).
    let outside = f._temp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let fake_proj = outside.join("fake-proj");
    symlink(&project, &fake_proj).unwrap();

    let symlink_cases = [
        ("escape-replica", escape_link),
        ("worker-to-coord-alias", worker_to_coord),
        ("coord-to-worker-alias", coord_to_worker),
        ("room-alias-in-ac", room_alias.join("__agent_lead")),
        ("room-alias-ext", ext_room_alias.join("__agent_lead")),
        (
            "ac-level-alias",
            fake_ac_proj
                .join(".ac")
                .join("room-1-team")
                .join("__agent_lead"),
        ),
        (
            "external-project-alias",
            fake_proj
                .join(".ac")
                .join("room-1-team")
                .join("__agent_lead"),
        ),
    ];
    for (label, path) in &symlink_cases {
        assert_rejected_zero_mutations(&f, &path.to_string_lossy(), label).await;
    }
    f.close().await;

    // Positive: legitimately registered symlinked project root succeeds cleanly.
    verify_registered_symlink_project_root(true).await;
    verify_registered_symlink_project_root(false).await;
}

#[cfg(unix)]
async fn verify_registered_symlink_project_root(register_direct: bool) {
    use std::os::unix::fs::symlink;

    ensure_test_root_agent_dir();
    let temp = tempfile::tempdir().unwrap();
    let links_dir = temp.path().join("links");
    std::fs::create_dir_all(&links_dir).unwrap();
    let real_proj = if register_direct {
        temp.path().join("real").join("proj")
    } else {
        // Container-child symlink whose canonical target stays under the registered container.
        links_dir.join("targets").join("proj")
    };
    let real_wg =
        write_team_room_layout(&real_proj.join(".ac"), "team", "room-1-team", "lead", &[]);
    std::fs::write(real_wg.join("TASK.md"), DIRTY_TASK_BODY).unwrap();

    let link_proj = links_dir.join("work-alias");
    symlink(&real_proj, &link_proj).unwrap();

    let registered = if register_direct {
        link_proj.to_string_lossy().into_owned()
    } else {
        links_dir.to_string_lossy().into_owned()
    };
    let b = build_test_app_with_paths(
        true,
        Arc::new(ScriptedSpawnBackend::default()),
        true,
        vec![registered],
    );
    let (tx, rx) = std::sync::mpsc::channel();
    b.0.listen_any("workgroup_task_updated", move |ev| {
        let p: serde_json::Value = serde_json::from_str(ev.payload()).unwrap();
        let _ = tx.send(p);
    });

    let link_wg = link_proj.join(".ac").join("room-1-team");
    let link_replica = link_wg.join("__agent_lead").to_string_lossy().into_owned();
    let clocks_path = temp.path().join("sym-clocks.json");
    let path_for_save = clocks_path.clone();
    let res = execute_reset_clean_close_coordinator_at_with_save(
        b.0.handle().clone(),
        link_replica.clone(),
        false,
        move |m| save_map_to(&path_for_save, m),
    )
    .await
    .expect("registered symlinked project root should succeed");
    assert_eq!(res, clean_outcome());
    let fqn = crate::config::teams::agent_fqn_from_path(&link_replica);
    assert!(load_from(&clocks_path).start_fresh_at(&fqn).is_some());
    assert_eq!(
        task_ops::read_snapshot(&real_wg)
            .unwrap()
            .task_title
            .as_deref(),
        Some("Clean")
    );
    let emitted = rx.try_recv().expect("workgroup_task_updated emitted");
    assert_eq!(
        emitted["workgroupRoot"].as_str(),
        Some(link_wg.to_string_lossy().as_ref())
    );
    close_test_coordinator(&b.0).await;
}

// 8c. Missing managed state returns panic-free Err
#[tokio::test]
async fn missing_managed_state_returns_panic_free_error() {
    ensure_test_root_agent_dir();
    let no_clocks = RoomFixture::with_registered_project(
        true,
        Arc::new(ScriptedSpawnBackend::default()),
        false,
    );
    let before = no_clocks.task_bytes();
    let err = no_clocks
        .run_at_default(&no_clocks.coord_cwd, true)
        .await
        .expect_err("missing clocks fails closed");
    assert!(
        err.contains("Coordinator clocks state is unavailable"),
        "{err}"
    );
    assert_eq!(no_clocks.task_bytes(), before);
    no_clocks.close().await;

    // App with SessionManager + PtyManager + CoordinatorClocksState, missing SettingsState.
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        ScriptedSpawnBackend::default(),
    ))));
    let clocks: CoordinatorClocksState = Arc::new(Mutex::new(CoordinatorClocks::default()));
    let app = tauri::test::mock_builder()
        .manage(session_mgr)
        .manage(pty_mgr)
        .manage(clocks)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");

    let err = execute_reset_clean_close_coordinator_at_with_save(
        app.handle().clone(),
        "/tmp/unused".to_string(),
        true,
        |_| Ok(()),
    )
    .await
    .expect_err("missing SettingsState fails closed without panic");
    assert!(err.contains("Settings state is unavailable"), "{err}");

    let cascade_err = destroy::coordinator_cascade_close_enabled(app.handle())
        .await
        .expect_err("destroy cascade helper fails closed without panic");
    assert!(
        cascade_err.contains("Settings state is unavailable"),
        "{cascade_err}"
    );
    let plan_err = destroy::prepare_coordinator_close_plan_for_target(
        app.handle(),
        None,
        "/tmp/project/.ac/room-1-team/__agent_lead",
        false,
    )
    .await
    .err()
    .expect("prepare plan fails closed without SettingsState");
    assert!(
        plan_err.contains("Settings state is unavailable"),
        "{plan_err}"
    );
}

// 8d. Subprocess-isolated root protection, temp-room, and CWD-resolved relative path
#[tokio::test]
async fn subprocess_isolated_root_protection_temp_room_and_relative_cwd() {
    const PATH: &str = concat!(
        module_path!(),
        "::subprocess_isolated_root_protection_temp_room_and_relative_cwd"
    );
    let Some(scenario) = case_child(
        PATH,
        &["missing-root", "missing-cwd", "temp-room", "relative-cwd"],
    ) else {
        for scenario in ["missing-root", "missing-cwd", "temp-room"] {
            run_case(PATH, scenario, Vec::new(), |_| {});
        }
        let temp = tempfile::tempdir().unwrap();
        let proj = temp.path().join("project");
        let wg = write_team_room_layout(&proj.join(".ac"), "team", "room-1-team", "lead", &[]);
        std::fs::write(wg.join("TASK.md"), DIRTY_TASK_BODY).unwrap();
        let proj_for_cmd = proj.clone();
        run_case(PATH, "relative-cwd", vec![temp], move |cmd| {
            cmd.current_dir(&proj_for_cmd)
                .env(CASE_FIXTURE, &proj_for_cmd);
        });
        return;
    };

    let configured = std::env::var("AGENTSCOMMANDER_TEST_CONFIG_DIR").unwrap();
    assert_eq!(crate::config::config_dir().unwrap(), Path::new(&configured));
    let root = Path::new(&configured).join(crate::config::ROOT_AGENT_DIR_NAME);
    match scenario {
        "missing-root" | "missing-cwd" => run_root_protection_child(scenario, &root).await,
        "temp-room" => run_temp_room_child(Path::new(&configured), &root).await,
        "relative-cwd" => run_relative_cwd_child(&root).await,
        _ => unreachable!(),
    }
    case_done(PATH, scenario);
}

async fn run_root_protection_child(scenario: &str, root: &Path) {
    if scenario == "missing-cwd" {
        std::fs::create_dir(root).unwrap();
    } else {
        assert!(!root.exists());
    }
    let f =
        RoomFixture::with_registered_project(true, Arc::new(ScriptedSpawnBackend::default()), true);
    if scenario == "missing-cwd" {
        vanish_dir(&f.coord_cwd);
    }
    let task_before = f.task_bytes();
    let (res, calls) = f.run_at_counting(&f.coord_cwd, true).await;
    let err = res.expect_err("protection guard must fail closed");
    assert!(err.contains("Root Agent protection"), "{err}");
    assert_eq!(calls, 0);
    assert_eq!(f.task_bytes(), task_before);
    assert!(f.b.3.lock().unwrap().snapshot().is_empty());
    if scenario == "missing-root" {
        assert!(!root.exists());
    }
    f.close().await;
}

async fn run_temp_room_child(config_dir: &Path, root: &Path) {
    std::fs::create_dir(root).unwrap();
    let tr_rep = config_dir.join("temp-room-tr01").join("__agent_lead");
    std::fs::create_dir_all(&tr_rep).unwrap();
    let b = build_test_app_with_paths(
        true,
        Arc::new(ScriptedSpawnBackend::default()),
        true,
        vec![config_dir.to_string_lossy().into_owned()],
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = Arc::clone(&calls);
    let res = execute_reset_clean_close_coordinator_at_with_save(
        b.0.handle().clone(),
        tr_rep.to_string_lossy().into_owned(),
        true,
        move |_| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    )
    .await;
    assert!(res.is_err(), "temp room must be rejected: {res:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    close_test_coordinator(&b.0).await;
}

async fn run_relative_cwd_child(root: &Path) {
    std::fs::create_dir(root).unwrap();
    let proj = PathBuf::from(std::env::var(CASE_FIXTURE).unwrap());
    let rel = ".ac/room-1-team/__agent_lead";
    assert!(Path::new(rel).is_dir(), "precondition: rel resolves in CWD");
    let task_path = proj.join(".ac").join("room-1-team").join("TASK.md");
    let task_before = std::fs::read(&task_path).unwrap();

    let b = build_test_app_with_paths(
        true,
        Arc::new(ScriptedSpawnBackend::default()),
        true,
        vec![proj.to_string_lossy().into_owned()],
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = Arc::clone(&calls);
    let err = execute_reset_clean_close_coordinator_at_with_save(
        b.0.handle().clone(),
        rel.to_string(),
        true,
        move |_| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    )
    .await
    .expect_err("relative path must fail closed even when CWD resolves it");
    assert!(err.contains("absolute"), "{err}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read(&task_path).unwrap(), task_before);
    close_test_coordinator(&b.0).await;
}

// 9. Failure & rollback matrix
#[tokio::test]
async fn inactive_pre_destroy_save_error_rolls_back_only_new_stamp() {
    let ts = chrono::DateTime::from_timestamp(1_700_000_500, 0).unwrap();
    for preexisting in [None, Some(ts)] {
        let f = ready_registered(true);
        let member_id = f.spawn_member(false).await;
        if let Some(t) = preexisting {
            assert!(f.b.3.lock().unwrap().mark_start_fresh(&f.fqn, t));
        }
        let task_before = f.task_bytes();
        let err = f
            .run_at_with_save(&f.coord_cwd, false, |_| Err("pre-destroy disk full".into()))
            .await
            .expect_err("pre-destroy save failure aborts");
        assert!(err.contains("pre-destroy disk full"), "{err}");
        assert_eq!(f.b.3.lock().unwrap().start_fresh_at(&f.fqn), preexisting);
        assert!(f.has_session(member_id).await && f.task_bytes() == task_before);
        f.close().await;
    }
}

#[tokio::test]
async fn inactive_cascade_member_kill_failure_rolls_back_and_preserves_error() {
    ensure_test_root_agent_dir();
    let f =
        RoomFixture::with_registered_project(true, Arc::new(FailingKillBackend::default()), true);
    let member_id = f.spawn_member(false).await;
    let task_before = f.task_bytes();

    let err = f
        .run_at_default(&f.coord_cwd, false)
        .await
        .expect_err("all-failed cascade must fail closed");
    assert!(
        err.contains("Failed to close live team members") && err.contains("synthetic kill failure"),
        "{err}"
    );
    f.assert_clocks_rolled_back();
    assert!(f.has_session(member_id).await && f.task_bytes() == task_before);
    assert!(f.drain_events().is_empty());
    f.close().await;
}

#[tokio::test]
async fn inactive_post_destroy_task_and_publish_failures_return_partial_outcomes() {
    // Corrupt TASK-clean.pending.json -> task_cleaned: false, task_error: Some(_).
    let f = ready_registered(true);
    let member_id = f.spawn_member(false).await;
    std::fs::write(f.wg_root.join("TASK-clean.pending.json"), "{corrupt").unwrap();
    let outcome = f
        .run_at_default(&f.coord_cwd, false)
        .await
        .expect("partial Ok");
    assert!(outcome.closed && !outcome.task_cleaned && outcome.working_count == 0);
    assert!(outcome.task_error.is_some() && outcome.clocks_warning.is_none());
    assert!(!f.has_session(member_id).await);
    assert!(f.disk_clocks().start_fresh_at(&f.fqn).is_some());
    f.close().await;

    // Post-commit publish_committed_task failure -> task_cleaned: true, task_error: Some(_).
    let f = ready_registered(true);
    let path = f.clocks_path.clone();
    let outcome = execute_reset_clean_close_coordinator_at_with_hooks(
        f.b.0.handle().clone(),
        f.coord_cwd.clone(),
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
