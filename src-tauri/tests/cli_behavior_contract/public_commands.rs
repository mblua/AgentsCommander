use super::{
    assert_no_stdout_on_error, assert_success_json_array, assert_success_json_object,
    config_dir_for_bin, copy_binary_as, copy_binary_into, create_send_fixture, run, write_settings,
    Tmp, LEAK_PROBE_TOKEN, VALID_TOKEN,
};
use std::path::Path;

#[test]
fn root_help_lists_public_subcommands() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    let (code, stdout, stderr) = run(bin, &["--help"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        stderr.trim().is_empty(),
        "help should not initialize logging: {stderr}"
    );
    for command in [
        "send",
        "list-peers",
        "list-peers-lean",
        "terminal-snapshot",
        "list-sessions",
        "agency-templates",
        "create-agent",
        "create-agent-matrix",
        "close-session",
        "raise-hand",
        "task-set-title",
        "task-append-body",
        "open-project",
        "new-project",
        "telegram-send-image",
        "telegram-send-message",
        // `room` is the canonical subcommand; `workgroup` remains an
        // accepted deprecated alias, and D9 hides an alias from help on purpose,
        // so root help must list `room` and must NOT list `workgroup`.
        "room",
        "team",
        "harness",
    ] {
        assert!(
            stdout.contains(command),
            "root help missing {command}:\n{stdout}"
        );
    }
    // Commit `d20f5ea` hid these internal verbs from `--help` via `hide = true`.
    // They must NOT appear in root help. (test-debt fix: the expected list
    // above still required them after it landed, leaving this test red on main.)
    for hidden in ["role-experiment", "test-reset", "window-info"] {
        assert!(
            !stdout.contains(hidden),
            "root help must not list hidden verb {hidden}:\n{stdout}"
        );
    }
}

#[test]
fn unknown_root_subcommand_exits_one_with_usage() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    let (code, stdout, stderr) = run(bin, &["definitely-not-a-command"]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(stderr.contains("unrecognized subcommand") || stderr.contains("Usage:"));
}

type HelpCase = (&'static [&'static str], &'static [&'static str]);

fn public_subcommand_help_cases() -> Vec<HelpCase> {
    let mut cases = public_subcommand_help_cases_head().to_vec();
    cases.extend_from_slice(public_subcommand_help_cases_tail());
    cases
}

fn public_subcommand_help_cases_head() -> &'static [HelpCase] {
    &[
        (
            &["send", "--help"],
            &["DELIVERY MODES", "--token", "--to", "--send", "--mode"],
        ),
        (
            &["list-peers", "--help"],
            &["OUTPUT", "--token", "--root", "--peer"],
        ),
        (
            &["list-peers-lean", "--help"],
            &["lean", "--token", "--root"],
        ),
        (
            &["terminal-snapshot", "--help"],
            &[
                "--token",
                "--root",
                "--to",
                "--format",
                "--output",
                "--timeout",
                "--snapshot-targets",
            ],
        ),
        (
            &["list-sessions", "--help"],
            &["OUTPUT", "--status", "raisedHand"],
        ),
        (
            &["agency-templates", "--help"],
            &["update", "list", "status"],
        ),
        (
            &["agency-templates", "update", "--help"],
            &["--repo", "--ref"],
        ),
        (
            &["agency-templates", "list", "--help"],
            &["--json", "--pretty"],
        ),
        (
            &["agency-templates", "status", "--help"],
            &["--json", "--pretty"],
        ),
        (
            &["create-agent", "--help"],
            &["--project", "--name", "--description"],
        ),
        (
            &["create-agent-matrix", "--help"],
            &["--project", "--name", "--description"],
        ),
        (
            &["role-experiment", "--help"],
            &[
                "init", "list", "show", "variant", "validate", "run", "report",
            ],
        ),
        (
            &["role-experiment", "init", "--help"],
            &["--project", "--source-agent"],
        ),
    ]
}

