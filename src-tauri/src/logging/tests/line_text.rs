//! What the real logger writes of a message, in the file and in the error window.
use super::*;

const TARGET: &str = "agentscommander_lib::tests::line_text";

/// The line in `app.log` of an error of `target`, and the text in the error window.
fn written(target: &str, message: &str) -> (String, Option<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let _drain_guard = ERROR_SINK_TEST_DRAIN_LOCK.blocking_lock();
    {
        let mut builder = env_logger::Builder::new();
        builder.parse_filters(GATE_INNER_FILTER);
        let app_log = Arc::new(Some(build_app_log(tmp.path(), 0)));
        install_format(&mut builder, app_log, false);
        builder.build().log(
            &log::Record::builder()
                .level(log::Level::Error)
                .target(target)
                .args(format_args!("{message}"))
                .build(),
        );
    }
    let entry = error_sink()
        .drain()
        .into_iter()
        .find(|entry| entry.target == target);
    let line = std::fs::read_to_string(tmp.path().join("app.log")).unwrap();
    (line, entry.map(|entry| entry.message))
}

#[test]
fn the_folder_of_the_user_is_a_tilde() {
    let home = dirs::home_dir().unwrap();
    let path = home.join("work").join("a.txt");
    let (line, window) = written(
        TARGET,
        &format!("cannot read {} or {path:?}", path.display()),
    );
    for text in [line, window.unwrap()] {
        assert!(!text.contains(&*home.to_string_lossy()), "{text}");
        assert_eq!(text.matches('~').count(), 2, "{text}");
    }
}

#[test]
fn a_key_in_a_command_is_masked() {
    let command = "codex --api-key false-key-0123456789";
    let message = format!("invalid command: no. command={command:?} env_keys=[A, B]");
    let (line, window) = written(TARGET, &message);
    for text in [line, window.unwrap()] {
        assert!(
            text.contains(r#"command="codex --api-key <redacted>" env_keys=[A, B]"#),
            "{text}"
        );
    }
}

#[test]
fn a_command_line_that_portable_pty_writes_is_masked() {
    let message = r#"CreateProcessW `"codex --api-key false-key-0123456789 -m x"` failed"#;
    for (target, masked) in [
        ("portable_pty", true),
        ("portable_pty::win::psuedocon", true),
        ("portable_pty_other", false),
    ] {
        let (line, window) = written(target, message);
        assert_eq!(line.contains("--api-key <redacted> -m x"), masked, "{line}");
        assert_eq!(line.contains("false-key"), !masked, "{line}");
        assert!(window.is_none());
    }
}
