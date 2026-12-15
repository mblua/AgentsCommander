use super::*;

async fn assert_bad_raise_hand_tokens_rejected() {
    for (idx, token) in [
        (0, "not-a-uuid".to_string()),
        (1, Uuid::new_v4().to_string()),
    ] {
        let fixture = make_mailbox_fixture();
        let app = app_handle(&fixture.app);
        assert!(app.manage(crate::pty::manager::ResponseCloseState::default()));
        write_raise_hand_task_title(&fixture.sender_cwd, "Build the feature");
        let msg_id = format!("msg-rh-bad-token-{idx}");
        let rid = Uuid::from_u128(0x3318_0001_0000_4000_8000_0000_0000_0200 + idx).to_string();
        let (path, _msg) =
            build_raise_hand_message(&fixture.sender_cwd, &msg_id, &rid, Some(token));
        let poller = MailboxPoller::default();
        poller
            .process_message(&app, &path, OutboxOrigin::Replica)
            .await
            .expect("bad-token raise-hand should reject cleanly");

        assert!(
            read_reject_reason(&fixture.sender_cwd, &msg_id).is_some(),
            "bad token should write a rejection reason"
        );
        assert!(
            read_response_json(&fixture.sender_cwd, &rid).is_none(),
            "bad token must not be converted into a false response"
        );
        assert!(poller.response_sources.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn raise_hand_process_message_bad_tokens_are_rejected_not_false() {
    assert_bad_raise_hand_tokens_rejected().await;
    // D: a real session token crosses the full validation/deferred handoff.
    let fixture = make_mailbox_fixture();
    let app = app_handle(&fixture.app);
    let tracker = crate::pty::manager::ResponseCloseState::default();
    assert!(app.manage(tracker.clone()));
    let (_, token) =
        seed_raise_hand_session(&app, &fixture.sender_cwd, true, SessionStatus::Running).await;
    app.state::<SettingsState>()
        .write()
        .await
        .project_paths
        .push(fixture.sender_cwd.to_string_lossy().to_string());
    let path = write_wake_message(
        &fixture.sender_cwd,
        "valid-token-deferred",
        "2026-07-15T00:00:03+00:00",
    );
    let mut message = wake_message_to_target();
    message.id = "valid-token-deferred".into();
    message.token = Some(token.to_string());
    let content = serde_json::to_string_pretty(&message).unwrap();
    std::fs::write(&path, &content).unwrap();
    let hooks = MailboxTestHooks::default();
    let mut poller = MailboxPoller::new_with_test_hooks(hooks.clone());
    let mut slot = None;
    poller
        .process_message_content(
            &app,
            &path,
            OutboxOrigin::Replica,
            &content,
            Some(&mut slot),
        )
        .await
        .unwrap();
    let validated = slot.expect("valid authenticated envelope reaches deferred slot");
    assert_eq!(
        validated.message.token.as_deref(),
        Some(token.to_string().as_str())
    );
    let work = validated
        .response
        .as_ref()
        .expect("validated carrier retains admission")
        .clone();
    assert!(work.state.same_state(&tracker));
    assert_eq!(work.target, validated.message.to);
    assert_eq!(
        work.key,
        format!("fs:{}:{}", path.to_string_lossy(), message.id)
    );
    assert_eq!(
        work.digest,
        crate::phone::types::sha256_hex(content.as_bytes())
    );
    assert!(work.delivery_context.is_none());
    {
        let sources = poller.response_sources.lock().unwrap();
        let retained = &sources[&path];
        assert!(retained.state.same_state(&work.state));
        assert_eq!(
            (&retained.target, &retained.key, &retained.digest),
            (&work.target, &work.key, &work.digest)
        );
        assert!(retained.delivery_context.is_none());
    }
    poller.live_claims.insert(wake_claim_path(&path));
    assert!(matches!(
        poller.claim_and_spawn_validated_wake(&app, &path, validated),
        WakeHandoff::LaneBusy
    ));
    let sources = poller.response_sources.lock().unwrap();
    let retained = &sources[&path];
    assert!(retained.state.same_state(&tracker));
    assert_eq!(
        (&retained.target, &retained.key, &retained.digest),
        (&work.target, &work.key, &work.digest)
    );
    assert!(retained.delivery_context.is_none());
    assert!(path.exists());
    assert!(!wake_claim_path(&path).exists());
    assert_eq!(poller.wake_workers.len(), 0);
    assert_eq!(poller.wake_lanes.len(), 0);
    assert!(hooks.spawn_calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn handle_self_clear_valid_token_queues() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "claude").await;
    // SELF-HANDOFF.md must exist (existence gate) and SELF-FORGET.md is archived on queue.
    seed_self_handoff(&cwd);
    let forget_content = "topic to forget\nwith full archive content";
    std::fs::write(cwd.join("SELF-FORGET.md"), forget_content).unwrap();

    let (path, msg) =
        build_self_clear_message(&cwd, "msg-sc-1", "rid-sc-1", Some(token.to_string()));
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .expect("handle_self_clear should succeed");

    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-1").as_deref(),
        Some("queued")
    );
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(pending_self_clear_len(&app).await, 1);
    // SELF-FORGET.md archived to exactly one self-clear/<ts>_SELF-FORGET.md, original
    // gone.
    assert!(
        !cwd.join("SELF-FORGET.md").is_file(),
        "SELF-FORGET.md must be archived away on queue"
    );
    assert_eq!(
        count_forget_archives(&cwd),
        1,
        "exactly one self-clear/<ts>_SELF-FORGET.md archive must exist after queue"
    );
    assert_eq!(read_only_forget_archive(&cwd), forget_content);
    // message moved to delivered/, original removed.
    assert!(!path.exists());
}

#[tokio::test]
async fn handle_self_clear_pi_valid_token_queues_and_archives_once() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("pi-agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "pi.cmd").await;
    seed_self_handoff(&cwd);
    std::fs::write(cwd.join("SELF-FORGET.md"), "Pi forgotten notes").unwrap();
    let (path, message) =
        build_self_clear_message(&cwd, "msg-sc-pi", "rid-sc-pi", Some(token.to_string()));
    let poller = MailboxPoller::default();

    poller
        .handle_self_clear(&app, &path, &message, false)
        .await
        .unwrap();

    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-pi").as_deref(),
        Some("queued")
    );
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(count_forget_archives(&cwd), 1);
    assert_eq!(read_only_forget_archive(&cwd), "Pi forgotten notes");
    assert!(!path.exists());
}

#[tokio::test]
async fn handle_self_clear_second_request_is_already_queued() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "claude").await;
    seed_self_handoff(&cwd); // existence gate
    std::fs::write(cwd.join("SELF-FORGET.md"), "topic to forget").unwrap();

    let (path1, msg1) =
        build_self_clear_message(&cwd, "msg-sc-a", "rid-sc-a", Some(token.to_string()));
    let poller = MailboxPoller::default();
    let owner = Arc::new(Mutex::new(None));
    CAPTURE
        .scope(
            owner.clone(),
            poller.handle_self_clear(&app, &path1, &msg1, false),
        )
        .await
        .unwrap();
    // The first (queued) request archived SELF-FORGET.md. Re-create one to prove the second request
    // does NOT re-archive (already_queued skips the newly_inserted block).
    assert_eq!(
        count_forget_archives(&cwd),
        1,
        "first request archives SELF-FORGET.md"
    );
    assert_eq!(read_only_forget_archive(&cwd), "topic to forget");
    std::fs::write(cwd.join("SELF-FORGET.md"), "a new forget written mid-cycle").unwrap();

    let (path2, msg2) =
        build_self_clear_message(&cwd, "msg-sc-b", "rid-sc-b", Some(token.to_string()));
    CAPTURE
        .scope(
            owner.clone(),
            poller.handle_self_clear(&app, &path2, &msg2, false),
        )
        .await
        .unwrap();

    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-a").as_deref(),
        Some("queued")
    );
    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-b").as_deref(),
        Some("already_queued")
    );
    // Still exactly one pending id (no stacking).
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(pending_self_clear_len(&app).await, 1);
    // The already_queued second request did NOT re-archive: still exactly one archive, and the
    // freshly re-created SELF-FORGET.md is left in place.
    assert_eq!(
        count_forget_archives(&cwd),
        1,
        "already_queued must not re-archive"
    );
    assert!(
        cwd.join("SELF-FORGET.md").is_file(),
        "the re-created SELF-FORGET.md must survive an already_queued request"
    );
    assert_eq!(
        std::fs::read_to_string(cwd.join("SELF-FORGET.md")).unwrap(),
        "a new forget written mid-cycle"
    );
    assert_eq!(
        read_only_forget_archive(&cwd),
        "topic to forget",
        "already_queued must not replace the first request's archive"
    );
    assert!(owner.lock().unwrap().is_some());
    drop(owner);
    assert!(!pending_self_clear_contains(&app, session_id).await);
    assert!(app.purge_required().legacy_timing(session_id).is_none());
}

