use super::*;

use clap::{CommandFactory, Parser};

use crate::cli::{Cli, Commands};

const VALID_TOKEN: &str = "00000000-0000-0000-0000-000000006217";

fn parse_transfer_args(argv: &[&str]) -> Result<TelegramTransferArgs, clap::Error> {
    let cli = Cli::try_parse_from(argv)?;
    match cli.command {
        Some(Commands::TelegramTransfer(args)) => Ok(args),
        _ => panic!("expected Commands::TelegramTransfer"),
    }
}

fn base_args() -> TelegramTransferArgs {
    TelegramTransferArgs {
        token: Some(VALID_TOKEN.to_string()),
        root: Some("/tmp/fake-root".to_string()),
        to: Some("proj:room-1-dev".to_string()),
        detach: false,
        from: None,
        bot_id: None,
        bot_label: None,
        note: None,
        timeout: 30,
    }
}

#[test]
fn clap_command_tree_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn help_lists_telegram_transfer_and_documents_contract() {
    let mut root = Cli::command();
    let root_help = root.render_long_help().to_string();
    assert!(
        root_help.contains("telegram-transfer"),
        "root --help must list telegram-transfer:\n{root_help}"
    );

    let sub = root
        .find_subcommand_mut("telegram-transfer")
        .expect("telegram-transfer subcommand registered");
    assert!(!sub.is_hide_set(), "telegram-transfer must be public");
    let sub_help = sub.render_long_help().to_string();
    for needle in [
        "--token",
        "--root",
        "--to",
        "--detach",
        "--from",
        "--bot-id",
        "--bot-label",
        "--note",
        "--timeout",
        "PRECONDITION",
        "PERMISSIONS",
        "NOTIFICATIONS",
        "EXIT CODES",
    ] {
        assert!(
            sub_help.contains(needle),
            "telegram-transfer --help missing {needle}:\n{sub_help}"
        );
    }
}

#[test]
fn parse_transfer_with_note_serializes_exact_request_body() {
    let args = parse_transfer_args(&[
        "agentscommander",
        "telegram-transfer",
        "--token",
        VALID_TOKEN,
        "--root",
        "/tmp/agent",
        "--to",
        "  proj:room-1-dev  ",
        "--note",
        "  handoff  ",
    ])
    .expect("valid transfer invocation must parse");
    assert_eq!(args.timeout, 30);

    let msg = build_outbox_message(
        &args,
        "agentscommander://root-agent".to_string(),
        "msg-1",
        "req-1",
    )
    .expect("outbox message builds");
    assert_eq!(msg.id, "msg-1");
    assert_eq!(msg.request_id.as_deref(), Some("req-1"));
    assert_eq!(msg.from, "agentscommander://root-agent");
    assert_eq!(msg.to, "");
    assert_eq!(msg.action.as_deref(), Some(TELEGRAM_TRANSFER_ACTION));
    assert_eq!(msg.token.as_deref(), Some(VALID_TOKEN));

    let body: TransferRequestBody =
        serde_json::from_str(&msg.body).expect("TransferRequestBody JSON");
    assert_eq!(
        body,
        TransferRequestBody {
            to: "proj:room-1-dev".to_string(),
            bot_id: None,
            bot_label: None,
            note: Some("handoff".to_string()),
        }
    );
}

#[test]
fn parse_detach_with_from_and_bot_id_serializes_exact_request_body() {
    let args = parse_transfer_args(&[
        "agentscommander",
        "telegram-transfer",
        "--token",
        VALID_TOKEN,
        "--root",
        "/tmp/agent",
        "--detach",
        "--from",
        " proj:room-1-dev ",
        "--bot-id",
        "b1",
        "--timeout",
        "45",
    ])
    .expect("valid detach invocation must parse");
    assert_eq!(args.timeout, 45);

    let msg = build_outbox_message(
        &args,
        "agentscommander://root-agent".to_string(),
        "msg-2",
        "req-2",
    )
    .expect("detach outbox message builds");
    assert_eq!(msg.action.as_deref(), Some(TELEGRAM_DETACH_ACTION));
    assert_eq!(msg.to, "");
    assert_eq!(msg.request_id.as_deref(), Some("req-2"));

    let body: DetachRequestBody = serde_json::from_str(&msg.body).expect("DetachRequestBody JSON");
    assert_eq!(
        body,
        DetachRequestBody {
            from: Some("proj:room-1-dev".to_string()),
            bot_id: Some("b1".to_string()),
            bot_label: None,
            note: None,
        }
    );
}

