use super::*;

#[test]
fn derive_reader_container_claude_requires_memo() {
    let result = derive_reader(
        "claude",
        &[],
        &[],
        r"C:\Users\Test\repo",
        SessionBackendKind::ContainerTransport,
        Some(CodingAgentKind::Claude),
        None,
        None,
    );

    assert!(result
        .expect_err("container Claude memo is required")
        .contains("CLAUDE_CONFIG_DIR is not mapped"));
}

#[test]
fn derive_reader_container_claude_uses_memo() {
    let project_dir = PathBuf::from(r"C:\repo\.ac\wg-1\__agent\.claude\projects\-workspace");
    let result = derive_reader(
        "claude",
        &[],
        &[],
        r"C:\repo\.ac\wg-1\__agent",
        SessionBackendKind::ContainerTransport,
        Some(CodingAgentKind::Claude),
        Some(project_dir.clone()),
        None,
    )
    .unwrap();

    match result {
        Some(SessionReaderKind::Claude {
            project_dir: got, ..
        }) => assert_eq!(got, project_dir),
        other => panic!("unexpected reader: {other:?}"),
    }
}

#[test]
fn derive_reader_container_codex_requires_effective_home_memo() {
    let result = derive_reader(
        "codex",
        &[],
        &[],
        r"C:\Users\Test\repo",
        SessionBackendKind::ContainerTransport,
        Some(CodingAgentKind::Codex),
        None,
        None,
    );

    assert!(result
        .expect_err("container Codex memo is required")
        .contains("CODEX_HOME is not mapped"));
}

#[test]
fn derive_reader_container_codex_uses_effective_home_memo() {
    let home = r"C:\repo\.ac\wg-1\__agent\.codex";
    let result = derive_reader(
        "codex",
        &[],
        &[],
        r"C:\repo\.ac\wg-1\__agent",
        SessionBackendKind::ContainerTransport,
        Some(CodingAgentKind::Codex),
        None,
        Some(home),
    )
    .unwrap();

    match result {
        Some(SessionReaderKind::Codex { search_root, .. }) => {
            assert_eq!(search_root, Path::new(home).join("sessions"));
        }
        other => panic!("unexpected reader: {other:?}"),
    }
}

#[test]
fn derive_reader_pi_uses_pty_fallback_for_all_backends() {
    for backend in [
        SessionBackendKind::LocalProcess,
        SessionBackendKind::ContainerTransport,
    ] {
        let result = derive_reader(
            "pi",
            &["--provider".to_string(), "claude".to_string()],
            &["--provider".to_string(), "claude".to_string()],
            r"C:\Users\Test\repo",
            backend,
            Some(CodingAgentKind::Pi),
            None,
            None,
        );
        assert!(result.unwrap().is_none(), "backend={backend:?}");
    }
}

/// Muse is rejected with one exact message on both backends, before
/// `TelegramBridgeManager::attach` could create a bridge or filter.
#[test]
fn derive_reader_rejects_muse_for_all_backends_before_bridge_creation() {
    for backend in [
        SessionBackendKind::LocalProcess,
        SessionBackendKind::ContainerTransport,
    ] {
        for (shell, args) in [
            ("muse", Vec::<String>::new()),
            (
                "/opt/muse/bin/muse",
                vec!["resume".to_string(), "--last".to_string()],
            ),
        ] {
            let result = derive_reader(
                shell,
                &args,
                &args,
                "/srv/work/repo",
                backend,
                Some(CodingAgentKind::Muse),
                None,
                None,
            );
            let err = result.expect_err("Muse must be rejected");
            assert_eq!(
                err,
                "Telegram bridge does not support Muse sessions".to_string(),
                "backend={backend:?} shell={shell:?}"
            );
        }
    }
}

const MINTED_UUID: &str = "16045f91-7d59-4c75-acdb-11ebfcb9aa68";

fn claude_transcript_id(kind: Option<SessionReaderKind>) -> Option<String> {
    match kind {
        Some(SessionReaderKind::Claude { transcript_id, .. }) => transcript_id,
        other => panic!("expected a Claude reader, got {other:?}"),
    }
}