/// The existence gate REFUSES when SELF-HANDOFF.md is absent: nothing is queued, the id is
/// NOT inserted, and no SELF-FORGET archive is created (the gate runs before the insert + archive).
#[tokio::test]
async fn handle_self_clear_missing_self_handoff_is_rejected() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "claude").await;
    // No SELF-HANDOFF.md seeded. Seed a SELF-FORGET.md to prove it is NOT archived on a refuse.
    std::fs::write(cwd.join("SELF-FORGET.md"), "must not be archived").unwrap();

    let (path, msg) = build_self_clear_message(
        &cwd,
        "msg-sc-nohandoff",
        "rid-sc-nohandoff",
        Some(token.to_string()),
    );
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .unwrap();

    let reason = cwd
        .join(crate::config::agent_local_dir_name())
        .join("outbox")
        .join("rejected")
        .join("msg-sc-nohandoff.reason.txt");
    assert!(
        reason.exists(),
        "missing SELF-HANDOFF.md must be rejected with a reason file"
    );
    assert!(
        !pending_self_clear_contains(&app, session_id).await,
        "a refused request must not insert the id"
    );
    assert_eq!(pending_self_clear_len(&app).await, 0);
    // The archive runs only after the gate passes; a refuse must not touch SELF-FORGET.md.
    assert!(
        cwd.join("SELF-FORGET.md").is_file(),
        "SELF-FORGET.md must NOT be archived when the request is refused"
    );
    assert_eq!(count_forget_archives(&cwd), 0);
}

