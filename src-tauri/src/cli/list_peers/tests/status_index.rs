use super::*;

#[test]
fn no_session_yields_none() {
    let idx: HashMap<String, Vec<CandidateSession>> = HashMap::new();
    let ps = compute_peer_status(r"C:\does\not\exist", None, &idx);
    assert!(!ps.working);
    assert_eq!(ps.session_status, "none");
    assert_eq!(ps.status_legacy, "unknown");
    assert!(ps.session_id.is_none());
    assert!(!ps.waiting_for_input);
    assert!(ps.exit_code.is_none());
}

#[test]
fn running_session_is_working() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Running, false)],
    );
    let ps = compute_peer_status("C:/X", None, &idx);
    assert!(ps.working);
    assert_eq!(ps.session_status, "running");
    assert_eq!(ps.status_legacy, "active");
    assert!(ps.session_id.is_some());
}

#[test]
fn active_session_is_working() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Active, false)],
    );
    let ps = compute_peer_status(r"C:\X", None, &idx);
    assert!(ps.working);
    assert_eq!(ps.session_status, "active");
    assert_eq!(ps.status_legacy, "active");
}

#[test]
fn idle_session_is_not_working() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Idle, false)],
    );
    let ps = compute_peer_status("C:/X", None, &idx);
    assert!(!ps.working);
    assert_eq!(ps.session_status, "idle");
    assert_eq!(ps.status_legacy, "unknown");
}

#[test]
fn waiting_overrides_running() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Running, true)],
    );
    let ps = compute_peer_status("C:/X", None, &idx);
    assert!(!ps.working);
    assert_eq!(ps.session_status, "waiting");
    assert!(ps.waiting_for_input);
}

#[test]
fn exited_session_carries_exit_code() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Exited(42), false)],
    );
    let ps = compute_peer_status("C:/X", None, &idx);
    assert_eq!(ps.session_status, "exited");
    assert_eq!(ps.exit_code, Some(42));
    assert!(!ps.working);
}

#[test]
fn priority_picks_active_over_idle_at_same_cwd() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![
            cand("any", SessionStatus::Idle, false),
            cand("any", SessionStatus::Active, false),
        ],
    );
    let ps = compute_peer_status("C:/X", None, &idx);
    assert_eq!(ps.session_status, "active");
    assert!(ps.working);
}

#[test]
fn extended_length_prefix_normalizes() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("any", SessionStatus::Running, false)],
    );
    let ps = compute_peer_status(r"\\?\C:\X", None, &idx);
    assert_eq!(ps.session_status, "running");
}

// ── compute_peer_status with WG name filter (expected_name=Some) ─

#[test]
fn wg_name_filter_matches_only_named_session() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![
            cand("wg-20/dev", SessionStatus::Active, false),
            cand("[temp]-foo", SessionStatus::Active, false),
            cand("other-name", SessionStatus::Running, true),
        ],
    );
    let ps = compute_peer_status("C:/X", Some("wg-20/dev"), &idx);
    assert_eq!(ps.session_status, "active");
    assert!(ps.working);
    assert!(!ps.waiting_for_input);
}

#[test]
fn wg_name_filter_returns_none_when_no_name_match() {
    let mut idx = HashMap::new();
    idx.insert(
        "c:/x".to_string(),
        vec![cand("other-name", SessionStatus::Active, false)],
    );
    let ps = compute_peer_status("C:/X", Some("wg-20/dev"), &idx);
    assert_eq!(ps.session_status, "none");
    assert!(!ps.working);
}

// ── build_session_index_from filter tests ────────────────────────

#[test]
fn build_index_skips_temp_sessions() {
    let rows = vec![ps_row(
        "[temp]-dispatch",
        r"C:\X",
        Some(SessionStatus::Active),
        true,
    )];
    let idx = build_session_index_from(&rows);
    assert!(idx.is_empty(), "temp-prefixed sessions must be skipped");
}

#[test]
fn build_index_skips_rows_without_id() {
    let rows = vec![ps_row(
        "wg-20/dev",
        r"C:\X",
        Some(SessionStatus::Active),
        false,
    )];
    let idx = build_session_index_from(&rows);
    assert!(idx.is_empty(), "rows without id must be skipped");
}

#[test]
fn build_index_skips_rows_without_status() {
    let rows = vec![ps_row("wg-20/dev", r"C:\X", None, true)];
    let idx = build_session_index_from(&rows);
    assert!(idx.is_empty(), "rows without status must be skipped");
}