/// Test 9: the id AC injects lives only in `effective_shell_args`.
/// The real caller must hand it to the reader; a session whose effective
/// args are `None` (after an app restart) derives no id.
#[tokio::test]
async fn derive_reader_carries_the_injected_id_through_the_real_caller() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build test app");
    let mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    app.manage(Arc::clone(&mgr));
    let projects = tempfile::tempdir().expect("projects dir");
    let configured = vec!["--dangerously-skip-permissions".to_string()];

    let mut ids = Vec::new();
    for inject in [true, false] {
        let session = {
            let guard = mgr.read().await;
            let session = guard
                .create_session(
                    "claude".to_string(),
                    configured.clone(),
                    r"C:\Users\Test\repo".to_string(),
                    None,
                    None,
                    Vec::new(),
                    false,
                    SessionBackendKind::LocalProcess,
                )
                .await
                .expect("create session");
            guard
                .set_agent_kind(session.id, Some(CodingAgentKind::Claude))
                .await;
            guard
                .set_resolved_claude_projects_dir(session.id, Some(projects.path().to_path_buf()))
                .await;
            if inject {
                // Exactly as `create_session_inner` leaves it: the
                // configured recipe plus the fresh-session rider.
                let mut effective = configured.clone();
                effective.push("--session-id".to_string());
                effective.push(MINTED_UUID.to_string());
                guard.set_effective_shell_args(session.id, effective).await;
            }
            session
        };
        let kind = reader_kind_for_session(app.handle(), session.id).await;
        ids.push(claude_transcript_id(kind));
    }

    assert_eq!(ids[0].as_deref(), Some(MINTED_UUID));
    assert_eq!(ids[1], None, "no effective args, no id");
}

/// Test 9b: the CONFIGURED `shell_args` alone decide the projects
/// directory. The identity slice carries no Claude token, so feeding it to
/// the resolver instead would find none and fail.
#[test]
fn derive_reader_resolves_the_projects_dir_from_shell_args_only() {
    let cwd = r"C:\Users\Test\repo";
    let shell_args = vec!["claude".to_string()];
    let identity_args = vec!["--session-id".to_string(), MINTED_UUID.to_string()];
    let expected = crate::commands::session::resolve_claude_projects_dir("bash", &shell_args, cwd);
    assert!(
        expected.is_some(),
        "the home base must resolve here or this guard is inconclusive"
    );

    let result = derive_reader(
        "bash",
        &shell_args,
        &identity_args,
        cwd,
        SessionBackendKind::LocalProcess,
        Some(CodingAgentKind::Claude),
        None,
        None,
    )
    .expect("the configured recipe resolves");

    match result {
        Some(SessionReaderKind::Claude {
            project_dir,
            transcript_id,
        }) => {
            assert_eq!(Some(project_dir), expected);
            assert_eq!(transcript_id.as_deref(), Some(MINTED_UUID));
        }
        other => panic!("unexpected reader: {other:?}"),
    }
}

#[test]
fn derive_reader_antigravity_local_uses_jsonl_reader_and_pins_conversation_id() {
    assert!(
        dirs::home_dir().is_some(),
        "host home dir must resolve for LocalProcess Antigravity reader test"
    );
    let cwd = "/srv/work/repo";
    let cid = "16045f91-7d59-4c75-acdb-11ebfcb9aa68";
    let cases: &[(&str, Vec<String>, Option<&str>)] = &[
        ("plain", vec!["-m".into(), "gpt-5".into()], None),
        ("continue", vec!["--continue".into()], None),
        ("short-continue", vec!["-c".into()], None),
        (
            "conversation-spaced",
            vec!["--conversation".into(), cid.into()],
            Some(cid),
        ),
        (
            "conversation-eq",
            vec![format!("--conversation={cid}")],
            Some(cid),
        ),
        (
            "resume-spaced",
            vec!["--resume".into(), cid.into()],
            Some(cid),
        ),
        ("short-r", vec!["-r".into(), cid.into()], Some(cid)),
        (
            "cmd-embedded",
            vec![format!("cmd /K agy --conversation {cid}")],
            Some(cid),
        ),
        (
            "non-uuid",
            vec!["--conversation".into(), "not-a-uuid".into()],
            None,
        ),
    ];

    for (label, args, expected_cid) in cases {
        let result = derive_reader(
            "agy",
            args,
            args,
            cwd,
            SessionBackendKind::LocalProcess,
            Some(CodingAgentKind::Antigravity),
            None,
            None,
        )
        .expect("LocalProcess Antigravity should succeed");
        match result {
            Some(SessionReaderKind::Antigravity {
                data_dir,
                cwd: got_cwd,
                conversation_id,
                ..
            }) => {
                assert!(
                    data_dir.ends_with(Path::new(".gemini").join("antigravity-cli")),
                    "case={label} data_dir={data_dir:?}"
                );
                assert_eq!(got_cwd, cwd, "case={label}");
                assert_eq!(conversation_id.as_deref(), *expected_cid, "case={label}");
            }
            other => panic!("case={label}: unexpected reader: {other:?}"),
        }
    }
}

#[test]
fn derive_reader_antigravity_container_uses_pty_fallback() {
    let args = vec!["--conversation".to_string(), MINTED_UUID.to_string()];
    let result = derive_reader(
        "agy",
        &args,
        &args,
        "/srv/work/repo",
        SessionBackendKind::ContainerTransport,
        Some(CodingAgentKind::Antigravity),
        None,
        None,
    )
    .expect("ContainerTransport Antigravity should fall back cleanly");
    assert!(result.is_none());
}