#[test]
fn parse_self_detach_with_bot_label_serializes_none_from() {
    let args = parse_transfer_args(&[
        "agentscommander",
        "telegram-transfer",
        "--token",
        VALID_TOKEN,
        "--root",
        "/tmp/agent",
        "--detach",
        "--bot-label",
        "OpsBot",
    ])
    .expect("self detach with --bot-label must parse");

    let msg = build_outbox_message(&args, "proj:room-1/dev".to_string(), "msg-3", "req-3")
        .expect("self detach builds");
    let body: DetachRequestBody = serde_json::from_str(&msg.body).expect("DetachRequestBody JSON");
    assert_eq!(
        body,
        DetachRequestBody {
            from: None,
            bot_id: None,
            bot_label: Some("OpsBot".to_string()),
            note: None,
        }
    );
}

#[test]
fn clap_rejects_missing_mode_and_conflicting_flags() {
    let invalid_cases: &[&[&str]] = &[
        &[
            "agentscommander",
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp/agent",
        ],
        &[
            "agentscommander",
            "telegram-transfer",
            "--to",
            "proj:room-1-dev",
            "--detach",
        ],
        &[
            "agentscommander",
            "telegram-transfer",
            "--from",
            "proj:room-1-dev",
        ],
        &[
            "agentscommander",
            "telegram-transfer",
            "--to",
            "proj:room-1-dev",
            "--from",
            "proj:room-1-dev",
        ],
        &[
            "agentscommander",
            "telegram-transfer",
            "--to",
            "proj:room-1-dev",
            "--bot-id",
            "b1",
            "--bot-label",
            "Ops",
        ],
        &[
            "agentscommander",
            "telegram-transfer",
            "--detach",
            "--bot-id",
            "b1",
            "--bot-label",
            "Ops",
        ],
    ];
    for argv in invalid_cases {
        assert!(
            Cli::try_parse_from(*argv).is_err(),
            "expected clap error for {argv:?}"
        );
    }
}

#[test]
fn local_validation_rejects_bad_note_and_empty_targets() {
    for bad_note in [
        "line1\nline2".to_string(),
        "line1\rline2".to_string(),
        "has\0nul".to_string(),
        "bidi\u{202E}rtl".to_string(),
        "x".repeat(281),
    ] {
        let mut args = base_args();
        args.note = Some(bad_note);
        let err = build_outbox_message(&args, "sender".to_string(), "m", "r").unwrap_err();
        assert!(err.contains("--note"), "unexpected error: {err}");
    }

    let mut max_note = base_args();
    max_note.note = Some("x".repeat(280));
    assert!(build_outbox_message(&max_note, "sender".to_string(), "m", "r").is_ok());

    let mut blank_note = base_args();
    blank_note.note = Some("   ".to_string());
    let msg = build_outbox_message(&blank_note, "sender".to_string(), "m", "r").unwrap();
    let body: TransferRequestBody = serde_json::from_str(&msg.body).unwrap();
    assert_eq!(body.note, None);

    let mut empty_to = base_args();
    empty_to.to = Some("   ".to_string());
    assert!(
        build_outbox_message(&empty_to, "sender".to_string(), "m", "r")
            .unwrap_err()
            .contains("--to")
    );

    let mut empty_from = base_args();
    empty_from.to = None;
    empty_from.detach = true;
    empty_from.from = Some("   ".to_string());
    assert!(
        build_outbox_message(&empty_from, "sender".to_string(), "m", "r")
            .unwrap_err()
            .contains("--from")
    );

    let mut both_bots = base_args();
    both_bots.bot_id = Some("b1".to_string());
    both_bots.bot_label = Some("Ops".to_string());
    assert!(build_outbox_message(&both_bots, "sender".to_string(), "m", "r").is_err());

    let mut both_modes = base_args();
    both_modes.detach = true;
    assert!(build_outbox_message(&both_modes, "sender".to_string(), "m", "r").is_err());

    let mut no_mode = base_args();
    no_mode.to = None;
    assert!(build_outbox_message(&no_mode, "sender".to_string(), "m", "r").is_err());
}