/// SELF-HANDOFF.md present but no SELF-FORGET.md: queues normally, archive is a no-op (no
/// error, no self-clear/<ts>_SELF-FORGET.md created).
#[tokio::test]
async fn handle_self_clear_no_forget_md_still_queues() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "claude").await;
    seed_self_handoff(&cwd); // no SELF-FORGET.md

    let (path, msg) = build_self_clear_message(
        &cwd,
        "msg-sc-noforget",
        "rid-sc-noforget",
        Some(token.to_string()),
    );
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .unwrap();

    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-noforget").as_deref(),
        Some("queued")
    );
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(
        count_forget_archives(&cwd),
        0,
        "no SELF-FORGET.md means no archive (no-op), no error"
    );
}

#[tokio::test]
async fn handle_self_clear_invalid_token_is_rejected() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    // No session seeded; a random UUID token resolves to no session.
    let (path, msg) = build_self_clear_message(
        &cwd,
        "msg-sc-bad",
        "rid-sc-bad",
        Some(Uuid::new_v4().to_string()),
    );
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .unwrap();

    // Rejected: reason file written, nothing queued.
    let reason = cwd
        .join(crate::config::agent_local_dir_name())
        .join("outbox")
        .join("rejected")
        .join("msg-sc-bad.reason.txt");
    assert!(reason.exists(), "reject reason file should be written");
    assert_eq!(pending_self_clear_len(&app).await, 0);
}

#[tokio::test]
async fn handle_self_clear_non_coding_shell_is_rejected() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (_session_id, token) =
        seed_self_clear_session(&app, &cwd.to_string_lossy(), "powershell.exe").await;

    let (path, msg) = build_self_clear_message(
        &cwd,
        "msg-sc-shell",
        "rid-sc-shell",
        Some(token.to_string()),
    );
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .unwrap();

    let reason = cwd
        .join(crate::config::agent_local_dir_name())
        .join("outbox")
        .join("rejected")
        .join("msg-sc-shell.reason.txt");
    assert!(reason.exists(), "non-coding shell must be rejected");
    assert_eq!(pending_self_clear_len(&app).await, 0);
}