#[test]
fn build_index_normalizes_cwd_with_extended_prefix() {
    let rows = vec![ps_row(
        "wg-20/dev",
        r"\\?\C:\X",
        Some(SessionStatus::Active),
        true,
    )];
    let idx = build_session_index_from(&rows);
    assert!(idx.contains_key("c:/x"));
}

#[test]
fn build_index_groups_multiple_rows_at_same_cwd() {
    let rows = vec![
        ps_row("wg-20/dev", r"C:\X", Some(SessionStatus::Active), true),
        ps_row("other", r"C:/X", Some(SessionStatus::Idle), true),
    ];
    let idx = build_session_index_from(&rows);
    let bucket = idx.get("c:/x").expect("entries grouped under c:/x");
    assert_eq!(bucket.len(), 2);
}

#[test]
fn exited_session_with_stale_waiting_flag_reports_exited_and_exit_code() {
    for code in [0, 42, -1] {
        let mut idx = HashMap::new();
        idx.insert(
            "c:/x".to_string(),
            vec![cand("any", SessionStatus::Exited(code), true)],
        );
        let ps = compute_peer_status("C:/X", None, &idx);
        assert_eq!(ps.session_status, "exited");
        assert_eq!(ps.status_legacy, "unknown");
        assert!(!ps.working);
        assert!(!ps.waiting_for_input);
        assert_eq!(ps.exit_code, Some(code));

        let peer = peer_with_status("proj:room-1-dev/rust", &ps);
        let full = serde_json::to_value(&peer).expect("serialize full peer");
        assert_eq!(full["sessionStatus"], "exited");
        assert_eq!(full["working"], false);
        assert_eq!(full["waitingForInput"], false);
        assert_eq!(full["status"], "unknown");
        assert_eq!(full["exitCode"], code);

        let lean = serde_json::to_value(LeanPeerInfo::from(&peer)).expect("serialize lean peer");
        assert_eq!(lean["sessionStatus"], "exited");
        assert_eq!(lean["working"], false);
        assert_eq!(lean["waitingForInput"], false);
        assert!(lean.get("exitCode").is_none());
    }
}

#[test]
fn exited_session_with_stale_waiting_and_blocked_menu_suppresses_both() {
    let mut row = ps_row(
        "room-1-dev-team/dev-rust",
        r"C:\work",
        Some(SessionStatus::Exited(0)),
        true,
    );
    row.waiting_for_input = Some(true);
    row.communication = Some(SessionCommunication {
        kind: SessionCommunicationKind::BlockedMenu,
        visible: true,
        updated_at: "2026-08-31T00:00:00Z".to_string(),
        message: Some(BLOCKED_MENU_MESSAGE.to_string()),
    });
    let index = build_session_index_from(&[row]);
    let ps = compute_peer_status(r"C:\work", Some("room-1-dev-team/dev-rust"), &index);
    assert_eq!(ps.session_status, "exited");
    assert_eq!(ps.exit_code, Some(0));
    assert!(!ps.working);
    assert!(!ps.waiting_for_input);
    assert!(!ps.blocked_menu);
    assert_eq!(ps.blocked_menu_message, None);

    let peer = peer_with_status("proj:room-1-dev-team/dev-rust", &ps);
    let full = serde_json::to_value(&peer).expect("serialize full peer");
    assert!(full.get("blockedMenu").is_none());
    assert!(full.get("blockedMenuMessage").is_none());
    let lean = serde_json::to_value(LeanPeerInfo::from(&peer)).expect("serialize lean peer");
    assert!(lean.get("blockedMenu").is_none());
    assert!(lean.get("blockedMenuMessage").is_none());
}