#[test]
fn resolve_antigravity_data_dir_at_appends_gemini_antigravity_cli() {
    let home = Path::new("/srv/test-home");
    assert_eq!(
        resolve_antigravity_data_dir_at(home),
        home.join(".gemini").join("antigravity-cli")
    );
}

#[tokio::test]
async fn antigravity_reader_demand_blocks_cold_and_warm_room_and_stops_on_bot_release() {
    assert!(
        dirs::home_dir().is_some(),
        "host home dir must resolve for LocalProcess Antigravity demand test"
    );
    let workdir = tempfile::tempdir().expect("tempdir");
    let mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let senders: crate::telegram::manager::OutputSenderMap =
        Arc::new(Mutex::new(std::collections::HashMap::new()));
    let tg_state: TelegramBridgeState = Arc::new(tokio::sync::Mutex::new(
        crate::telegram::manager::TelegramBridgeManager::new(senders),
    ));
    let app = tauri::test::mock_builder()
        .manage(Arc::clone(&mgr))
        .manage(Arc::clone(&tg_state))
        .manage(OutboundNetwork::new_for_tests(1))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build test app");

    let session_id = {
        let guard = mgr.read().await;
        let session = guard
            .create_session(
                "agy".to_string(),
                Vec::new(),
                workdir.path().to_string_lossy().to_string(),
                None,
                None,
                Vec::new(),
                false,
                SessionBackendKind::LocalProcess,
            )
            .await
            .expect("create antigravity session");
        guard
            .set_agent_kind(session.id, Some(CodingAgentKind::Antigravity))
            .await;
        session.id
    };
    let sid = session_id.to_string();
    let only_bot = std::collections::BTreeSet::from([ReaderConsumer::Bot]);

    // (a) Cold Room demand is blocked without starting a reader or opening capture.
    assert!(!raise_reader_demand(app.handle(), session_id, ReaderConsumer::Room, None).await);
    {
        let tg = tg_state.lock().await;
        assert!(!tg.reader_is_running(session_id));
        assert!(tg.reader_demands(session_id).is_empty());
        assert!(!tg.captures().is_open(&sid));
    }

    // (b) Bot demand starts the reader with dest = None (no diagnostic logs touched)
    // and without opening a CaptureSlot.
    assert!(raise_reader_demand(app.handle(), session_id, ReaderConsumer::Bot, None).await);
    {
        let tg = tg_state.lock().await;
        assert!(tg.reader_is_running(session_id));
        assert_eq!(tg.reader_demands(session_id), only_bot);
        assert!(!tg.captures().is_open(&sid));
    }

    // (c) Warm Room demand while Bot reader is running is rejected and keeps {Bot}.
    assert!(!raise_reader_demand(app.handle(), session_id, ReaderConsumer::Room, None).await);
    {
        let tg = tg_state.lock().await;
        assert!(tg.reader_is_running(session_id));
        assert_eq!(tg.reader_demands(session_id), only_bot);
        assert!(!tg.captures().is_open(&sid));
    }

    // (d) Releasing Bot stops the reader cleanly with zero zombie tasks or open slots.
    let shutdown = {
        let mut tg = tg_state.lock().await;
        tg.reader_demand_release(session_id, ReaderConsumer::Bot)
    }
    .expect("releasing sole Bot demand must return shutdown handle");
    assert!(
        shutdown.wait_until_stopped().await,
        "antigravity reader must stop cleanly"
    );
    {
        let tg = tg_state.lock().await;
        assert!(!tg.reader_is_running(session_id));
        assert!(tg.reader_demands(session_id).is_empty());
        assert!(!tg.captures().is_open(&sid));
    }
}

#[test]
fn endpoint_photo_under_limit() {
    assert_eq!(choose_endpoint(9 * 1024 * 1024, "png"), Endpoint::Photo);
}

#[test]
fn endpoint_document_size_kickout() {
    assert_eq!(choose_endpoint(11 * 1024 * 1024, "png"), Endpoint::Document);
}

#[test]
fn endpoint_document_extension_kickout() {
    assert_eq!(choose_endpoint(5 * 1024 * 1024, "gif"), Endpoint::Document);
}

#[test]
fn truncate_caption_ascii() {
    let s = "a".repeat(2048);
    let out = truncate_caption(&s);
    assert_eq!(out.encode_utf16().count(), 1024);
    assert!(std::str::from_utf8(out.as_bytes()).is_ok());
}

#[test]
fn truncate_caption_emoji_surrogate() {
    let s: String = "\u{1F600}".repeat(600);
    assert_eq!(s.encode_utf16().count(), 1200);
    let out = truncate_caption(&s);
    let units = out.encode_utf16().count();
    assert!(units <= 1024, "expected <= 1024 UTF-16 units, got {units}");
    assert!(
        !out.contains('\u{FFFD}'),
        "truncate_caption emitted U+FFFD: dangling surrogate not dropped"
    );
}