fn public_subcommand_help_cases_tail() -> &'static [HelpCase] {
    &[
        (&["role-experiment", "list", "--help"], &["--project"]),
        (&["role-experiment", "show", "--help"], &["--experiment"]),
        (&["role-experiment", "variant", "--help"], &["set", "diff"]),
        (
            &["role-experiment", "variant", "set", "--help"],
            &["--experiment", "--role-file"],
        ),
        (
            &["role-experiment", "variant", "diff", "--help"],
            &["--experiment", "--against"],
        ),
        (
            &["role-experiment", "validate", "--help"],
            &["--experiment"],
        ),
        (&["role-experiment", "run", "--help"], &["--experiment"]),
        (&["role-experiment", "report", "--help"], &["--experiment"]),
        (
            &["close-session", "--help"],
            &["--token", "--root", "--target"],
        ),
        (&["raise-hand", "--help"], &["--token", "--root", "OUTPUT"]),
        (
            &["task-set-title", "--help"],
            &["--token", "--root", "--title"],
        ),
        (
            &["task-append-body", "--help"],
            &["--token", "--root", "--text"],
        ),
        (&["open-project", "--help"], &["PATH"]),
        (&["new-project", "--help"], &["PATH"]),
        (&["telegram-send-image", "--help"], &["--path", "--caption"]),
        (
            &["telegram-send-message", "--help"],
            &["--text", "--bot-id", "--bot-label"],
        ),
        (&["room", "--help"], &["list", "activity", "add", "remove"]),
        (&["room", "list", "--help"], &["--project"]),
        (&["room", "activity", "--help"], &["--project"]),
        (
            &["room", "add", "--help"],
            &["--project", "--team", "--title"],
        ),
        (&["room", "remove", "--help"], &["--project", "--room"]),
        // The deprecated spelling still reaches the same help, and help renders
        // the CANONICAL name for it (section 5.8 fact 4).
        (
            &["workgroup", "--help"],
            &["list", "activity", "add", "remove"],
        ),
        (&["workgroup", "activity", "--help"], &["--project"]),
        (&["workgroup", "remove", "--help"], &["--project", "--room"]),
        (
            &["team", "--help"],
            &["create", "list", "add-member", "remove-member"],
        ),
        (
            &["team", "create", "--help"],
            &["--project", "--team", "--coordinator"],
        ),
        (&["team", "list", "--help"], &["--project"]),
        (
            &["team", "add-member", "--help"],
            &["--project", "--room", "--agent"],
        ),
        (
            &["team", "remove-member", "--help"],
            &["--project", "--room", "--agent"],
        ),
        (&["harness", "--help"], &["--dry-run", "--raw-command"]),
        (&["test-reset", "--help"], &["--confirm-testeable"]),
        (&["window-info", "--help"], &["Usage:"]),
    ]
}

#[test]
fn public_subcommand_help_contracts() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    let cases: &[(&[&str], &[&str])] = &public_subcommand_help_cases();

    for (args, markers) in cases {
        let (code, stdout, stderr) = run(bin, args);
        assert_eq!(
            code,
            Some(0),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert!(
            stderr.trim().is_empty(),
            "help should not log for {args:?}: {stderr}"
        );
        assert!(
            stdout.contains("Usage:") || stdout.contains("Commands:"),
            "help missing usage/commands for {args:?}:\n{stdout}"
        );
        assert!(!stdout.to_ascii_lowercase().contains("panic"));
        for marker in *markers {
            assert!(
                stdout.contains(marker),
                "help {args:?} missing {marker}:\n{stdout}"
            );
        }
    }
}

