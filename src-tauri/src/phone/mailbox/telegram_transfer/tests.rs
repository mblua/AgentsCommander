use super::*;

use crate::config::teams::unique_registered_project_dir;
use crate::pty::backend::SessionBackendKind;

fn write_room_fixture(
    project_dir: &Path,
    team: &str,
    room: &str,
    coordinator: &str,
    members: &[&str],
) {
    let ac_root = project_dir.join(".ac");
    let team_dir = ac_root.join(format!("_team_{team}"));
    ensure_mailbox_archive_directory(&team_dir).expect("create team dir");
    let mut all_agents = vec![coordinator];
    all_agents.extend_from_slice(members);
    let refs: Vec<String> = all_agents
        .iter()
        .map(|name| format!("\"../_agent_{name}\""))
        .collect();
    for name in &all_agents {
        let origin = ac_root.join(format!("_agent_{name}"));
        ensure_mailbox_archive_directory(&origin).expect("create origin dir");
        let replica = ac_root.join(room).join(format!("__agent_{name}"));
        ensure_mailbox_archive_directory(&replica).expect("create replica dir");
        let cfg = format!("{{\"identity\":\"../../_agent_{name}\"}}");
        write_mailbox_response(
            &replica.join(concat!("config", ".", "json")),
            cfg.as_bytes(),
        )
        .expect("write replica config");
    }
    let team_cfg = format!(
        "{{\"agents\":[{}],\"coordinator\":\"../_agent_{coordinator}\"}}",
        refs.join(",")
    );
    write_mailbox_response(
        &team_dir.join(concat!("config", ".", "json")),
        team_cfg.as_bytes(),
    )
    .expect("write team config");
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn mock_session(id: Uuid, cwd: &str, status: SessionStatus, is_root: bool) -> SessionInfo {
    SessionInfo {
        id: id.to_string(),
        name: "test".to_string(),
        shell: "bash".to_string(),
        shell_args: Vec::new(),
        backend_kind: SessionBackendKind::LocalProcess,
        effective_shell_args: None,
        created_at: "2026-12-28T00:00:00Z".to_string(),
        working_directory: cwd.to_string(),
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
        is_root_agent: is_root,
        token: Uuid::new_v4().to_string(),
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

fn bot(id: &str, label: &str) -> ConfiguredBotSummary {
    ConfiguredBotSummary {
        id: id.to_string(),
        label: label.to_string(),
    }
}

fn bridge(session_id: Uuid, bot_id: &str, bot_label: &str) -> BridgeSummary {
    BridgeSummary {
        session_id,
        bot_id: bot_id.to_string(),
        bot_label: bot_label.to_string(),
    }
}

fn transfer_req(
    to: &str,
    bot_id: Option<&str>,
    bot_label: Option<&str>,
    note: Option<&str>,
) -> TransferRequestBody {
    TransferRequestBody {
        to: to.to_string(),
        bot_id: bot_id.map(str::to_string),
        bot_label: bot_label.map(str::to_string),
        note: note.map(str::to_string),
    }
}

fn detach_req(
    from: Option<&str>,
    bot_id: Option<&str>,
    bot_label: Option<&str>,
    note: Option<&str>,
) -> DetachRequestBody {
    DetachRequestBody {
        from: from.map(str::to_string),
        bot_id: bot_id.map(str::to_string),
        bot_label: bot_label.map(str::to_string),
        note: note.map(str::to_string),
    }
}

fn room_target(
    project: &str,
    room: &str,
    agent: &str,
    replica_dir: PathBuf,
    is_orchestrator: bool,
) -> ResolvedTarget {
    ResolvedTarget::RoomReplica {
        project: project.to_string(),
        room: room.to_string(),
        agent: agent.to_string(),
        fqn: format!("{project}:{room}/{agent}"),
        replica_dir,
        is_orchestrator,
    }
}

fn no_holder(_: Uuid) -> Option<HolderSnapshot> {
    None
}

#[test]
fn action_predicate_and_request_deny_unknown_fields() {
    assert!(is_telegram_transfer_action(Some("telegram-transfer")));
    assert!(is_telegram_transfer_action(Some("telegram-detach")));
    assert!(!is_telegram_transfer_action(Some("raise-hand")));
    assert!(!is_telegram_transfer_action(None));

    let bad_transfer = r#"{"to":"agentscommander://root-agent","extra":1}"#;
    assert!(serde_json::from_str::<TransferRequestBody>(bad_transfer).is_err());
    let bad_detach = r#"{"from":"agentscommander://root-agent","unknown":true}"#;
    assert!(serde_json::from_str::<DetachRequestBody>(bad_detach).is_err());

    let ok_transfer: TransferRequestBody =
        serde_json::from_str(r#"{"to":"agentscommander://root-agent","note":"handoff"}"#).unwrap();
    assert_eq!(ok_transfer.note.as_deref(), Some("handoff"));
    let ok_detach: DetachRequestBody = serde_json::from_str(r"{}").unwrap();
    assert_eq!(ok_detach.from, None);
}

#[test]
fn parse_transfer_target_accepts_canonical_shapes_only() {
    assert_eq!(
        parse_transfer_target("agentscommander://root-agent"),
        Ok(ParsedTarget::RootAgent)
    );
    assert_eq!(
        parse_transfer_target("agentscommander://temp-room/tr75"),
        Ok(ParsedTarget::TempRoom(
            "agentscommander://temp-room/tr75".to_string()
        ))
    );
    assert_eq!(
        parse_transfer_target("proj-a:room-5-dev-team"),
        Ok(ParsedTarget::RoomOrchestrator {
            project: "proj-a".to_string(),
            room: "room-5-dev-team".to_string(),
        })
    );
    assert_eq!(
        parse_transfer_target("proj-a:wg-1-dev/alice"),
        Ok(ParsedTarget::RoomReplica {
            project: "proj-a".to_string(),
            room: "wg-1-dev".to_string(),
            agent: "alice".to_string(),
        })
    );
}

#[test]
fn parse_transfer_target_rejects_traversal_wildcards_and_malformed_inputs() {
    let oversized = format!("proj:room-1-dev/{}", "a".repeat(MAX_TARGET_LEN));
    let invalid = [
        "",
        oversized.as_str(),
        "proj:room-1-dev/../../other",
        "proj:room-1-dev/a/b",
        r"proj:room-1-..\evil",
        r"proj:room-1-dev\evil",
        "../proj:room-1-dev",
        "proj:room-1-dev/..",
        "proj:room-1-dev/.",
        ".:room-1-dev/alice",
        "..:room-1-dev/alice",
        "proj:room-1-..",
        "proj:room-1-dev/a*b",
        "proj:room-1-dev/a?b",
        "proj:room-1-dev/a\"b",
        "proj:room-1-dev/a<b",
        "proj:room-1-dev/a>b",
        "proj:room-1-dev/a|b",
        "proj:room-1-dev/a\nb",
        "proj:room-1-dev/a\0b",
        "proj:room-1-dev/a\u{202E}b",
        "proj:room-1-dev/__agent_x",
        "proj:room-1-dev/_agent_x",
        "alice",
        "room-1-dev/alice",
        "proj:notaroom/alice",
        "proj:room-abc-dev/alice",
        "proj:room-1-dev:extra",
        "agentscommander://temp-room/tr00",
    ];
    for candidate in invalid {
        assert!(
            parse_transfer_target(candidate).is_err(),
            "expected rejection for {candidate:?}"
        );
    }
}

#[test]
fn unique_project_and_room_target_resolution_handles_dedup_and_ambiguity() {
    let temp = tempfile::tempdir().unwrap();
    let dir_a = temp.path().join("reg-a/acme");
    let dir_b = temp.path().join("reg-b/acme");
    write_room_fixture(&dir_a, "dev", "room-1-dev", "lead", &["worker"]);
    write_room_fixture(&dir_b, "dev", "room-1-dev", "lead", &["worker"]);

    let parent_and_direct = vec![path_str(&temp.path().join("reg-a")), path_str(&dir_a)];
    let unique = unique_registered_project_dir("acme", &parent_and_direct).unwrap();
    assert_eq!(
        canonical_normalized_path(&unique),
        canonical_normalized_path(&dir_a)
    );
    assert!(unique_registered_project_dir("unknown", &parent_and_direct)
        .unwrap_err()
        .contains("not found in registered projects"));
    assert!(
        unique_registered_project_dir("acme", &[path_str(&dir_a), path_str(&dir_b)])
            .unwrap_err()
            .contains("ambiguous across registered projects")
    );

    let (orch_fqn, orch_dir) =
        resolve_room_orchestrator_target("acme", "room-1-dev", &parent_and_direct).unwrap();
    assert_eq!(orch_fqn, "acme:room-1-dev/lead");
    assert_eq!(
        canonical_normalized_path(&orch_dir),
        canonical_normalized_path(&dir_a.join(".ac/room-1-dev/__agent_lead"))
    );

    let (_, _, lead_is_orch) =
        resolve_room_replica_target("acme", "room-1-dev", "lead", &parent_and_direct).unwrap();
    let (_, _, worker_is_orch) =
        resolve_room_replica_target("acme", "room-1-dev", "worker", &parent_and_direct).unwrap();
    assert!(lead_is_orch);
    assert!(!worker_is_orch);
}

#[test]
fn anti_hijack_basename_collision_never_selects_unregistered_project() {
    let temp = tempfile::tempdir().unwrap();
    let registered = temp.path().join("registered/acme");
    let unregistered = temp.path().join("unregistered/acme");
    write_room_fixture(&registered, "dev", "room-1-dev", "lead", &["worker"]);
    write_room_fixture(&unregistered, "dev", "room-1-dev", "lead", &["worker"]);

    let reg_worker = registered.join(".ac/room-1-dev/__agent_worker");
    let unreg_worker = unregistered.join(".ac/room-1-dev/__agent_worker");
    let parsed = parse_transfer_target("acme:room-1-dev/worker").unwrap();
    let resolved = resolve_transfer_target(&parsed, &[path_str(&registered)], &[], true).unwrap();

    let reg_id = Uuid::new_v4();
    let unreg_id = Uuid::new_v4();
    let sessions = vec![
        mock_session(
            reg_id,
            &path_str(&reg_worker),
            SessionStatus::Exited(0),
            false,
        ),
        mock_session(
            unreg_id,
            &path_str(&unreg_worker),
            SessionStatus::Active,
            false,
        ),
    ];
    let err = find_awake_target_session(&resolved, &sessions, &HashSet::from([unreg_id]), &[])
        .unwrap_err();
    assert!(err.contains("is not awake"));
    assert!(err.contains("implicit wake is disabled"));

    let reg_subdir = reg_worker.join("repo-sub");
    ensure_mailbox_archive_directory(&reg_subdir).unwrap();
    let awake_sessions = vec![
        mock_session(
            unreg_id,
            &path_str(&unreg_worker),
            SessionStatus::Active,
            false,
        ),
        mock_session(
            reg_id,
            &path_str(&reg_subdir),
            SessionStatus::Running,
            false,
        ),
    ];
    let picked = find_awake_target_session(
        &resolved,
        &awake_sessions,
        &HashSet::from([unreg_id, reg_id]),
        &[],
    )
    .unwrap();
    assert_eq!(picked, reg_id);
}

#[test]
fn archived_project_rejected_on_transfer_but_allowed_for_root_detach_resolution() {
    let temp = tempfile::tempdir().unwrap();
    let archived = temp.path().join("archived/acme");
    write_room_fixture(&archived, "dev", "room-1-dev", "lead", &["worker"]);

    let paths = vec![path_str(&archived)];
    let normalized_archived = normalize_project_roots(&paths);
    let parsed = parse_transfer_target("acme:room-1-dev/lead").unwrap();
    assert!(
        resolve_transfer_target(&parsed, &paths, &normalized_archived, true)
            .unwrap_err()
            .contains("archived project")
    );

    let resolved = resolve_transfer_target(&parsed, &paths, &normalized_archived, false).unwrap();
    let lead_id = Uuid::new_v4();
    let lead_dir = archived.join(".ac/room-1-dev/__agent_lead");
    let sessions = vec![mock_session(
        lead_id,
        &path_str(&lead_dir),
        SessionStatus::Active,
        false,
    )];
    assert!(find_awake_target_session(
        &resolved,
        &sessions,
        &HashSet::from([lead_id]),
        &normalized_archived,
    )
    .unwrap_err()
    .contains("is not awake"));
}

#[test]
fn exited_shadowing_probe_selects_live_pty_session_across_all_target_kinds() {
    let temp = tempfile::tempdir().unwrap();
    let root_cwd = path_str(&temp.path().join("isolated-root"));
    let root_exited = Uuid::new_v4();
    let root_no_pty = Uuid::new_v4();
    let root_idle = Uuid::new_v4();
    let root_active = Uuid::new_v4();
    let root_sessions = vec![
        mock_session(root_exited, &root_cwd, SessionStatus::Exited(0), true),
        mock_session(root_no_pty, &root_cwd, SessionStatus::Active, true),
        mock_session(root_idle, &root_cwd, SessionStatus::Idle, true),
        mock_session(root_active, &root_cwd, SessionStatus::Active, true),
    ];
    let root_live = HashSet::from([root_exited, root_idle, root_active]);
    assert_eq!(
        find_awake_target_session(&ResolvedTarget::RootAgent, &root_sessions, &root_live, &[]),
        Ok(root_active)
    );
    assert!(find_awake_target_session(
        &ResolvedTarget::RootAgent,
        &[mock_session(
            root_no_pty,
            &root_cwd,
            SessionStatus::Active,
            true
        )],
        &HashSet::new(),
        &[],
    )
    .unwrap_err()
    .contains("is not awake"));

    let cfg_dir = crate::config::config_dir().expect("config dir");
    let tr_cwd = path_str(&cfg_dir.join("temp-room-tr74"));
    let tr_exited = Uuid::new_v4();
    let tr_live_id = Uuid::new_v4();
    let tr_target = ResolvedTarget::TempRoom("agentscommander://temp-room/tr74".to_string());
    let tr_sessions = vec![
        mock_session(tr_exited, &tr_cwd, SessionStatus::Exited(0), false),
        mock_session(tr_live_id, &tr_cwd, SessionStatus::Active, false),
    ];
    assert_eq!(
        find_awake_target_session(&tr_target, &tr_sessions, &HashSet::from([tr_live_id]), &[]),
        Ok(tr_live_id)
    );
}

#[test]
fn non_root_transfer_allows_root_and_own_room_and_enforces_bridge_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let proj_a = temp.path().join("proj-a");
    write_room_fixture(&proj_a, "dev", "room-1-dev", "lead", &["worker"]);
    let caller_id = Uuid::new_v4();
    let peer_id = Uuid::new_v4();
    let root_id = Uuid::new_v4();
    let caller = CallerIdentity {
        id: caller_id,
        working_directory: path_str(&proj_a.join(".ac/room-1-dev/__agent_lead")),
        label: "proj-a:room-1-dev/lead".to_string(),
        is_root: false,
        outbox_project: Some(path_str(&proj_a)),
    };
    let bots = vec![bot("b1", "Bot1"), bot("b2", "Bot2")];
    let empty_bridges = Vec::new();
    let own_bridges = vec![bridge(caller_id, "b1", "Bot1")];
    let ptys = HashSet::new();
    let empty_state = TransferAuthState {
        bots: &bots,
        bridges: &empty_bridges,
        sessions: &[],
        live_pty_ids: &ptys,
    };
    let own_state = TransferAuthState {
        bots: &bots,
        bridges: &own_bridges,
        sessions: &[],
        live_pty_ids: &ptys,
    };

    assert!(authorize_transfer(
        &caller,
        &ResolvedTarget::RootAgent,
        root_id,
        &empty_state,
        &transfer_req(ROOT_AGENT_SENDER, None, None, None),
    )
    .unwrap_err()
    .contains("no Telegram bot attached"));
    assert!(authorize_transfer(
        &caller,
        &ResolvedTarget::RootAgent,
        root_id,
        &own_state,
        &transfer_req(ROOT_AGENT_SENDER, Some("b2"), None, None),
    )
    .unwrap_err()
    .contains("Bot1"));

    let to_root = authorize_transfer(
        &caller,
        &ResolvedTarget::RootAgent,
        root_id,
        &own_state,
        &transfer_req(ROOT_AGENT_SENDER, None, None, Some("back")),
    )
    .unwrap();
    assert_eq!(to_root.bot_id, "b1");
    assert_eq!(to_root.notify_session_id, Some(root_id));
    assert_eq!(to_root.note.as_deref(), Some("back"));

    let peer_target = room_target(
        "proj-a",
        "room-1-dev",
        "worker",
        proj_a.join(".ac/room-1-dev/__agent_worker"),
        false,
    );
    let to_peer = authorize_transfer(
        &caller,
        &peer_target,
        peer_id,
        &own_state,
        &transfer_req("proj-a:room-1-dev/worker", Some("b1"), None, None),
    )
    .unwrap();
    assert_eq!(to_peer.target_session_id, peer_id);
    assert_eq!(to_peer.notify_session_id, Some(peer_id));
}

#[test]
fn non_root_transfer_rejects_self_cross_room_spoofed_project_and_temp_room() {
    let temp = tempfile::tempdir().unwrap();
    let proj_a = temp.path().join("proj-a");
    let proj_b = temp.path().join("proj-b");
    write_room_fixture(&proj_a, "dev", "room-1-dev", "lead", &["worker"]);
    write_room_fixture(&proj_a, "dev", "room-2-dev", "lead", &["worker"]);
    write_room_fixture(&proj_b, "dev", "room-1-dev", "lead", &["worker"]);

    let (caller_id, peer_id, root_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let caller = CallerIdentity {
        id: caller_id,
        working_directory: path_str(&proj_a.join(".ac/room-1-dev/__agent_lead")),
        label: "proj-a:room-1-dev/lead".to_string(),
        is_root: false,
        outbox_project: Some(path_str(&proj_a)),
    };
    let bots = vec![bot("b1", "Bot1")];
    let bridges = vec![bridge(caller_id, "b1", "Bot1")];
    let ptys = HashSet::new();
    let state = TransferAuthState {
        bots: &bots,
        bridges: &bridges,
        sessions: &[],
        live_pty_ids: &ptys,
    };
    let self_target = room_target(
        "proj-a",
        "room-1-dev",
        "lead",
        proj_a.join(".ac/room-1-dev/__agent_lead"),
        true,
    );
    let cross_room = room_target(
        "proj-a",
        "room-2-dev",
        "worker",
        proj_a.join(".ac/room-2-dev/__agent_worker"),
        false,
    );
    let spoofed = room_target(
        "proj-a",
        "room-1-dev",
        "worker",
        proj_b.join(".ac/room-1-dev/__agent_worker"),
        false,
    );
    let tr_target = ResolvedTarget::TempRoom("agentscommander://temp-room/tr75".to_string());
    let req = |to: &str| transfer_req(to, None, None, None);

    assert!(authorize_transfer(&caller, &self_target, caller_id, &state, &req("a")).is_err());
    assert!(
        authorize_transfer(&caller, &cross_room, peer_id, &state, &req("a"))
            .unwrap_err()
            .contains("Permission denied")
    );
    assert!(
        authorize_transfer(&caller, &spoofed, peer_id, &state, &req("a"))
            .unwrap_err()
            .contains("does not belong to caller's project")
    );
    assert!(
        authorize_transfer(&caller, &tr_target, peer_id, &state, &req("a"))
            .unwrap_err()
            .contains("Permission denied")
    );

    let tr_caller = CallerIdentity {
        id: caller_id,
        working_directory: "/tmp/temp-room-tr75".to_string(),
        label: "agentscommander://temp-room/tr75".to_string(),
        is_root: false,
        outbox_project: None,
    };
    assert!(authorize_transfer(
        &tr_caller,
        &ResolvedTarget::RootAgent,
        root_id,
        &state,
        &req("a")
    )
    .is_ok());
    assert!(authorize_transfer(&tr_caller, &self_target, peer_id, &state, &req("a")).is_err());
}

#[test]
fn root_transfer_free_bot_assign_and_non_orchestrator_denial() {
    let (root_id, orch_id, worker_id, tr_id) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let root = CallerIdentity {
        id: root_id,
        working_directory: "/tmp/root".to_string(),
        label: ROOT_AGENT_SENDER.to_string(),
        is_root: true,
        outbox_project: None,
    };
    let orch = room_target(
        "proj-a",
        "room-1-dev",
        "lead",
        PathBuf::from("/tmp/proj-a/.ac/room-1-dev/__agent_lead"),
        true,
    );
    let worker = room_target(
        "proj-a",
        "room-1-dev",
        "worker",
        PathBuf::from("/tmp/proj-a/.ac/room-1-dev/__agent_worker"),
        false,
    );
    let bots = vec![bot("b1", "OpsBot"), bot("b2", "DevBot")];
    let ptys = HashSet::new();
    let free = TransferAuthState {
        bots: &bots,
        bridges: &[],
        sessions: &[],
        live_pty_ids: &ptys,
    };

    let worker_req = transfer_req("proj-a:room-1-dev/worker", Some("b1"), None, None);
    assert!(
        authorize_transfer(&root, &worker, worker_id, &free, &worker_req)
            .unwrap_err()
            .contains("Permission denied")
    );
    let bare_req = transfer_req("proj-a:room-1-dev", None, None, None);
    assert!(authorize_transfer(&root, &orch, orch_id, &free, &bare_req)
        .unwrap_err()
        .contains("Multiple Telegram bots"));

    let label_req = transfer_req("proj-a:room-1-dev", None, Some("DevBot"), Some("take over"));
    let assign = authorize_transfer(&root, &orch, orch_id, &free, &label_req).unwrap();
    assert_eq!(
        (assign.bot_id.as_str(), assign.source_session_id),
        ("b2", None)
    );
    assert_eq!(assign.notify_session_id, Some(orch_id));

    let tr = ResolvedTarget::TempRoom("agentscommander://temp-room/tr75".to_string());
    let tr_req = transfer_req("agentscommander://temp-room/tr75", Some("b1"), None, None);
    let assign_tr = authorize_transfer(&root, &tr, tr_id, &free, &tr_req).unwrap();
    assert_eq!(assign_tr.notify_session_id, Some(tr_id));

    let self_req = transfer_req(ROOT_AGENT_SENDER, Some("b1"), None, None);
    let assign_self =
        authorize_transfer(&root, &ResolvedTarget::RootAgent, root_id, &free, &self_req).unwrap();
    assert_eq!(
        (assign_self.source_session_id, assign_self.notify_session_id),
        (None, None)
    );
}

#[test]
fn root_transfer_held_bot_self_transfer_and_revoke_first_denial() {
    let (root_id, orch_id, worker_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let root = CallerIdentity {
        id: root_id,
        working_directory: "/tmp/root".to_string(),
        label: ROOT_AGENT_SENDER.to_string(),
        is_root: true,
        outbox_project: None,
    };
    let orch = room_target(
        "proj-a",
        "room-1-dev",
        "lead",
        PathBuf::from("/tmp/proj-a/.ac/room-1-dev/__agent_lead"),
        true,
    );
    let bots = vec![bot("b1", "OpsBot"), bot("b2", "DevBot")];
    let sessions = vec![mock_session(
        worker_id,
        "/tmp/proj-a/.ac/room-1-dev/__agent_worker",
        SessionStatus::Active,
        false,
    )];
    let bridges = vec![
        bridge(root_id, "b1", "OpsBot"),
        bridge(worker_id, "b2", "DevBot"),
    ];
    let ptys = HashSet::new();
    let held = TransferAuthState {
        bots: &bots,
        bridges: &bridges,
        sessions: &sessions,
        live_pty_ids: &ptys,
    };

    let move_req = transfer_req("proj-a:room-1-dev", None, None, None);
    let root_move = authorize_transfer(&root, &orch, orch_id, &held, &move_req).unwrap();
    assert_eq!(
        (root_move.bot_id.as_str(), root_move.source_session_id),
        ("b1", Some(root_id))
    );

    let self_req = transfer_req(ROOT_AGENT_SENDER, None, None, None);
    assert!(
        authorize_transfer(&root, &ResolvedTarget::RootAgent, root_id, &held, &self_req)
            .unwrap_err()
            .contains("already attached")
    );

    let b2_req = transfer_req("proj-a:room-1-dev", Some("b2"), None, None);
    let held_err = authorize_transfer(&root, &orch, orch_id, &held, &b2_req).unwrap_err();
    assert!(held_err.contains("proj-a:room-1-dev/worker") && held_err.contains("revoke it first"));
}

#[test]
fn detach_non_root_and_root_from_predicates() {
    let temp = tempfile::tempdir().unwrap();
    let proj = temp.path().join("proj-a");
    write_room_fixture(&proj, "dev", "room-1-dev", "lead", &["worker"]);
    let worker_dir = proj.join(".ac/room-1-dev/__agent_worker");
    let worker_cwd = path_str(&worker_dir);
    let worker_resolved = room_target("proj-a", "room-1-dev", "worker", worker_dir, false);

    let root_id = Uuid::new_v4();
    let worker_awake = Uuid::new_v4();
    let worker_exited = Uuid::new_v4();
    let root = CallerIdentity {
        id: root_id,
        working_directory: "/tmp/root".to_string(),
        label: ROOT_AGENT_SENDER.to_string(),
        is_root: true,
        outbox_project: None,
    };
    let worker_caller = CallerIdentity {
        id: worker_awake,
        working_directory: worker_cwd.clone(),
        label: "proj-a:room-1-dev/worker".to_string(),
        is_root: false,
        outbox_project: Some(path_str(&proj)),
    };
    let bots = vec![bot("b1", "OpsBot"), bot("b2", "DevBot")];
    let sessions = vec![
        mock_session(worker_awake, &worker_cwd, SessionStatus::Active, false),
        mock_session(worker_exited, &worker_cwd, SessionStatus::Exited(0), false),
    ];
    let live_ptys = HashSet::from([worker_awake]);
    let awake_bridge = vec![bridge(worker_awake, "b1", "OpsBot")];
    let awake_state = TransferAuthState {
        bots: &bots,
        bridges: &awake_bridge,
        sessions: &sessions,
        live_pty_ids: &live_ptys,
    };

    assert!(authorize_detach(
        &worker_caller,
        None,
        &awake_state,
        &no_holder,
        &detach_req(Some("proj-a:room-1-dev/lead"), None, None, None),
    )
    .unwrap_err()
    .contains("only the Root Agent may detach"));

    let self_detach = authorize_detach(
        &worker_caller,
        None,
        &awake_state,
        &no_holder,
        &detach_req(None, None, None, Some("done")),
    )
    .unwrap();
    assert!(!self_detach.actor_is_root && self_detach.notify_session_id.is_none());

    let revoke_awake = authorize_detach(
        &root,
        Some(&worker_resolved),
        &awake_state,
        &no_holder,
        &detach_req(Some("proj-a:room-1-dev/worker"), None, None, Some("end")),
    )
    .unwrap();
    assert!(revoke_awake.actor_is_root);
    assert_eq!(revoke_awake.notify_session_id, Some(worker_awake));

    let exited_bridge = vec![bridge(worker_exited, "b1", "OpsBot")];
    let exited_state = TransferAuthState {
        bots: &bots,
        bridges: &exited_bridge,
        sessions: &sessions,
        live_pty_ids: &live_ptys,
    };
    let revoke_exited = authorize_detach(
        &root,
        Some(&worker_resolved),
        &exited_state,
        &no_holder,
        &detach_req(Some("proj-a:room-1-dev/worker"), None, None, None),
    )
    .unwrap();
    assert_eq!(revoke_exited.source_session_id, worker_exited);
    assert_eq!(revoke_exited.notify_session_id, None);
}

#[test]
fn detach_root_multi_bridge_by_bot_and_bare_predicates() {
    let temp = tempfile::tempdir().unwrap();
    let proj = temp.path().join("proj-a");
    write_room_fixture(&proj, "dev", "room-1-dev", "lead", &["worker"]);
    let worker_dir = proj.join(".ac/room-1-dev/__agent_worker");
    let worker_cwd = path_str(&worker_dir);
    let worker_resolved = room_target("proj-a", "room-1-dev", "worker", worker_dir, false);

    let root_id = Uuid::new_v4();
    let worker_awake = Uuid::new_v4();
    let worker_exited = Uuid::new_v4();
    let root = CallerIdentity {
        id: root_id,
        working_directory: "/tmp/root".to_string(),
        label: ROOT_AGENT_SENDER.to_string(),
        is_root: true,
        outbox_project: None,
    };
    let bots = vec![bot("b1", "OpsBot"), bot("b2", "DevBot")];
    let sessions = vec![
        mock_session(worker_awake, &worker_cwd, SessionStatus::Active, false),
        mock_session(worker_exited, &worker_cwd, SessionStatus::Exited(0), false),
    ];
    let live_ptys = HashSet::from([worker_awake]);
    let two_bridges = vec![
        bridge(worker_awake, "b1", "OpsBot"),
        bridge(worker_exited, "b2", "DevBot"),
    ];
    let two_state = TransferAuthState {
        bots: &bots,
        bridges: &two_bridges,
        sessions: &sessions,
        live_pty_ids: &live_ptys,
    };

    assert!(authorize_detach(
        &root,
        Some(&worker_resolved),
        &two_state,
        &no_holder,
        &detach_req(Some("proj-a:room-1-dev/worker"), None, None, None),
    )
    .unwrap_err()
    .contains("Multiple active Telegram bridges"));

    let filtered = authorize_detach(
        &root,
        Some(&worker_resolved),
        &two_state,
        &no_holder,
        &detach_req(Some("proj-a:room-1-dev/worker"), Some("b2"), None, None),
    )
    .unwrap();
    assert_eq!(
        (filtered.bot_id.as_str(), filtered.source_session_id),
        ("b2", worker_exited)
    );

    let lookup_awake = |id: Uuid| {
        (id == worker_awake).then(|| HolderSnapshot {
            working_directory: worker_cwd.clone(),
            is_root_agent: false,
            status: SessionStatus::Active,
            has_pty: true,
        })
    };
    let by_bot = authorize_detach(
        &root,
        None,
        &two_state,
        &lookup_awake,
        &detach_req(None, Some("b1"), None, None),
    )
    .unwrap();
    assert_eq!(by_bot.source_label, "proj-a:room-1-dev/worker");
    assert_eq!(by_bot.notify_session_id, Some(worker_awake));

    let by_bot_missing = authorize_detach(
        &root,
        None,
        &two_state,
        &no_holder,
        &detach_req(None, Some("b1"), None, None),
    )
    .unwrap();
    assert_eq!(by_bot_missing.source_label, worker_awake.to_string());
    assert_eq!(by_bot_missing.notify_session_id, None);

    let bare_err = authorize_detach(
        &root,
        None,
        &two_state,
        &no_holder,
        &detach_req(None, None, None, None),
    )
    .unwrap_err();
    assert!(bare_err.contains("OpsBot") && bare_err.contains("--from"));
}