#[test]
fn interpret_response_exit_code_maps_known_and_unexpected_payloads() {
    for status in ["transferred", "assigned", "detached"] {
        let json = format!(r#"{{"action":"telegram-transfer","status":"{status}"}}"#);
        assert_eq!(interpret_response_exit_code(&json), 0, "status={status}");
    }
    for bad in [
        r#"{"status":"unknown"}"#,
        r#"{"status":"queued"}"#,
        r#"{"action":"telegram-transfer"}"#,
        r#"{"status":42}"#,
        "null",
        "[1,2]",
        "\"transferred\"",
        "{partial",
        "",
    ] {
        assert_eq!(interpret_response_exit_code(bad), 2, "payload={bad}");
    }
}

#[test]
fn format_no_response_error_covers_queued_and_delivered_flavors() {
    let queued = format_no_response_error(TELEGRAM_TRANSFER_ACTION, 30, "rid-1", "mid-1", false);
    assert!(queued.contains("no confirmation within 30s"));
    assert!(queued.contains("outcome unknown (request rid-1, message mid-1"));
    assert!(queued.contains("still queued or in progress"));

    let delivered = format_no_response_error(TELEGRAM_DETACH_ACTION, 15, "rid-2", "mid-2", true);
    assert!(delivered.contains("telegram-detach delivered but daemon did not write a response"));
    assert!(delivered.contains("within 15s"));
    assert!(delivered.contains("outcome unknown (request rid-2, message mid-2)"));
}

#[test]
fn outbox_write_and_polling_succeed_for_valid_statuses() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let ac_dir = tmp.path().join(".agentscommander");
    let outbox_dir = ac_dir.join("outbox");
    let responses_dir = ac_dir.join("responses");
    std::fs::create_dir_all(&responses_dir).expect("responses dir");

    let args = base_args();
    let msg = build_outbox_message(&args, "proj:room-1/dev".to_string(), "m-write", "r-write")
        .expect("build message");
    write_outbox_request(&outbox_dir, "m-write", &msg).expect("write outbox file");
    let written = outbox_message_file(&outbox_dir, "m-write");
    assert!(written.is_file());
    let roundtrip: OutboxMessage =
        serde_json::from_str(&std::fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(roundtrip.action.as_deref(), Some(TELEGRAM_TRANSFER_ACTION));
    assert_eq!(roundtrip.request_id.as_deref(), Some("r-write"));

    for status in ["transferred", "assigned", "detached"] {
        let rid = format!("rid-{status}");
        let payload = format!("  {{\"action\":\"telegram-transfer\",\"status\":\"{status}\"}} \n");
        std::fs::write(responses_dir.join(format!("{rid}.json")), &payload).unwrap();
        let outcome = poll_transfer_response(
            &outbox_dir,
            &ac_dir,
            TELEGRAM_TRANSFER_ACTION,
            &rid,
            "m-ok",
            Duration::from_millis(50),
        );
        assert_eq!(outcome.code, 0);
        assert_eq!(outcome.stdout.as_deref(), Some(payload.trim()));
        assert_eq!(outcome.stderr, None);
        assert_eq!(
            wait_for_transfer_response(
                &outbox_dir,
                &ac_dir,
                TELEGRAM_TRANSFER_ACTION,
                &rid,
                "m-ok",
                Duration::from_millis(50),
            ),
            0
        );
    }
}

#[test]
fn polling_handles_unknown_status_rejection_and_timeouts() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let ac_dir = tmp.path().join(".agentscommander");
    let outbox_dir = ac_dir.join("outbox");
    let responses_dir = ac_dir.join("responses");
    std::fs::create_dir_all(&responses_dir).expect("responses dir");

    let unknown_payload = r#"{"action":"telegram-transfer","status":"mystery"}"#;
    std::fs::write(responses_dir.join("rid-unk.json"), unknown_payload).unwrap();
    let unknown = poll_transfer_response(
        &outbox_dir,
        &ac_dir,
        TELEGRAM_TRANSFER_ACTION,
        "rid-unk",
        "m-unk",
        Duration::from_millis(50),
    );
    assert_eq!(unknown.code, 2);
    assert_eq!(unknown.stdout.as_deref(), Some(unknown_payload));
    assert!(unknown.stderr.as_deref().unwrap_or("").contains("Error:"));

    let rejected_path = outbox_rejected_reason(&outbox_dir, "m-rej");
    std::fs::create_dir_all(rejected_path.parent().unwrap()).unwrap();
    std::fs::write(
        &rejected_path,
        "  Caller session has no Telegram bot attached \n",
    )
    .unwrap();
    let rejected = poll_transfer_response(
        &outbox_dir,
        &ac_dir,
        TELEGRAM_TRANSFER_ACTION,
        "rid-rej",
        "m-rej",
        Duration::from_millis(50),
    );
    assert_eq!(rejected.code, 1);
    assert_eq!(rejected.stdout, None);
    assert_eq!(
        rejected.stderr.as_deref(),
        Some("Error: telegram-transfer rejected - Caller session has no Telegram bot attached")
    );

    let timed_out = poll_transfer_response(
        &outbox_dir,
        &ac_dir,
        TELEGRAM_TRANSFER_ACTION,
        "rid-none",
        "m-none",
        Duration::from_millis(30),
    );
    assert_eq!(timed_out.code, 2);
    assert_eq!(timed_out.stdout, None);
    let err = timed_out.stderr.expect("timeout stderr");
    assert!(err.contains("outcome unknown (request rid-none, message m-none"));
    assert!(err.contains("still queued or in progress"));

    let delivered_path = outbox_delivered_receipt(&outbox_dir, "m-deliv");
    std::fs::create_dir_all(delivered_path.parent().unwrap()).unwrap();
    std::fs::write(&delivered_path, "{}").unwrap();
    let deliv_timeout = poll_transfer_response(
        &outbox_dir,
        &ac_dir,
        TELEGRAM_DETACH_ACTION,
        "rid-deliv",
        "m-deliv",
        Duration::from_millis(30),
    );
    assert_eq!(deliv_timeout.code, 2);
    let deliv_err = deliv_timeout.stderr.expect("delivered timeout stderr");
    assert!(deliv_err.contains("delivered but daemon did not write a response"));
    assert!(deliv_err.contains("outcome unknown (request rid-deliv, message m-deliv)"));
}

