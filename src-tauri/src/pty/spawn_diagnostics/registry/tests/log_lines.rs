//! What the lines of a start say about its arguments and its first output.
use super::*;

const FALSE_KEY: &str = "false-key-0123456789";

/// A Codex start with a key as an argument, in the two usual forms, and no
/// secret in its environment. The child prints the key too.
fn record_with_a_key_argument() -> SpawnRecord {
    let record = SpawnRecord::new(SpawnRecordInit {
        argv: vec![
            "codex".to_string(),
            "--api-key".to_string(),
            FALSE_KEY.to_string(),
            format!("--auth-token={FALSE_KEY}"),
            "--model".to_string(),
            "gpt-5.6-sol".to_string(),
        ],
        ..test_init(Some(CodingAgentKind::Codex))
    });
    record.note_output(format!("bad API_KEY={FALSE_KEY}\r\n").as_bytes());
    record
}

const FAILED: ChildLiveness = ChildLiveness::Exited {
    code: 1,
    success: false,
};

#[test]
fn a_key_written_as_an_argument_is_in_no_line_of_the_start() {
    let record = record_with_a_key_argument();
    for line in [
        record.spawn_line(),
        record.startup_line("startup-stall", true, &ChildLiveness::Alive),
        record.exit_line(ExitCause::ChildInitiated, &FAILED, "test", Duration::ZERO),
    ] {
        assert!(!line.contains(FALSE_KEY), "{line}");
        assert!(
            line.contains(r#""--api-key", "<redacted>", "--auth-token=<redacted>""#),
            "{line}"
        );
        assert!(line.contains(r#""--model", "gpt-5.6-sol""#), "{line}");
    }
}

#[test]
fn the_first_output_is_logged_only_when_the_start_fails() {
    let record = record_with_a_key_argument();
    let failed = r#"head="bad API_KEY=<redacted>\r\n""#;
    assert!(record
        .startup_line("startup-stall", true, &ChildLiveness::Alive)
        .ends_with(failed));
    assert!(record
        .exit_line(ExitCause::AcRequested, &FAILED, "test", Duration::ZERO)
        .ends_with(failed));

    // Past the paint floor the session came up.
    record.note_output(&[b'x'; 512]);
    assert!(record
        .startup_line("startup-checkpoint", false, &ChildLiveness::Alive)
        .ends_with("head=<omitted>"));
    let window = record.thresholds.stall_timeout;
    assert!(record
        .exit_line(ExitCause::ChildInitiated, &FAILED, "test", window)
        .ends_with("head=<omitted>"));

    // An error text longer than the floor, and an exit inside the startup window.
    assert!(record
        .exit_line(ExitCause::ChildInitiated, &FAILED, "test", Duration::ZERO)
        .contains("head=\"bad API_KEY=<redacted>"));
}