#[test]
fn token_gated_commands_missing_token_contracts() {
    let tmp = Tmp::new("cli-missing-token");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("root");
    std::fs::create_dir_all(&root).expect("root");
    let root_s = root.to_string_lossy().to_string();
    let cases: &[&[&str]] = &[
        &[
            "send",
            "--to",
            "Project:wg-1/dev",
            "--root",
            &root_s,
            "--command",
            "clear",
        ],
        &["list-peers", "--root", &root_s],
        &["list-peers-lean", "--root", &root_s],
        &["raise-hand", "--root", &root_s],
        &[
            "close-session",
            "--root",
            &root_s,
            "--target",
            "Project:wg-1/dev",
        ],
        &["task-set-title", "--root", &root_s, "--title", "Title"],
        &["task-append-body", "--root", &root_s, "--text", "Body"],
    ];

    for args in cases {
        let (code, stdout, stderr) = run(&bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(
            stderr.contains("--token") || stderr.contains("AGENTSCOMMANDER_TOKEN"),
            "missing token stderr for {args:?}: {stderr}"
        );
    }
}

#[test]
fn token_gated_commands_invalid_token_redaction_contracts() {
    let tmp = Tmp::new("cli-invalid-token");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("root");
    std::fs::create_dir_all(&root).expect("root");
    let root_s = root.to_string_lossy().to_string();
    let cases: &[&[&str]] = &[
        &[
            "send",
            "--token",
            LEAK_PROBE_TOKEN,
            "--to",
            "Project:wg-1/dev",
            "--root",
            &root_s,
            "--command",
            "clear",
        ],
        &["list-peers", "--token", LEAK_PROBE_TOKEN, "--root", &root_s],
        &[
            "list-peers-lean",
            "--token",
            LEAK_PROBE_TOKEN,
            "--root",
            &root_s,
        ],
        &[
            "close-session",
            "--token",
            LEAK_PROBE_TOKEN,
            "--root",
            &root_s,
            "--target",
            "Project:wg-1/dev",
        ],
        &["raise-hand", "--token", LEAK_PROBE_TOKEN, "--root", &root_s],
        &[
            "task-set-title",
            "--token",
            LEAK_PROBE_TOKEN,
            "--root",
            &root_s,
            "--title",
            "Title",
        ],
        &[
            "task-append-body",
            "--token",
            LEAK_PROBE_TOKEN,
            "--root",
            &root_s,
            "--text",
            "Body",
        ],
    ];

    for args in cases {
        let (code, stdout, stderr) = run(&bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(
            stderr.contains("invalid token supplied"),
            "stderr: {stderr}"
        );
        assert!(
            !stderr.contains(LEAK_PROBE_TOKEN),
            "token leaked in stderr: {stderr}"
        );
        assert!(
            !stderr.contains("leakprobe-487"),
            "probe leaked in stderr: {stderr}"
        );
    }
}

#[test]
fn token_gated_commands_missing_root_contracts() {
    let tmp = Tmp::new("cli-missing-root");
    let bin = copy_binary_into(tmp.path());
    let cases: &[&[&str]] = &[
        &["list-peers", "--token", VALID_TOKEN],
        &["list-peers-lean", "--token", VALID_TOKEN],
        &["raise-hand", "--token", VALID_TOKEN],
        &[
            "close-session",
            "--token",
            VALID_TOKEN,
            "--target",
            "Project:wg-1/dev",
        ],
        &["task-set-title", "--token", VALID_TOKEN, "--title", "Title"],
        &["task-append-body", "--token", VALID_TOKEN, "--text", "Body"],
    ];
    for args in cases {
        let (code, stdout, stderr) = run(&bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(stderr.contains("--root"), "stderr: {stderr}");
    }
}

#[test]
fn read_only_json_commands_missing_config_contracts() {
    let tmp = Tmp::new("cli-json-missing-config");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("empty-root");
    std::fs::create_dir_all(&root).expect("root");
    let root_s = root.to_string_lossy().to_string();

    let (code, stdout, stderr) = run(&bin, &["list-sessions"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(assert_success_json_array(&stdout), serde_json::json!([]));

    let (code, stdout, stderr) = run(&bin, &["agency-templates", "list", "--json"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(assert_success_json_array(&stdout), serde_json::json!([]));

    let (code, stdout, stderr) = run(&bin, &["agency-templates", "status", "--json"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    let status = assert_success_json_object(&stdout);
    assert_eq!(status["available"], false);
    assert!(
        status.get("reason").is_some(),
        "status should include reason: {status}"
    );

    for args in [
        vec!["list-peers", "--token", VALID_TOKEN, "--root", &root_s],
        vec!["list-peers-lean", "--token", VALID_TOKEN, "--root", &root_s],
    ] {
        let (code, stdout, stderr) = run(&bin, &args);
        assert_eq!(
            code,
            Some(0),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_success_json_array(&stdout);
    }
}

/// `RaisedHand` contract with negative cases; a later change flipped the exited row:
/// a coordinator row with `{"exited":0}` + visible raise-hand is EXACTLY the
/// dormant-restored shape (every real-exit path clears communication in
/// `mark_exited`, so it can only be produced by the restore) and now
/// reports `raisedHand: true`.
#[test]
fn list_sessions_outputs_raised_hand_boolean_with_negative_cases() {
    let tmp = Tmp::new("cli-list-sessions-raised-hand");
    let bin = copy_binary_into(tmp.path());
    let config_dir = config_dir_for_bin(&bin);
    std::fs::create_dir_all(&config_dir).expect("config dir");

    let sessions = raised_hand_sessions_fixture();
    std::fs::write(
        config_dir.join("sessions.json"),
        serde_json::to_string_pretty(&sessions).expect("sessions json"),
    )
    .expect("write sessions");

    let (code, stdout, stderr) = run(&bin, &["list-sessions"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    let rows = assert_success_json_array(&stdout);
    assert_eq!(rows.as_array().unwrap().len(), 5);
    assert_eq!(rows[0]["raisedHand"], true);
    assert_eq!(rows[1]["raisedHand"], false);
    assert_eq!(rows[2]["raisedHand"], false);
    assert_eq!(rows[3]["raisedHand"], false);
    assert_eq!(rows[4]["raisedHand"], true);
    assert!(rows
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["raisedHand"].is_boolean()));

    let (code, stdout, stderr) = run(&bin, &["list-sessions", "--status", "running"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    let running = assert_success_json_array(&stdout);
    assert_eq!(running.as_array().unwrap().len(), 4);
    assert!(running
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["status"] == "running" && row.get("raisedHand").is_some()));
}

fn raised_hand_sessions_fixture() -> serde_json::Value {
    let visible_raise_hand = serde_json::json!({
        "kind": "raiseHand",
        "visible": true,
        "updatedAt": "2026-06-30T11:00:00+00:00"
    });
    let hidden_raise_hand = serde_json::json!({
        "kind": "raiseHand",
        "visible": false,
        "updatedAt": "2026-06-30T11:00:00+00:00"
    });
    serde_json::json!([
        {
            "name": "tech-lead",
            "shell": "codex",
            "shellArgs": [],
            "workingDirectory": "C:/proj/.ac/wg-1-dev-team/__agent_tech-lead",
            "isCoordinator": true,
            "id": "11111111-1111-1111-1111-111111111111",
            "status": "running",
            "waitingForInput": true,
            "communication": visible_raise_hand,
            "createdAt": "2026-06-30T10:00:00+00:00"
        },
        {
            "name": "coord-missing-communication",
            "shell": "codex",
            "shellArgs": [],
            "workingDirectory": "C:/proj/.ac/wg-1-dev-team/__agent_architect",
            "isCoordinator": true,
            "id": "22222222-2222-2222-2222-222222222222",
            "status": "running",
            "waitingForInput": false,
            "createdAt": "2026-06-30T10:05:00+00:00"
        },
        {
            "name": "coord-hidden-communication",
            "shell": "codex",
            "shellArgs": [],
            "workingDirectory": "C:/proj/.ac/wg-1-dev-team/__agent_planner",
            "isCoordinator": true,
            "id": "33333333-3333-3333-3333-333333333333",
            "status": "running",
            "waitingForInput": false,
            "communication": hidden_raise_hand,
            "createdAt": "2026-06-30T10:10:00+00:00"
        },
        {
            "name": "dev-rust",
            "shell": "codex",
            "shellArgs": [],
            "workingDirectory": "C:/proj/.ac/wg-1-dev-team/__agent_dev-rust",
            "isCoordinator": false,
            "id": "44444444-4444-4444-4444-444444444444",
            "status": "running",
            "waitingForInput": false,
            "communication": visible_raise_hand,
            "createdAt": "2026-06-30T10:15:00+00:00"
        },
        {
            "name": "coord-dormant-restored-hand",
            "shell": "codex",
            "shellArgs": [],
            "workingDirectory": "C:/proj/.ac/wg-1-dev-team/__agent_old-tech-lead",
            "isCoordinator": true,
            "id": "55555555-5555-5555-5555-555555555555",
            "status": { "exited": 0 },
            "waitingForInput": false,
            "communication": visible_raise_hand,
            "createdAt": "2026-06-30T10:20:00+00:00"
        }
    ])
}

#[test]
fn simple_bad_path_contracts() {
    let tmp = Tmp::new("cli-bad-paths");
    let bin = copy_binary_into(tmp.path());
    let config_dir = config_dir_for_bin(&bin);
    let sentinel = config_dir.join("sentinel.txt");
    std::fs::create_dir_all(&config_dir).expect("config dir");
    std::fs::write(&sentinel, "keep").expect("sentinel");

    let missing_project = tmp.path().join("MissingProject");
    let missing_project_s = missing_project.to_string_lossy().to_string();
    let (code, stdout, stderr) = run(&bin, &["open-project", &missing_project_s]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(stderr.contains("Error:"));
    assert!(sentinel.is_file(), "config sentinel should remain");
    assert!(
        !config_dir.join("project-refresh-requests").exists(),
        "bad open-project must not write refresh requests"
    );

    let missing_image = tmp.path().join("missing.png");
    let missing_image_s = missing_image.to_string_lossy().to_string();
    let (code, stdout, stderr) = run(&bin, &["telegram-send-image", "--path", &missing_image_s]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(
        stderr.contains("No Telegram bots are configured"),
        "stderr: {stderr}"
    );

    let send_tmp = Tmp::new("cli-send-bad-path");
    let send_bin = copy_binary_into(send_tmp.path());
    let send_config = config_dir_for_bin(&send_bin);
    let send_local_dir = format!(
        ".{}",
        send_bin
            .file_stem()
            .expect("send bin stem")
            .to_string_lossy()
    );
    let (project, sender) = create_send_fixture(send_tmp.path(), &send_bin, &send_config);
    let sender_s = sender.to_string_lossy().to_string();
    let peer = "ProjectAlpha:room-1-dev-team/dev-rust";
    let (code, stdout, stderr) = run(
        &send_bin,
        &[
            "send",
            "--token",
            VALID_TOKEN,
            "--root",
            &sender_s,
            "--to",
            peer,
            "--send",
            "path/with/separator.md",
        ],
    );
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(
        stderr.contains("filename") || stderr.contains("separator") || stderr.contains("traversal"),
        "stderr: {stderr}"
    );
    assert!(
        !sender.join(&send_local_dir).join("outbox").exists(),
        "send filename refusal must not create sender outbox"
    );
    assert!(
        !send_config.join("outbox").exists() && !send_config.join("app-outbox-path.txt").exists(),
        "send filename refusal must not create app outbox artifacts"
    );
    assert!(
        !project
            .join(".ac")
            .join("room-1-dev-team")
            .join("__agent_dev-rust")
            .join(&send_local_dir)
            .join("outbox")
            .exists(),
        "send filename refusal must not create peer outbox"
    );
}

#[test]
fn missing_required_args_contracts() {
    let tmp = Tmp::new("cli-missing-required");
    let bin = copy_binary_into(tmp.path());
    let cases: &[&[&str]] = &[
        &["create-agent"],
        &["create-agent-matrix"],
        &["new-project"],
        &["open-project"],
        &["role-experiment"],
        &["workgroup", "list"],
        &["workgroup", "add", "--project", "ProjectAlpha"],
        &[
            "team",
            "create",
            "--project",
            "ProjectAlpha",
            "--team",
            "Dev Team",
        ],
        &[
            "team",
            "add-member",
            "--project",
            "ProjectAlpha",
            "--workgroup",
            "wg-1-dev-team",
        ],
        &["harness"],
        &["telegram-send-image"],
        &["telegram-send-message"],
    ];

    for args in cases {
        let (code, stdout, stderr) = run(&bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(
            stderr.contains("Usage:") || stderr.contains("required") || stderr.contains("command"),
            "stderr for {args:?}: {stderr}"
        );
    }
}

#[test]
fn list_sessions_invalid_status_contract() {
    let tmp = Tmp::new("cli-list-sessions-invalid");
    let bin = copy_binary_into(tmp.path());
    let (code, stdout, stderr) = run(&bin, &["list-sessions", "--status", "bogus"]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(stderr.contains("valid statuses") || stderr.contains("running"));
}

#[test]
fn telegram_send_image_empty_and_missing_config_contracts() {
    let tmp = Tmp::new("cli-telegram-contracts");
    let bin = copy_binary_into(tmp.path());
    let (code, stdout, stderr) = run(&bin, &["telegram-send-image", "--path", "   "]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(stderr.contains("--path must not be empty"));

    let image = tmp.path().join("image.png");
    std::fs::write(&image, b"not really png").expect("write image");
    let image_s = image.to_string_lossy().to_string();
    let (code, stdout, stderr) = run(&bin, &["telegram-send-image", "--path", &image_s]);
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(stderr.contains("No Telegram bots are configured"));
}

#[test]
fn window_info_no_gui_contract() {
    let tmp = Tmp::new("cli-window-info");
    let bin = copy_binary_as(tmp.path(), "agentscommander_testeable.exe");
    let (code, stdout, stderr) = run(&bin, &["window-info"]);
    #[cfg(target_os = "windows")]
    {
        assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
        let json = assert_success_json_object(&stdout);
        assert_eq!(json["ok"], true);
        assert_eq!(json["supported"], true);
        assert!(
            json["windows"].is_array(),
            "windows should be array: {json}"
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
        let json = assert_success_json_object(&stdout);
        assert_eq!(json["supported"], false);
        assert_eq!(json["error"], "window_info_unsupported_on_platform");
    }
}

/// `list-sessions` argv cases frozen in `fixtures/list-sessions/p01.json`.
const LIST_SESSIONS_P01_CASES: [(&str, &[&str]); 5] = [
    ("full", &["list-sessions"]),
    ("full", &["list-sessions", "--status", "RUNNING"]),
    ("full", &["list-sessions", "--status", "exited"]),
    ("full", &["list-sessions", "--status", "bogus"]),
    ("empty", &["list-sessions"]),
];

/// Seeded `sessions.json` bytes: raised-hand rows plus every status, an
/// escaped name, a row without id and a trailing duplicate of the first row.
fn list_sessions_p01_input(name: &str) -> Vec<u8> {
    if name == "empty" {
        return b"[]".to_vec();
    }
    let mut rows = raised_hand_sessions_fixture().as_array().unwrap().clone();
    let first = rows[0].clone();
    for (digit, status) in [("6", "active"), ("7", "idle"), ("8", ""), ("9", "")] {
        let mut row = rows[1].clone();
        row["id"] = serde_json::json!(format!(
            "{0}{0}{0}{0}{0}{0}{0}{0}-0000-0000-0000-00000000000{0}",
            digit
        ));
        row["name"] = serde_json::json!(format!("p01-{digit}"));
        row["status"] = serde_json::json!(status);
        rows.push(row);
    }
    rows[5]["name"] = serde_json::json!("tab\there \"quoted\"");
    rows[7]["status"] = serde_json::json!({ "exited": -7 });
    let last = rows[8].as_object_mut().unwrap();
    for key in ["status", "waitingForInput", "createdAt"] {
        last.remove(key);
    }
    let mut no_id = rows[1].clone();
    no_id.as_object_mut().unwrap().remove("id");
    no_id["name"] = serde_json::json!("p01-no-id");
    rows.extend([no_id, first]);
    serde_json::to_vec_pretty(&rows).expect("sessions json")
}

/// Runs one case on a fresh binary copy and profile; stdout stays raw bytes.
fn run_list_sessions_p01(input: &[u8], args: &[&str]) -> (Option<i32>, Vec<u8>, String) {
    let tmp = Tmp::new("cli-list-sessions-p01");
    let bin = copy_binary_into(tmp.path());
    let config_dir = config_dir_for_bin(&bin);
    std::fs::create_dir_all(&config_dir).expect("config dir");
    std::fs::write(config_dir.join("sessions.json"), input).expect("write sessions");
    let mut command = super::command_for_binary(&bin);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = {
        let _guard = super::spawn_lock();
        command.spawn().expect("spawn")
    };
    let out = child.wait_with_output().expect("collect output");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), out.stdout, stderr)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Asserts the LF, exited-stderr and rc-1 stderr edges of one p01 case.
fn p01_edges(stdout: &[u8], expected: &[u8], args: &[&str], stderr: &str, code: Option<i32>) {
    if let Some((b'\n', body)) = stdout.split_last() {
        assert_ne!(body, expected, "LF is part of the contract");
    }
    if args.last() == Some(&"exited") {
        assert!(!stderr.contains("[WARN]"), "{stderr}");
    }
    if code == Some(1) {
        assert!(stderr.contains("Error: invalid status 'bogus'"), "{stderr}");
    }
}

#[test]
fn list_sessions_stdout_matches_pin_bytes() {
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/list-sessions/p01.json")).expect("fixture");
    for (name, sha) in golden["inputs"].as_object().expect("inputs") {
        assert_eq!(sha256_hex(&list_sessions_p01_input(name)), *sha, "{name}");
    }
    let cases = golden["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), LIST_SESSIONS_P01_CASES.len());
    let mut decoded = Vec::new();
    for (case, (input, args)) in cases.iter().zip(LIST_SESSIONS_P01_CASES) {
        assert_eq!(case["input"], input);
        assert_eq!(case["argv"], serde_json::json!(args));
        let expected = case["stdout"].as_str().expect("stdout");
        assert_eq!(sha256_hex(expected.as_bytes()), case["stdoutSha256"]);
        assert_eq!(expected.len() as u64, case["stdoutLen"].as_u64().unwrap());
        let (code, stdout, stderr) = run_list_sessions_p01(&list_sessions_p01_input(input), args);
        assert_eq!(
            code.map(i64::from),
            case["rc"].as_i64(),
            "{args:?}: {stderr}"
        );
        assert_eq!(stdout, expected.as_bytes(), "{args:?} stdout bytes");
        p01_edges(&stdout, expected.as_bytes(), args, &stderr, code);
        decoded.push(String::from_utf8(stdout).expect("utf-8 stdout"));
    }
    assert!(decoded[3].is_empty());
    let rows = |i: usize| -> Vec<serde_json::Value> {
        serde_json::from_str(&decoded[i]).expect("stdout JSON array")
    };
    let all = rows(0);
    let statuses: Vec<_> = all.iter().map(|row| row["status"].to_string()).collect();
    let expected = r#""running","running","running","running",{"exited":0},"active","idle""#;
    assert_eq!(
        statuses.join(","),
        format!(r#"{expected},{{"exited":-7}},"unknown","running""#)
    );
    assert_eq!(all[9], all[0], "duplicate row kept");
    assert_eq!(all[5]["name"], "tab\there \"quoted\"");
    assert_eq!(all[8]["waitingForInput"], false);
    assert_eq!(all[8]["createdAt"], "");
    assert!(all.iter().all(|row| row["name"] != "p01-no-id"));
    assert_eq!(rows(1).len(), 5);
    assert!(rows(1).iter().all(|row| row["status"] == "running"));
    let exited: Vec<_> = rows(2).iter().map(|row| row["id"].clone()).collect();
    assert_eq!(exited, [all[4]["id"].clone(), all[7]["id"].clone()]);
    assert!(rows(4).is_empty());
}

const ORCHESTRATOR_CLOSE_RULE: &str = concat!(
    "authorization denied: only an orchestrator can close subagents ",
    "of its own team in its own room",
);
const ROOT_CLOSE_RULE: &str =
    "authorization denied: the Root Agent can close only room agents in registered projects";

// #5335 P02: CLI denials exit 1 before writing any outbox message.
#[test]
fn close_session_authority_denials_write_no_message() {
    let tmp = Tmp::new("close-authority-denials");
    let bin = copy_binary_into(tmp.path());
    let config = config_dir_for_bin(&bin);
    write_settings(&config, tmp.path());
    let build = |project: &str, team: &str, room: &str, agents: &[&str]| {
        let ac = tmp.path().join(project).join(".ac");
        for agent in agents {
            std::fs::create_dir_all(ac.join(room).join(format!("__agent_{agent}"))).unwrap();
            std::fs::create_dir_all(ac.join(format!("_agent_{agent}"))).unwrap();
        }
        let agents: Vec<_> = agents.iter().map(|a| format!("_agent_{a}")).collect();
        let team_config = serde_json::json!({"agents": agents, "coordinator": "_agent_lead"});
        std::fs::create_dir_all(ac.join(format!("_team_{team}"))).unwrap();
        let config_path = ac.join(format!("_team_{team}/config.json"));
        std::fs::write(config_path, team_config.to_string()).unwrap();
    };
    // The last `proj`/`dev` call writes the team config with all three agents.
    build("proj", "dev", "wg-2-dev", &["lead", "worker"]);
    build("proj", "dev", "wg-1-dev", &["lead", "worker", "worker2"]);
    build("proj", "other", "wg-1-other", &["worker"]);
    build("proj-b", "dev", "wg-1-dev", &["worker"]);
    let root = config.join("ac-root-agent");
    std::fs::create_dir_all(&root).unwrap();
    let replica = |agent: &str| tmp.path().join("proj/.ac/wg-1-dev").join(agent);
    let (lead, worker) = (replica("__agent_lead"), replica("__agent_worker"));
    let root_name = config.file_name().unwrap().to_string_lossy() + "/ac-root-agent";
    let alias = "agentscommander://root-agent";
    let cases = [
        (&lead, "proj:wg-1-dev/lead", ORCHESTRATOR_CLOSE_RULE),
        (&lead, "proj:wg-2-dev/worker", ORCHESTRATOR_CLOSE_RULE),
        (&lead, "proj:wg-2-dev/lead", ORCHESTRATOR_CLOSE_RULE),
        (&lead, "proj:wg-1-other/worker", ORCHESTRATOR_CLOSE_RULE),
        (&lead, "proj-b:wg-1-dev/worker", ORCHESTRATOR_CLOSE_RULE),
        (&lead, alias, ORCHESTRATOR_CLOSE_RULE),
        (&worker, "proj:wg-1-dev/worker2", ORCHESTRATOR_CLOSE_RULE),
        (&root, alias, ROOT_CLOSE_RULE),
        (&root, &*root_name, ROOT_CLOSE_RULE),
    ];
    let stem = bin.file_stem().unwrap().to_string_lossy().to_string();
    for (sender, target, rule) in cases {
        let sender_root = sender.to_string_lossy().into_owned();
        let base = ["close-session", "--token", VALID_TOKEN, "--timeout", "0"];
        let argv = [&base[..], &["--root", &sender_root, "--target", target]].concat();
        let (code, stdout, stderr) = run(&bin, &argv);
        let context = format!("{target}: stdout: {stdout}\nstderr: {stderr}");
        assert_eq!(code, Some(1), "{context}");
        assert_no_stdout_on_error(&stdout);
        assert!(stderr.contains(rule), "expected {rule}; {context}");
        let outbox = sender.join(format!(".{stem}")).join("outbox");
        let files: Vec<_> = std::fs::read_dir(&outbox)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        assert!(files.is_empty(), "{target}: outbox files {files:?}");
    }
}

/// The new AUTHORIZATION and DISCOVERY paragraphs; each sentence is checked on its own.
const CLOSE_SESSION_HELP: [&str; 2] = [
    "AUTHORIZATION: The Root Agent can close any subagent or orchestrator in a room of a \
     registered project, but not itself. An orchestrator can close only subagents of its own \
     team in its own room. Other agents cannot close sessions. If more than one known project \
     has the target's project name, the request is rejected and no session is closed. Known \
     projects are the registered projects the app has loaded, their immediate child projects, \
     and the projects of room agents in sessions the app lists, including exited sessions. The \
     request is also rejected if the project of such a session cannot be found. The \
     master/root token bypasses these checks.",
    "DISCOVERY: --target takes `<project>:<room>/<agent>`: the project folder name, the room \
     folder under the project's `.ac` folder, and the agent name without `__agent_`. \
     `list-peers-lean --snapshot-targets` lists every room orchestrator and member of \
     registered projects for the Root Agent, and the subagents of its own room for an \
     orchestrator; use each entry's `name`. That list grants no authority, skips agents that \
     fail identity checks, and fails if two projects it scans (registered projects and the \
     projects directly inside them) share a name, or one folder is found twice; then write \
     the name yourself. For the Root Agent, the default `list-peers-lean` shows orchestrators \
     and Temporary Rooms, not subagents. Temporary Rooms are not valid targets.",
];

#[test]
fn close_session_help_states_authority() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    let help = |args: &[&str]| {
        let (code, stdout, stderr) = run(bin, args);
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
        stdout.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let text = help(&["close-session", "--help"]);
    for stale in [
        "shows orchestrators only",
        "Use `list-peers-lean` to discover valid names",
        "Use `list-peers-lean` to get valid agent names",
        "Only orchestrators of the target agent's team can close sessions",
    ] {
        assert!(!text.contains(stale), "stale help {stale:?} in:\n{text}");
    }
    for sentence in CLOSE_SESSION_HELP.join(" ").split_inclusive(". ") {
        let sentence = sentence.trim();
        assert!(text.contains(sentence), "missing {sentence:?} in:\n{text}");
    }
    assert!(text.contains("--target"), "{text}");
    let is_to = |w: &str| w.trim_matches(|c: char| c.is_ascii_punctuation() && c != '-') == "--to";
    let names_to = text.split_whitespace().any(is_to);
    assert!(!names_to, "close-session help must not name --to: {text}");
    let summary = "Close all sessions for a target agent";
    for page in [help(&["--help"]), text] {
        let new = format!("{summary} (Root Agent or room orchestrator; see AUTHORIZATION)");
        assert!(page.contains(&new), "{page}");
        let old = format!("{summary} (orchestrator authorization required)");
        assert!(!page.contains(&old), "{page}");
    }
}