#[test]
fn polling_tolerates_non_atomic_partial_json_until_valid() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let ac_dir = tmp.path().join(".agentscommander");
    let outbox_dir = ac_dir.join("outbox");
    let responses_dir = ac_dir.join("responses");
    std::fs::create_dir_all(&responses_dir).unwrap();
    let response_path = responses_dir.join("rid-race.json");
    std::fs::write(&response_path, "{partial").unwrap();

    let writer_path = response_path.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        std::fs::write(
            &writer_path,
            r#"{"action":"telegram-transfer","status":"transferred"}"#,
        )
        .unwrap();
    });

    let outcome = poll_transfer_response(
        &outbox_dir,
        &ac_dir,
        TELEGRAM_TRANSFER_ACTION,
        "rid-race",
        "m-race",
        Duration::from_secs(2),
    );
    handle.join().unwrap();
    assert_eq!(outcome.code, 0);
    assert_eq!(
        outcome.stdout.as_deref(),
        Some(r#"{"action":"telegram-transfer","status":"transferred"}"#)
    );
    assert_eq!(outcome.stderr, None);
}

#[test]
fn execute_local_validation_failures_exit_one_without_creating_outbox() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_string_lossy().to_string();

    let mut no_root = base_args();
    no_root.root = None;
    assert_eq!(execute(no_root), 1);

    let mut blank_root = base_args();
    blank_root.root = Some("   ".to_string());
    assert_eq!(execute(blank_root), 1);

    let mut no_token = base_args();
    no_token.root = Some(root.clone());
    no_token.token = None;
    assert_eq!(execute(no_token), 1);

    let mut bad_token = base_args();
    bad_token.root = Some(root.clone());
    bad_token.token = Some("not-a-valid-token".to_string());
    assert_eq!(execute(bad_token), 1);

    let mut bad_note = base_args();
    bad_note.root = Some(root.clone());
    bad_note.note = Some("bad\nnote".to_string());
    assert_eq!(execute(bad_note), 1);

    let mut empty_to = base_args();
    empty_to.root = Some(root);
    empty_to.to = Some("  ".to_string());
    assert_eq!(execute(empty_to), 1);

    assert!(
        !tmp.path()
            .join(agent_local_dir_name())
            .join("outbox")
            .exists(),
        "local validation failures must not create outbox artifacts"
    );
}
