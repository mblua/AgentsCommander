use super::{assert_no_stdout_on_error, copy_binary_into, run, Tmp, LEAK_PROBE_TOKEN, VALID_TOKEN};
use serde_json::Value;
use std::path::Path;

#[test]
fn telegram_transfer_root_and_subcommand_help() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));

    let (code, stdout, stderr) = run(bin, &["--help"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        stderr.trim().is_empty(),
        "help should not initialize logging: {stderr}"
    );
    assert!(
        stdout.contains("telegram-transfer"),
        "root --help missing telegram-transfer:\n{stdout}"
    );

    let (code, stdout, stderr) = run(bin, &["telegram-transfer", "--help"]);
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        stderr.trim().is_empty(),
        "subcommand help should not initialize logging: {stderr}"
    );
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
            stdout.contains(needle),
            "telegram-transfer --help missing {needle}:\n{stdout}"
        );
    }
}

#[test]
fn telegram_transfer_clap_flag_rejections() {
    let bin = Path::new(env!("CARGO_BIN_EXE_agentscommander"));
    let cases: &[&[&str]] = &[
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp",
        ],
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp",
            "--to",
            "proj:room-1-dev",
            "--detach",
        ],
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp",
            "--from",
            "proj:room-1-dev",
        ],
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp",
            "--to",
            "proj:room-1-dev",
            "--from",
            "proj:room-1-dev",
        ],
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            "/tmp",
            "--to",
            "proj:room-1-dev",
            "--bot-id",
            "b1",
            "--bot-label",
            "Ops",
        ],
    ];
    for args in cases {
        let (code, stdout, stderr) = run(bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(
            stderr.contains("error:") || stderr.contains("Usage:"),
            "expected clap error for {args:?}: {stderr}"
        );
    }
}

fn assert_local_rejections(bin: &Path, root: &Path, cases: &[(&[&str], &str)]) {
    for (args, expected) in cases {
        let (code, stdout, stderr) = run(bin, args);
        assert_eq!(
            code,
            Some(1),
            "args {args:?}\nstdout: {stdout}\nstderr: {stderr}"
        );
        assert_no_stdout_on_error(&stdout);
        assert!(
            stderr.contains(expected),
            "args {args:?} missing {expected:?} in stderr:\n{stderr}"
        );
    }
    let stem = bin.file_stem().unwrap().to_string_lossy();
    let outbox = root.join(format!(".{stem}")).join("outbox");
    assert!(
        !outbox.exists(),
        "local rejections must not write outbox files: {}",
        outbox.display()
    );
}

#[test]
fn telegram_transfer_missing_root_and_token_rejections() {
    let tmp = Tmp::new("cli-telegram-transfer-missing");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("agent-root");
    std::fs::create_dir_all(&root).expect("create root");
    let root_s = root.to_string_lossy().to_string();

    let cases: &[(&[&str], &str)] = &[
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--to",
                "proj:room-1-dev",
            ],
            "--root",
        ),
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--root",
                "   ",
                "--to",
                "proj:room-1-dev",
            ],
            "--root",
        ),
        (
            &[
                "telegram-transfer",
                "--root",
                &root_s,
                "--to",
                "proj:room-1-dev",
            ],
            "--token",
        ),
    ];
    assert_local_rejections(&bin, &root, cases);
}

#[test]
fn telegram_transfer_invalid_note_and_empty_target_rejections() {
    let tmp = Tmp::new("cli-telegram-transfer-invalid");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("agent-root");
    std::fs::create_dir_all(&root).expect("create root");
    let root_s = root.to_string_lossy().to_string();
    let long_note = "a".repeat(281);

    let cases: &[(&[&str], &str)] = &[
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--root",
                &root_s,
                "--to",
                "proj:room-1-dev",
                "--note",
                "first\nsecond",
            ],
            "--note",
        ),
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--root",
                &root_s,
                "--to",
                "proj:room-1-dev",
                "--note",
                &long_note,
            ],
            "280",
        ),
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--root",
                &root_s,
                "--to",
                "   ",
            ],
            "--to",
        ),
        (
            &[
                "telegram-transfer",
                "--token",
                VALID_TOKEN,
                "--root",
                &root_s,
                "--detach",
                "--from",
                "   ",
            ],
            "--from",
        ),
    ];
    assert_local_rejections(&bin, &root, cases);
}

#[test]
fn telegram_transfer_invalid_token_does_not_leak_to_stderr() {
    let tmp = Tmp::new("cli-telegram-transfer-token-leak");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("agent-root");
    std::fs::create_dir_all(&root).expect("create root");
    let root_s = root.to_string_lossy().to_string();

    let (code, stdout, stderr) = run(
        &bin,
        &[
            "telegram-transfer",
            "--token",
            LEAK_PROBE_TOKEN,
            "--root",
            &root_s,
            "--to",
            "proj:room-1-dev",
        ],
    );
    assert_eq!(code, Some(1), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(
        stderr.contains("invalid token supplied"),
        "expected invalid token error, got:\n{stderr}"
    );
    assert!(
        !stderr.contains(LEAK_PROBE_TOKEN),
        "token leaked in stderr: {stderr}"
    );
    assert!(
        !stderr.contains("leakprobe-487"),
        "probe substring leaked in stderr: {stderr}"
    );

    let stem = bin.file_stem().unwrap().to_string_lossy();
    let outbox = root.join(format!(".{stem}")).join("outbox");
    assert!(
        !outbox.exists(),
        "invalid token must not write outbox files: {}",
        outbox.display()
    );
}

#[test]
fn telegram_transfer_timeout_writes_outbox_and_exits_two() {
    let tmp = Tmp::new("cli-telegram-transfer-timeout");
    let bin = copy_binary_into(tmp.path());
    let root = tmp.path().join("agent-root");
    std::fs::create_dir_all(&root).expect("create root");
    let root_s = root.to_string_lossy().to_string();

    let (code, stdout, stderr) = run(
        &bin,
        &[
            "telegram-transfer",
            "--token",
            VALID_TOKEN,
            "--root",
            &root_s,
            "--to",
            "proj:room-1-dev",
            "--note",
            "handoff",
            "--timeout",
            "0",
        ],
    );
    assert_eq!(code, Some(2), "stdout: {stdout}\nstderr: {stderr}");
    assert_no_stdout_on_error(&stdout);
    assert!(
        stderr.contains("outcome unknown"),
        "expected outcome unknown in stderr:\n{stderr}"
    );

    let stem = bin.file_stem().unwrap().to_string_lossy();
    let outbox = root.join(format!(".{stem}")).join("outbox");
    let files: Vec<_> = std::fs::read_dir(&outbox)
        .expect("outbox dir")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    assert_eq!(files.len(), 1, "expected one outbox message: {files:?}");

    let raw = std::fs::read_to_string(&files[0]).expect("read outbox message");
    let msg: Value = serde_json::from_str(&raw).expect("parse outbox JSON");
    assert_eq!(msg["action"], "telegram-transfer");
    assert_eq!(msg["to"], "");
    let body: Value = serde_json::from_str(msg["body"].as_str().unwrap()).expect("body JSON");
    assert_eq!(body["to"], "proj:room-1-dev");
    assert_eq!(body["note"], "handoff");
}