#[test]
fn live_session_beats_exited_with_stale_waiting_in_either_order() {
    let name = "room-1-dev-team/dev-rust";
    let make = |id: &str, status: SessionStatus, waiting: bool| {
        let mut c = cand(name, status, waiting);
        c.id = id.to_string();
        c
    };
    let cases = [
        (SessionStatus::Active, false, "active", true, false),
        (SessionStatus::Running, false, "running", true, false),
        (SessionStatus::Idle, false, "idle", false, false),
        (SessionStatus::Running, true, "waiting", false, true),
    ];

    for (status, waiting, expected_status, expected_working, expected_waiting) in cases {
        for expected_name in [None, Some(name)] {
            let orders = [
                vec![
                    make(OTHER_SESSION_ID, SessionStatus::Exited(0), true),
                    make(CHOSEN_SESSION_ID, status.clone(), waiting),
                ],
                vec![
                    make(CHOSEN_SESSION_ID, status.clone(), waiting),
                    make(OTHER_SESSION_ID, SessionStatus::Exited(0), true),
                ],
            ];
            for rows in orders {
                let mut idx = HashMap::new();
                idx.insert("c:/x".to_string(), rows);
                let ps = compute_peer_status("C:/X", expected_name, &idx);
                assert_eq!(ps.session_id.as_deref(), Some(CHOSEN_SESSION_ID));
                assert_eq!(ps.session_status, expected_status);
                assert_eq!(ps.working, expected_working);
                assert_eq!(ps.waiting_for_input, expected_waiting);
                assert_eq!(ps.exit_code, None);
            }
        }
    }

    let exited_pairs = [
        (
            vec![
                make(OTHER_SESSION_ID, SessionStatus::Exited(0), true),
                make(CHOSEN_SESSION_ID, SessionStatus::Exited(7), false),
            ],
            7,
        ),
        (
            vec![
                make(CHOSEN_SESSION_ID, SessionStatus::Exited(7), false),
                make(OTHER_SESSION_ID, SessionStatus::Exited(0), true),
            ],
            0,
        ),
    ];
    for (rows, expected_code) in exited_pairs {
        let mut idx = HashMap::new();
        idx.insert("c:/x".to_string(), rows);
        let ps = compute_peer_status("C:/X", Some(name), &idx);
        assert_eq!(ps.session_status, "exited");
        assert!(!ps.working);
        assert!(!ps.waiting_for_input);
        assert_eq!(ps.exit_code, Some(expected_code));
    }
}

#[test]
fn live_waiting_sessions_still_report_waiting() {
    for status in [
        SessionStatus::Active,
        SessionStatus::Running,
        SessionStatus::Idle,
    ] {
        let mut idx = HashMap::new();
        idx.insert("c:/x".to_string(), vec![cand("any", status, true)]);
        let ps = compute_peer_status("C:/X", None, &idx);
        assert_eq!(ps.session_status, "waiting");
        assert_eq!(ps.status_legacy, "unknown");
        assert!(!ps.working);
        assert!(ps.waiting_for_input);
        assert_eq!(ps.exit_code, None);
    }
}

#[test]
fn persisted_sessions_json_exited_with_stale_waiting_flag_reports_exited() {
    let raw = serde_json::json!([{
        "name": "room-1-dev-team/dev-rust",
        "shell": "codex",
        "shellArgs": [],
        "workingDirectory": r"C:\work\__agent_dev-rust",
        "id": CHOSEN_SESSION_ID,
        "status": { "exited": 0 },
        "waitingForInput": true
    }]);
    let json = serde_json::to_string(&raw).expect("serialize persisted sessions");
    let rows: Vec<PersistedSession> =
        serde_json::from_str(&json).expect("deserialize persisted sessions");
    assert_eq!(rows.len(), 1);
    let idx = build_session_index_from(&rows);
    let ps = compute_peer_status(
        r"C:\work\__agent_dev-rust",
        Some("room-1-dev-team/dev-rust"),
        &idx,
    );
    assert_eq!(ps.session_status, "exited");
    assert_eq!(ps.status_legacy, "unknown");
    assert!(!ps.working);
    assert!(!ps.waiting_for_input);
    assert_eq!(ps.exit_code, Some(0));
    assert_eq!(ps.session_id.as_deref(), Some(CHOSEN_SESSION_ID));
}

#[test]
fn list_peers_and_lean_help_document_waiting_for_input_false_when_exited() {
    use clap::CommandFactory;
    let cmd = crate::cli::Cli::command();
    for subcommand in ["list-peers", "list-peers-lean"] {
        let sub = cmd
            .get_subcommands()
            .find(|c| c.get_name() == subcommand)
            .unwrap_or_else(|| panic!("{subcommand} subcommand missing"));
        let after = sub
            .get_after_help()
            .unwrap_or_else(|| panic!("{subcommand} after_help missing"))
            .to_string();
        let start = after
            .find("waitingForInput")
            .unwrap_or_else(|| panic!("{subcommand}: missing waitingForInput"));
        let tail = &after[start..];
        let end = tail
            .find("blockedMenu")
            .unwrap_or_else(|| panic!("{subcommand}: missing blockedMenu"));
        let entry = &tail[..end];
        assert!(
            entry.contains("matched live session"),
            "{subcommand}: waitingForInput help must mention live session: {entry}"
        );
        assert!(
            entry.contains("false when exited"),
            "{subcommand}: waitingForInput help must mention false when exited: {entry}"
        );
    }
}

// ── §6 / §12 list-peers-lean ──────────────────────────────