#[tokio::test]
async fn handle_self_clear_root_agent_is_allowed() {
    let temp = tempfile::TempDir::new().unwrap();
    let app_struct = make_mailbox_app(temp.path());
    let app = app_handle(&app_struct);
    let cwd = temp.path().join("agent-cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (session_id, token) = seed_self_clear_session(&app, &cwd.to_string_lossy(), "claude").await;
    seed_self_handoff(&cwd); // #626 existence gate
                             // Follow-up: the Root Agent exclusion was removed. A
                             // token-authorized self-clear from the Root must now queue like any
                             // other coding-agent session. Identity is still resolved solely by
                             // find_by_token, so this can only ever clear the session that owns the
                             // presented token.
    {
        let session_mgr = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
        let mgr = session_mgr.read().await;
        mgr.set_is_root_agent(session_id, true).await;
    }

    let (path, msg) =
        build_self_clear_message(&cwd, "msg-sc-root", "rid-sc-root", Some(token.to_string()));
    let poller = MailboxPoller::default();
    poller
        .handle_self_clear(&app, &path, &msg, false)
        .await
        .unwrap();

    // Queued, not rejected: the response is "queued", exactly one id is pending,
    // and no reject reason file was written for the Root session.
    assert_eq!(
        read_self_clear_response_status(&cwd, "rid-sc-root").as_deref(),
        Some("queued")
    );
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(pending_self_clear_len(&app).await, 1);
    let reason = cwd
        .join(crate::config::agent_local_dir_name())
        .join("outbox")
        .join("rejected")
        .join("msg-sc-root.reason.txt");
    assert!(
        !reason.exists(),
        "root self-clear must NOT be rejected anymore"
    );
}

#[tokio::test]
async fn handle_self_switch_valid_token_queues_with_resolved_targets() {
    let fixture = make_self_switch_fixture();
    let app = app_handle(&fixture.app);
    let (session_id, token) = seed_self_switch_session(
        &app,
        &fixture.replica,
        "codex",
        Some("codex"),
        Some("A"),
        Some("B"),
    )
    .await;
    seed_self_handoff(&fixture.replica);
    let forget_content = "topic to forget\nwith full switch archive content";
    std::fs::write(fixture.replica.join("SELF-FORGET.md"), forget_content).unwrap();

    let (path, msg) = build_self_switch_message(
        &fixture.replica,
        "msg-ss-1",
        "rid-ss-1",
        Some(token.to_string()),
        Some("claude"),
        Some("c"),
        "proj-a:wg-1-dev-team/dev-rust",
    );
    let poller = MailboxPoller::default();
    poller
        .handle_self_handoff_switch(&app, &path, &msg, false)
        .await
        .unwrap();

    let response = read_response_json(&fixture.replica, "rid-ss-1").unwrap();
    assert_eq!(response["action"], SELF_SWITCH_ACTION);
    assert_eq!(response["status"], "queued");
    assert_eq!(response["target_coding_agent"], "claude");
    assert_eq!(response["target_profile"], "C");
    assert!(pending_self_clear_contains(&app, session_id).await);
    assert_eq!(pending_self_clear_len(&app).await, 1);
    assert_eq!(count_forget_archives(&fixture.replica), 1);
    assert_eq!(read_only_forget_archive(&fixture.replica), forget_content);
    assert!(!fixture.replica.join("SELF-FORGET.md").is_file());
    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixture.replica.join("config.json")).unwrap(),
    )
    .unwrap();
    assert!(
        saved["tooling"]["currentCodingAgent"].is_null(),
        "target selection is persisted by Phase 1, not queue time"
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn handle_self_switch_unsupported_source_rejected_before_other_work() {
    let fixture = make_self_switch_fixture();
    let app = app_handle(&fixture.app);
    let (session_id, token) =
        seed_self_switch_session(&app, &fixture.replica, "pwsh", None, None, None).await;
    std::fs::write(fixture.replica.join("SELF-FORGET.md"), "must remain").unwrap();
    let (path, message) = build_self_switch_message(
        &fixture.replica,
        "msg-ss-unsupported-source",
        "rid-ss-unsupported-source",
        Some(token.to_string()),
        Some("deliberately-invalid-target"),
        Some("not-a-profile"),
        "proj-a:wg-1-dev-team/dev-rust",
    );
    let poller = MailboxPoller::default();

    poller
        .handle_self_handoff_switch(&app, &path, &message, false)
        .await
        .unwrap();

    let reason = read_reject_reason(&fixture.replica, "msg-ss-unsupported-source").unwrap();
    assert!(reason.contains("not a supported source shell"), "{reason}");
    assert!(!reason.contains("deliberately-invalid-target"), "{reason}");
    assert!(!reason.contains("SELF-HANDOFF"), "{reason}");
    assert!(!pending_self_clear_contains(&app, session_id).await);
    assert_eq!(count_forget_archives(&fixture.replica), 0);
    assert_eq!(
        std::fs::read_to_string(fixture.replica.join("SELF-FORGET.md")).unwrap(),
        "must remain"
    );
}

use crate::phone::mailbox::host::{LegacyMark, MailboxHost};
use crate::phone::mailbox::poller::Sample;
use crate::phone::mailbox::self_clear::Driver;
use crate::session::session::Session;

#[derive(Default)]
pub(super) struct LegacyHooks {
    pub marks: Mutex<Vec<LegacyMark>>,
    pub fail: Option<LegacyMark>,
    pub revoke_after: Option<LegacyMark>,
    pub row: Mutex<Option<fn(&mut Session)>>,
    pub sample: Mutex<Option<fn(tokio::time::Instant) -> Sample>>,
    pub cancel: tokio::sync::Notify,
}

tokio::task_local! {
    pub(super) static LEGACY: Arc<LegacyHooks>;
    static CAPTURE: Arc<Mutex<Option<Driver>>>;
}

impl MailboxPoller {
    pub(crate) fn seed_legacy_fixture_route(host: &impl MailboxHost, sid: Uuid, row: &SessionInfo) {
        if PtyManager::snapshot_route_proof(host.routes(), sid).is_err() {
            let cwd = crate::path_identity::verify_directory(Path::new(&row.working_directory));
            host.routes()
                .lock()
                .unwrap()
                .record_route_with_identities(sid, row.backend_kind, Some(cwd.unwrap()), None)
                .unwrap();
        }
    }

    pub(crate) fn launch_legacy_fixture(owner: Driver) {
        match CAPTURE.try_with(Arc::clone) {
            Ok(slot) => assert!(slot.lock().unwrap().replace(owner).is_none()),
            Err(_) => drop(tokio::spawn(owner)),
        }
    }

    pub(crate) fn fixture_legacy_row(mut row: Session) -> Session {
        if let Ok(Some(change)) = LEGACY.try_with(|h| *h.row.lock().unwrap()) {
            change(&mut row);
        }
        row
    }

    pub(crate) fn fixture_legacy_sample(mirror: bool) -> Option<Sample> {
        let sample = LEGACY.try_with(|h| *h.sample.lock().unwrap()).ok()??;
        Some(if mirror {
            sample(tokio::time::Instant::now())
        } else {
            Sample::Busy
        })
    }

    pub(crate) async fn fixture_legacy_cancel() {
        match LEGACY.try_with(Arc::clone) {
            Ok(h) => h.cancel.notified().await,
            Err(_) => std::future::pending().await,
        }
    }

    pub(crate) fn fixture_legacy_mark(mark: LegacyMark) -> Option<bool> {
        LEGACY
            .try_with(|h| {
                h.marks.lock().unwrap().push(mark);
                if h.revoke_after == Some(mark) {
                    *h.row.lock().unwrap() = Some(|row| row.token = Uuid::new_v4());
                }
                h.fail != Some(mark)
            })
            .ok()
    }
}

use crate::phone::mailbox::poller::Timing;
use crate::pty::inject::InjectionHost;
use tokio::time::advance;

pub(super) struct LegacyRun {
    pub app: tauri::AppHandle<tauri::test::MockRuntime>,
    _runtime: tauri::App<tauri::test::MockRuntime>,
    pub root: tempfile::TempDir,
    pub sid: Uuid,
    token: Uuid,
    pub backend: Arc<Issue3189Backend>,
    pub hooks: Arc<LegacyHooks>,
}

fn settled(_: tokio::time::Instant) -> Sample {
    Sample::Idle(Duration::MAX, None)
}

pub(super) fn pending(owner: &mut Driver) {
    assert!(futures::FutureExt::now_or_never(owner.as_mut()).is_none());
}

async fn request(
    app: &tauri::AppHandle<tauri::test::MockRuntime>,
    root: &Path,
    token: Uuid,
    status: &str,
    secs: u32,
) -> Option<Driver> {
    let id = Uuid::new_v4().to_string();
    let (path, mut msg) = build_self_clear_message(root, &id, &id, Some(token.to_string()));
    msg.request_id = Some(id.clone());
    let slot = Arc::new(Mutex::new(None));
    let poller = MailboxPoller::default();
    CAPTURE
        .scope(
            slot.clone(),
            poller.handle_self_clear(app, &path, &msg, false),
        )
        .await
        .unwrap();
    let ack = read_response_json(root, &id).unwrap();
    assert_eq!(ack["status"], status);
    assert_eq!(ack["settle_secs"], secs);
    slot.lock().unwrap().take()
}

impl LegacyRun {
    pub async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let runtime = make_mailbox_app(root.path());
        let app = app_handle(&runtime);
        let backend = Arc::new(Issue3189Backend::default());
        *app.routes().lock().unwrap() = PtyManager::new_for_test(backend.clone());
        app.manage(crate::pty::input_activity::new_typing_hold_state());
        app.manage(Arc::new(crate::pty::menu_guard::MenuGuard::new()));
        app.manage(crate::session::warnings::new_session_warning_state());
        let (sid, token) =
            seed_self_switch_session(&app, root.path(), "claude", Some("claude"), None, None).await;
        let detector = app.state::<Arc<crate::pty::idle_detector::IdleDetector>>();
        detector.register_session(sid, crate::session::profile::IdleTuning::DEFAULT);
        seed_self_handoff(root.path());
        let hooks = Arc::new(LegacyHooks::default());
        *hooks.sample.lock().unwrap() = Some(settled);
        let run = Self {
            app,
            _runtime: runtime,
            root,
            sid,
            token,
            backend,
            hooks,
        };
        run.idle().await;
        run
    }

    pub async fn idle(&self) {
        self.app.sessions().read().await.mark_idle(self.sid).await;
    }

    pub async fn queue(&self, timeout: u32, idle: u32) -> Driver {
        let settings = self.app.state::<SettingsState>();
        {
            let timing = &mut settings.write().await.session_fifo.handoff;
            timing.queue_timeout_seconds = timeout;
            timing.inactivity_required_time = idle;
        }
        let owner = request(&self.app, self.root.path(), self.token, "queued", idle)
            .await
            .unwrap();
        self.captured(Some(Timing::seconds(timeout, idle)));
        Box::pin(LEGACY.scope(self.hooks.clone(), owner))
    }

    pub async fn duplicate(&self, secs: u32) {
        let result = request(
            &self.app,
            self.root.path(),
            self.token,
            "already_queued",
            secs,
        )
        .await;
        assert!(result.is_none());
    }

    pub fn captured(&self, expected: Option<Timing>) {
        assert_eq!(
            self.app.pending_clear().contains(self.sid),
            expected.is_some()
        );
        assert_eq!(self.app.purge_required().legacy_timing(self.sid), expected);
    }

    pub fn writes(&self) -> Vec<Vec<u8>> {
        self.backend.writes.lock().unwrap().clone()
    }

    pub fn marks(&self) -> Vec<LegacyMark> {
        self.hooks.marks.lock().unwrap().clone()
    }

    pub fn archive(&self) -> PathBuf {
        assert!(!self.root.path().join("SELF-HANDOFF.md").exists());
        let files: Vec<_> = std::fs::read_dir(self.root.path().join("self-clear"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with("_SELF-HANDOFF.md"))
            .collect();
        assert_eq!(files.len(), 1);
        files[0].clone()
    }

    pub fn next(&self, sid: Uuid) -> Driver {
        let ticket = self
            .app
            .purge_required()
            .admit(sid, (), Timing::seconds(0, 0), false)
            .unwrap();
        Box::pin(async move {
            let _turn = ticket
                .wait_ready(
                    || std::future::ready(Ok(true)),
                    |_| settled(tokio::time::Instant::now()),
                    std::future::pending(),
                )
                .await
                .unwrap();
        })
    }

    pub async fn writer(&self) -> crate::pty::manager::PtyInputPermit {
        PtyManager::acquire_input_writer(self.app.routes(), self.sid)
            .await
            .unwrap()
    }

    pub async fn blocked(&self, owner: &mut Driver, delay: u64) {
        let (_watch, signal) = crate::pty::inject::watch_writer(self.sid);
        advance(Duration::from_millis(delay)).await;
        pending(owner);
        assert!(futures::poll!(std::pin::pin!(signal.notified())).is_ready());
        assert!(futures::poll!(self.next(Uuid::new_v4())).is_ready());
    }

    pub async fn reset(&self, owner: &mut Driver) {
        pending(owner);
        assert_eq!(self.writes(), [b"/clear".to_vec()]);
        // Busy and turn arming can also wait for the process-wide carrier permit.
        for (ms, writes, cleared) in [(1500, 2, false), (500, 3, false), (1000, 3, true)] {
            advance(Duration::from_millis(ms)).await;
            std::future::poll_fn(|cx| {
                assert!(owner.as_mut().poll(cx).is_pending());
                if self.marks().is_empty() && (cleared || self.writes().len() < writes) {
                    return std::task::Poll::Pending;
                }
                std::task::Poll::Ready(())
            })
            .await;
            assert_eq!(self.writes().len(), writes);
            assert_eq!(!self.marks().is_empty(), cleared);
        }
        assert_eq!(self.marks(), [LegacyMark::Cleared]);
        assert_eq!(self.writes().len(), 3);
        assert!(self.root.path().join("SELF-HANDOFF.md").is_file());
        self.idle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_duplicates_cancel_and_failed_admission() {
    let run = LegacyRun::new().await;
    for secs in [0, 30] {
        let owner = run.queue(0, secs).await;
        let settings = run.app.state::<SettingsState>();
        settings
            .write()
            .await
            .session_fifo
            .handoff
            .inactivity_required_time = 30 - secs;
        run.duplicate(secs).await;
        run.captured(Some(Timing::seconds(0, secs)));
        drop(owner);
        run.captured(None);
        assert!(futures::poll!(run.next(run.sid)).is_ready());
    }
    let guard = run.app.purge_required();
    let blocker = guard
        .admit(run.sid, (), Timing::seconds(0, 4), true)
        .unwrap();
    let row = run
        .app
        .sessions()
        .read()
        .await
        .get_session(run.sid)
        .await
        .unwrap();
    let result = MailboxPoller::prepare_legacy(
        &run.app,
        run.sid,
        SessionInfo::from(&row),
        "/clear",
        "rejected".into(),
    )
    .await;
    assert!(result.err().unwrap().contains("admission failed"));
    assert!(!run.app.pending_clear().contains(run.sid));
    assert_eq!(guard.legacy_timing(run.sid), Some(Timing::seconds(0, 4)));
    drop(blocker);
    run.captured(None);
    assert!(run.writes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_switch_restart_reservations_keep_historical_ack() {
    for restart in [false, true] {
        let fixture = make_self_switch_fixture();
        let app = app_handle(&fixture.app);
        let root = &fixture.replica;
        let (sid, token) =
            seed_self_switch_session(&app, root, "codex", Some("codex"), Some("A"), Some("B"))
                .await;
        seed_self_handoff(root);
        let settings = app.state::<SettingsState>();
        settings
            .write()
            .await
            .session_fifo
            .handoff
            .inactivity_required_time = 0;
        let poller = MailboxPoller::default();
        let auth = Some(token.to_string());
        if restart {
            let (path, msg) = build_self_restart_message_with_from(
                root,
                "restart",
                "ack",
                auth,
                SELF_RESTART_TEST_FROM,
            );
            poller
                .handle_self_restart(&app, &path, &msg, false)
                .await
                .unwrap();
        } else {
            let (path, msg) = build_self_switch_message(
                root,
                "switch",
                "ack",
                auth,
                Some("claude"),
                Some("c"),
                SELF_RESTART_TEST_FROM,
            );
            poller
                .handle_self_handoff_switch(&app, &path, &msg, false)
                .await
                .unwrap();
        }
        let lease = app.pending_clear().legacy_lease(sid).unwrap();
        std::fs::write(root.join("SELF-FORGET.md"), "untouched").unwrap();
        assert!(request(&app, root, token, "already_queued", 30)
            .await
            .is_none());
        assert_eq!(count_forget_archives(root), 0);
        assert!(app.purge_required().legacy_timing(sid).is_none());
        assert!(app.pending_clear().release(&lease));
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_waits_on_both_writers_and_finishes_enters_after_deadline() {
    let run = LegacyRun::new().await;
    let mut owner = run.queue(1, 0).await;
    let mut successor = run.next(run.sid);
    let reset = run.writer().await;
    run.blocked(&mut owner, 0).await;
    assert!(run.writes().is_empty());
    pending(&mut successor);
    drop(reset);
    run.reset(&mut owner).await;
    let continuation = run.writer().await;
    run.blocked(&mut owner, 500).await;
    let archived = run.archive();
    advance(Duration::from_millis(3_599_000)).await;
    pending(&mut owner);
    pending(&mut successor);
    assert_eq!(run.writes().len(), 3);
    drop(continuation);
    pending(&mut owner);
    let bytes = run.writes();
    assert_eq!(bytes.len(), 4);
    assert!(String::from_utf8_lossy(&bytes[3])
        .contains(archived.file_name().unwrap().to_str().unwrap()));
    advance(Duration::from_millis(1500)).await;
    pending(&mut owner);
    pending(&mut successor);
    assert_eq!(run.marks(), [LegacyMark::Cleared]);
    owner.await;
    assert!(futures::poll!(successor).is_ready());
    let bytes = run.writes();
    assert_eq!(bytes.len(), 6);
    for i in [1, 2, 4, 5] {
        assert_eq!(bytes[i], b"\r");
    }
    assert_eq!(run.marks(), [LegacyMark::Cleared, LegacyMark::Content]);
    assert_eq!(run.archive(), archived);
    assert!(issue_3189_warnings(&run.app).is_empty());
    run.captured(None);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_no_idle_credit_during_reset_or_after_activity() {
    let run = LegacyRun::new().await;
    let mut owner = run.queue(20, 10).await;
    pending(&mut owner);
    advance(Duration::from_secs(7)).await;
    pending(&mut owner);
    *run.hooks.sample.lock().unwrap() = Some(|_| Sample::Idle(Duration::from_secs(3), None));
    advance(Duration::from_secs(3)).await;
    pending(&mut owner);
    assert!(run.writes().is_empty());
    *run.hooks.sample.lock().unwrap() = Some(settled);
    let writer = run.writer().await;
    run.blocked(&mut owner, 7000).await;
    drop(writer);
    run.reset(&mut owner).await;
    advance(Duration::from_millis(500)).await;
    pending(&mut owner);
    let writer = run.writer().await;
    run.blocked(&mut owner, 10000).await;
    let archive = run.archive();
    *run.hooks.row.lock().unwrap() = Some(|r| r.waiting_for_input = false);
    advance(Duration::from_millis(500)).await;
    pending(&mut owner);
    *run.hooks.row.lock().unwrap() = None;
    drop(writer);
    pending(&mut owner);
    drop(run.writer().await);
    assert_eq!(run.writes().len(), 3);
    advance(Duration::from_millis(9999)).await;
    pending(&mut owner);
    assert_eq!(run.writes().len(), 3);
    advance(Duration::from_millis(1)).await;
    pending(&mut owner);
    assert_eq!(run.writes().len(), 4);
    owner.await;
    assert_eq!(archive, run.archive());
    assert_eq!(run.writes().len(), 6);
}
