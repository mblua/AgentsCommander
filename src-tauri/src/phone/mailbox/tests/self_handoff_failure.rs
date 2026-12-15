use super::*;
use crate::phone::mailbox::handoff::SELF_HANDOFF_FLAVOR_SWITCH;
use crate::phone::mailbox::self_handoff::failure::{
    consume_outcome, retry_notice, NoticeDelivery, SelfHandoffFailure, SelfHandoffOutcome,
    CONTINUATION_FAILURE,
};

fn failure_fixture(id: Uuid) -> SelfHandoffFailure {
    SelfHandoffFailure {
        action: "self-handoff-and-clear",
        attempt: Uuid::new_v4(),
        original: id,
        current: Some(id),
        root: PathBuf::from("root"),
        continuation: false,
        reason: "original failure".into(),
        forgotten: false,
    }
}

fn locked_codex_replica(root: &Path) -> (PathBuf, PathBuf) {
    let project = root.join("project");
    let matrix = project.join(".ac/_agent_dev-rust");
    let replica = project.join(".ac/room-1-test/__agent_dev-rust");
    std::fs::create_dir_all(&matrix).unwrap();
    std::fs::create_dir_all(&replica).unwrap();
    std::fs::write(matrix.join("Role.md"), "# Test").unwrap();
    std::fs::write(
        replica.join("config.json"),
        serde_json::json!({
            "identity": "../../_agent_dev-rust",
            "tooling": { "currentCodingAgent": "codex", "profile": "A", "selectionLocked": true }
        })
        .to_string(),
    )
    .unwrap();
    (project, replica)
}

fn assert_locked_persist_reports(
    reports: &[SelfHandoffFailure],
    locked: bool,
    reason: &str,
    id: Uuid,
    replica: &Path,
    notes: &[u8],
) {
    if locked {
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].reason, reason);
        assert!(!reports[0].continuation);
        assert_eq!(reports[0].current, Some(id));
        assert_eq!(
            std::fs::read(replica.join("SELF-HANDOFF.md")).unwrap(),
            notes
        );
        assert!(!replica.join("self-clear").exists());
    } else {
        assert!(reports.is_empty());
        assert!(!replica.join("SELF-HANDOFF.md").exists());
        assert!(replica.join("self-clear").is_dir());
    }
}

fn unlock_replica_selection(settings: &AppSettings, replica: &Path) {
    let expected = crate::config::coding_agent_profiles::read_replica_selection_state(replica)
        .expectation()
        .unwrap();
    crate::config::coding_agent_profiles::clear_replica_selection_lock(
        settings, replica, &expected,
    )
    .unwrap();
}

#[tokio::test]
async fn issue_3189_locked_persist_retains_and_reports() {
    let id = Uuid::new_v4();
    let new_id = Uuid::new_v4();
    let pending = Arc::new(crate::PendingSelfClear::default());
    let root = tempfile::tempdir().unwrap();
    let (project, replica) = locked_codex_replica(root.path());
    let settings = AppSettings {
        project_paths: vec![project.to_string_lossy().into()],
        agents: vec![wake_agent("codex", "Codex", "codex")],
        ..AppSettings::default()
    };
    let reason = crate::config::coding_agent_profiles::set_replica_coding_agent_selection(
        &settings, &replica, "codex", "B",
    )
    .unwrap_err();
    assert!(reason.contains("unlock it or use a reviewed force"));
    let notes = b"original handoff bytes\r\n";
    std::fs::write(replica.join("SELF-HANDOFF.md"), notes).unwrap();
    for locked in [true, false] {
        if !locked {
            unlock_replica_selection(&settings, &replica);
        }
        let settings = settings.clone();
        assert!(pending.seed_legacy(id));
        let reports = Arc::new(Mutex::new(Vec::new()));
        let seen = reports.clone();
        let clean = pending.clone();
        let driver = MailboxPoller::drive_self_switch_after_sustained_idle(
            id,
            replica.clone(),
            "codex".into(),
            "B".into(),
            None,
            SELF_HANDOFF_FLAVOR_SWITCH,
            pending.clone(),
            Duration::ZERO,
            Duration::ZERO,
            Duration::from_secs(1),
            |_| async { (true, true) },
            move |cwd, agent, profile| {
                let settings = settings.clone();
                async move {
                    crate::config::coding_agent_profiles::set_replica_coding_agent_selection(
                        &settings, &cwd, &agent, &profile,
                    )
                }
            },
            move |_, _, _| async move {
                assert!(!locked);
                Ok(new_id.to_string())
            },
            move |_, _| async move {
                assert!(!locked);
                Ok(())
            },
            move |_, _| async move {
                assert!(!locked);
            },
        );
        consume_outcome(driver, move |failure| async move {
            assert!(clean.is_empty());
            let _turn = tokio::time::timeout(
                Duration::from_secs(1),
                crate::session::selection::acquire_selection_operation_turn(),
            )
            .await
            .unwrap()
            .unwrap();
            seen.lock().unwrap().push(failure);
        })
        .await;
        let reports = reports.lock().unwrap();
        assert_locked_persist_reports(&reports, locked, &reason, id, &replica, notes);
    }
}

#[tokio::test]
async fn issue_3189_report_after_cleanup() {
    let id = Uuid::new_v4();
    let pending = Arc::new(crate::PendingSelfClear::default());
    assert!(pending.seed_legacy(id));
    let driver = MailboxPoller::drive_self_switch_after_sustained_idle(
        id,
        PathBuf::from("unused"),
        "codex".into(),
        "A".into(),
        None,
        SELF_HANDOFF_FLAVOR_SWITCH,
        pending.clone(),
        Duration::ZERO,
        Duration::ZERO,
        Duration::from_secs(1),
        |_| async { (true, true) },
        |_, _, _| async { Err("locked".into()) },
        |_, _, _| async { panic!("restart on persist failure") },
        |_, _| async { panic!("inject on persist failure") },
        |_, _| async {},
    );
    consume_outcome(driver, |failure| async move {
        assert_eq!(failure.reason, "locked");
        assert!(pending.is_empty());
        let _turn = tokio::time::timeout(
            Duration::from_secs(1),
            crate::session::selection::acquire_selection_operation_turn(),
        )
        .await
        .unwrap()
        .unwrap();
    })
    .await;
}

#[tokio::test]
async fn issue_3189_clear_failure_reports_and_abandon_each_leg() {
    for mode in 0..5 {
        let id = Uuid::new_v4();
        let pending = Arc::new(crate::PendingSelfClear::default());
        assert!(pending.seed_legacy(id));
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("SELF-HANDOFF.md"), "notes").unwrap();
        let mut ticks = 0;
        let mut injections = 0;
        let outcome = super::self_clear::drive_fixture(
            id,
            "/clear",
            root.path().into(),
            pending.clone(),
            None,
            Duration::ZERO,
            Duration::ZERO,
            Duration::from_secs(1),
            move |_| {
                ticks += 1;
                async move { (mode != 1 && !(mode == 2 && ticks > 1), true) }
            },
            move |_, _| {
                injections += 1;
                async move {
                    if mode == 0 || (mode == 3 && injections > 1) {
                        Err("write failed".into())
                    } else {
                        Ok(())
                    }
                }
            },
            |_, _| async {},
        )
        .await;
        assert!(pending.is_empty());
        match outcome {
            SelfHandoffOutcome::Failed(f) => {
                assert!(mode < 4);
                assert_eq!(f.continuation, mode == 2 || mode == 3);
                assert_eq!(f.current, Some(id));
                if mode == 0 {
                    assert_eq!(f.reason, "write failed");
                }
            }
            SelfHandoffOutcome::Completed => assert_eq!(mode, 4),
        }
    }
}

#[tokio::test]
async fn issue_3189_respawn_failures_and_success_both_flavors() {
    use crate::phone::mailbox::handoff::SELF_HANDOFF_FLAVOR_RESTART;
    for flavor in [SELF_HANDOFF_FLAVOR_SWITCH, SELF_HANDOFF_FLAVOR_RESTART] {
        for mode in 0..6 {
            let id = Uuid::new_v4();
            let new_id = Uuid::new_v4();
            let pending = Arc::new(crate::PendingSelfClear::default());
            assert!(pending.seed_legacy(id));
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("SELF-HANDOFF.md"), "notes").unwrap();
            let mut ticks = 0;
            let outcome = MailboxPoller::drive_self_switch_after_sustained_idle(
                id,
                root.path().into(),
                "codex".into(),
                "A".into(),
                None,
                flavor,
                pending.clone(),
                Duration::ZERO,
                Duration::ZERO,
                Duration::from_secs(1),
                move |_| {
                    ticks += 1;
                    async move { (mode != 2 && !(mode == 3 && ticks > 1), true) }
                },
                |_, _, _| async { Ok(()) },
                move |_, _, _| async move {
                    if mode == 0 {
                        Err("restart failed".into())
                    } else if mode == 1 {
                        Ok("malformed UUID".into())
                    } else {
                        Ok(new_id.to_string())
                    }
                },
                move |_, _| async move {
                    if mode == 5 {
                        Err("phase-2 write failed".into())
                    } else {
                        Ok(())
                    }
                },
                |_, _| async {},
            )
            .await;
            assert!(pending.is_empty());
            match outcome {
                SelfHandoffOutcome::Completed => assert_eq!(mode, 4),
                SelfHandoffOutcome::Failed(f) => {
                    assert_ne!(mode, 4);
                    assert_eq!(f.continuation, mode == 3 || mode == 5);
                    assert_eq!(
                        f.current,
                        match mode {
                            1 => None,
                            3 | 5 => Some(new_id),
                            _ => Some(id),
                        }
                    );
                    if mode == 5 {
                        assert_eq!(f.reason, CONTINUATION_FAILURE);
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn issue_3189_retry_pending_cancels() {
    let pending = Arc::new(AtomicBool::new(false));
    let mut calls = 0;
    let status = retry_notice(
        Duration::ZERO,
        Duration::from_secs(1),
        || pending.load(Ordering::SeqCst),
        || {
            calls += 1;
            pending.store(true, Ordering::SeqCst);
            async { Err(NoticeDelivery::Failed("defer".into())) }
        },
        |error| error == "defer",
        "cancelled",
    )
    .await;
    assert_eq!(status, NoticeDelivery::Cancelled);
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn issue_3189_retry_unknown_error_stops() {
    let mut calls = 0;
    let status = retry_notice(
        Duration::ZERO,
        Duration::from_secs(1),
        || false,
        || {
            calls += 1;
            async { Err(NoticeDelivery::Failed("unknown error".into())) }
        },
        |error| error.starts_with("defer"),
        "cancelled",
    )
    .await;
    assert_eq!(calls, 1);
    assert_eq!(status, NoticeDelivery::Failed("unknown error".into()));
}

#[tokio::test(start_paused = true)]
async fn issue_3189_retry_deadline_caps() {
    let window = Duration::from_millis(20);
    let started = tokio::time::Instant::now();
    let mut starts = Vec::new();
    let status = tokio::time::timeout(
        Duration::from_secs(1),
        retry_notice(
            Duration::from_millis(5),
            window,
            || false,
            || {
                starts.push(tokio::time::Instant::now().duration_since(started));
                async { Err(NoticeDelivery::Failed("defer".into())) }
            },
            |_| true,
            "cancelled",
        ),
    )
    .await
    .expect("deadline must exhaust finitely");
    assert!(!starts.is_empty());
    assert_eq!(starts, [0, 5, 10, 15].map(Duration::from_millis));
    assert!(starts.iter().all(|elapsed| *elapsed < window));
    assert_eq!(status, NoticeDelivery::Exhausted);
    let mut attempted = false;
    assert_eq!(
        retry_notice(
            Duration::ZERO,
            Duration::ZERO,
            || false,
            || {
                attempted = true;
                async { Ok(()) }
            },
            |_| false,
            "cancelled"
        )
        .await,
        NoticeDelivery::Exhausted
    );
    assert!(!attempted);
}

#[tokio::test]
async fn issue_3189_retry_historical_after_completed_clear() {
    let failure = failure_fixture(Uuid::new_v4());
    let old_attempt = failure.attempt;
    let later_attempt = Uuid::new_v4();
    let pending = Arc::new(crate::PendingSelfClear::default());
    let later_id = failure.original;
    let later_pending = pending.clone();
    let later_root = tempfile::tempdir().unwrap();
    std::fs::write(later_root.path().join("SELF-HANDOFF.md"), "later notes").unwrap();
    let mut calls = 0;
    let text = Arc::new(Mutex::new(String::new()));
    let delivered = text.clone();
    let status = retry_notice(
        Duration::from_millis(1),
        Duration::from_secs(1),
        || pending.contains(later_id),
        || {
            calls += 1;
            let pending = later_pending.clone();
            let root = later_root.path().to_path_buf();
            let delivered = delivered.clone();
            let message = failure.message("2026-10-27T04:00:00Z");
            async move {
                if calls == 1 {
                    assert!(pending.seed_legacy(later_id));
                    let outcome = super::self_clear::drive_fixture(
                        later_id,
                        "/clear",
                        root,
                        pending.clone(),
                        None,
                        Duration::ZERO,
                        Duration::ZERO,
                        Duration::from_secs(1),
                        |_| async { (true, true) },
                        |_, _| async { Ok(()) },
                        |_, _| async {},
                    )
                    .await;
                    assert_eq!(outcome, SelfHandoffOutcome::Completed);
                    assert!(pending.is_empty());
                    Err(NoticeDelivery::Failed("defer".into()))
                } else {
                    *delivered.lock().unwrap() = message;
                    Ok(())
                }
            }
        },
        |error| error == "defer",
        "cancelled",
    )
    .await;
    assert_eq!(status, NoticeDelivery::Delivered);
    assert_eq!(calls, 2);
    let text = text.lock().unwrap();
    assert!(text.contains(&old_attempt.to_string()));
    assert!(!text.contains(&later_attempt.to_string()));
    assert!(text.contains("it is not the status of a later operation"));
    assert!(text.contains("if no later attempt superseded it, retry"));
}

fn assert_cap_failure(
    outcome: SelfHandoffOutcome,
    second_leg: bool,
    expected_current: Uuid,
    pending: &crate::PendingSelfClear,
    root: &Path,
) {
    let SelfHandoffOutcome::Failed(failure) = outcome else {
        panic!("cap must report failure");
    };
    assert_eq!(failure.continuation, second_leg);
    assert_eq!(failure.current, Some(expected_current));
    if failure.action == SELF_CLEAR_ACTION && !second_leg {
        assert_eq!(failure.reason, "queue_expired");
    } else {
        assert!(failure.reason.contains("MAX_DEFER cap"));
    }
    assert!(pending.is_empty());
    assert_eq!(
        std::fs::read(root.join("SELF-HANDOFF.md")).unwrap(),
        b"cap notes"
    );
    assert!(!root.join("self-clear").exists());
}

#[tokio::test]
async fn issue_3189_cap_each_leg_all_actions() {
    use crate::phone::mailbox::handoff::SELF_HANDOFF_FLAVOR_RESTART;
    for action in 0..3 {
        for second_leg in [false, true] {
            let id = Uuid::new_v4();
            let new_id = Uuid::new_v4();
            let pending = Arc::new(crate::PendingSelfClear::default());
            assert!(pending.seed_legacy(id));
            let phase_complete = Arc::new(AtomicBool::new(false));
            let phase_seen = phase_complete.clone();
            let session_state = move |_| {
                let delay = second_leg && phase_seen.load(Ordering::SeqCst);
                async move {
                    if delay {
                        tokio::time::sleep(Duration::from_millis(1100)).await;
                    }
                    (true, true)
                }
            };
            let cap = Duration::from_secs(u64::from(second_leg));
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("SELF-HANDOFF.md"), "cap notes").unwrap();
            let outcome = if action == 0 {
                super::self_clear::drive_fixture(
                    id,
                    "/clear",
                    root.path().into(),
                    pending.clone(),
                    None,
                    Duration::ZERO,
                    Duration::ZERO,
                    cap,
                    session_state,
                    move |_, _| {
                        phase_complete.store(true, Ordering::SeqCst);
                        async { Ok(()) }
                    },
                    |_, _| async {},
                )
                .await
            } else {
                let flavor = if action == 1 {
                    SELF_HANDOFF_FLAVOR_SWITCH
                } else {
                    SELF_HANDOFF_FLAVOR_RESTART
                };
                MailboxPoller::drive_self_switch_after_sustained_idle(
                    id,
                    root.path().into(),
                    "codex".into(),
                    "A".into(),
                    None,
                    flavor,
                    pending.clone(),
                    Duration::ZERO,
                    Duration::ZERO,
                    cap,
                    session_state,
                    |_, _, _| async { Ok(()) },
                    move |_, _, _| {
                        phase_complete.store(true, Ordering::SeqCst);
                        async move { Ok(new_id.to_string()) }
                    },
                    |_, _| async { Ok(()) },
                    |_, _| async {},
                )
                .await
            };
            let expected_current = if second_leg && action != 0 {
                new_id
            } else {
                id
            };
            assert_cap_failure(outcome, second_leg, expected_current, &pending, root.path());
        }
    }
}

fn reserve_plain_for_phase(pending: &crate::PendingSelfClear, id: Uuid, phase: usize) {
    use crate::session::maintenance::{PlainIdentity, PlainReservation};
    if phase == 0 {
        return;
    }
    let owner = PlainIdentity {
        session_id: id,
        request_id: Uuid::new_v4(),
        action: "self-clear".into(),
        requested_by: "test".into(),
    };
    let PlainReservation::New(lease) = pending.reserve_plain(owner) else {
        panic!("expected fresh Plain reservation");
    };
    if phase == 2 {
        pending.arm_plain(&lease).unwrap();
    }
}

fn assert_missing_lease_failure(
    outcome: SelfHandoffOutcome,
    action: &str,
    driver: &str,
    id: Uuid,
    root: &Path,
) {
    let SelfHandoffOutcome::Failed(failure) = outcome else {
        panic!("missing lease must report failure");
    };
    assert_eq!(failure.action, action);
    assert!(!failure.attempt.is_nil());
    assert_eq!(failure.original, id);
    assert_eq!(failure.current, Some(id));
    assert_eq!(failure.root, root);
    assert!(!failure.continuation);
    assert!(!failure.forgotten);
    assert_eq!(
        failure.reason,
        format!("{driver} driver missing legacy reservation for {id}")
    );
}

#[tokio::test]
async fn missing_legacy_lease_reports_failure_without_driver_effects() {
    use crate::phone::mailbox::handoff::SELF_HANDOFF_FLAVOR_RESTART;
    for mode in 0..3 {
        for phase in 0..3 {
            let pending = Arc::new(crate::PendingSelfClear::default());
            let id = Uuid::new_v4();
            let other = Uuid::new_v4();
            let other_lease = pending.reserve_legacy(other).unwrap();
            reserve_plain_for_phase(&pending, id, phase);
            let root = tempfile::tempdir().unwrap();
            let state = |_| -> std::future::Ready<(bool, bool)> { panic!("state callback") };
            let inject =
                |_, _| -> std::future::Ready<Result<(), String>> { panic!("inject callback") };
            let boundary = |_, _| -> std::future::Ready<()> { panic!("boundary callback") };
            let delay = Duration::from_secs(60);
            let flavor = if mode == 2 {
                SELF_HANDOFF_FLAVOR_RESTART
            } else {
                SELF_HANDOFF_FLAVOR_SWITCH
            };
            let outcome = if mode == 0 {
                super::self_clear::drive_fixture(
                    id,
                    "/clear",
                    root.path().into(),
                    pending.clone(),
                    None,
                    delay,
                    delay,
                    delay,
                    state,
                    inject,
                    boundary,
                )
                .await
            } else {
                MailboxPoller::drive_self_switch_after_sustained_idle(
                    id,
                    root.path().into(),
                    "codex".into(),
                    "A".into(),
                    None,
                    flavor,
                    pending.clone(),
                    delay,
                    delay,
                    delay,
                    state,
                    |_, _, _| -> std::future::Ready<Result<(), String>> {
                        panic!("persist callback")
                    },
                    |_, _, _| -> std::future::Ready<Result<String, String>> {
                        panic!("restart callback")
                    },
                    inject,
                    boundary,
                )
                .await
            };
            let action = if mode == 0 {
                SELF_CLEAR_ACTION
            } else {
                flavor.action
            };
            let driver = if mode == 0 { "clear" } else { "switch" };
            assert_missing_lease_failure(outcome, action, driver, id, root.path());
            assert_eq!(pending.legacy_lease(other), Some(other_lease));
            assert_eq!(pending.contains(id), phase != 0);
            assert_eq!(pending.len(), 1 + usize::from(phase != 0));
            assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
        }
    }
}

use super::handle_self::{pending, LegacyRun};
use crate::phone::mailbox::host::LegacyMark::{Cleared, Content};
use crate::phone::mailbox::poller::{Sample, Timing};
use crate::pty::inject::InjectionHost;
use tokio::time::advance;

fn replace_route(run: &LegacyRun) {
    let routes = run.app.routes().lock().unwrap();
    let kind = crate::pty::backend::SessionBackendKind::LocalProcess;
    routes.remove_route_if_kind(run.sid, kind);
    routes.record_route(run.sid, kind);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_expiry_wins_release_stale_route_and_cancel() {
    for mode in 0..4 {
        let run = LegacyRun::new().await;
        let mut owner = run.queue(1, 0).await;
        let mut next = run.next(run.sid);
        let mut writer = Some(run.writer().await);
        run.blocked(&mut owner, 0).await;
        pending(&mut next);
        advance(Duration::from_secs(1)).await;
        if mode == 2 {
            replace_route(&run);
        }
        if mode == 3 {
            run.hooks.cancel.notify_one();
        }
        if mode != 0 {
            drop(writer.take());
        }
        assert!(futures::poll!(owner).is_ready());
        run.captured(None);
        assert!(futures::poll!(next).is_ready());
        let warnings = issue_3189_warnings(&run.app);
        assert_eq!(warnings.len(), 1);
        let id = warnings[0].key.split(':').nth(2).unwrap();
        assert_eq!(
            read_response_json(run.root.path(), id).unwrap()["status"],
            "queued"
        );
        assert_eq!(
            warnings[0].key,
            format!("self-handoff:queue_expired:{id}:{}", run.sid)
        );
        drop(writer);
        assert_eq!(run.backend.attempts.load(Ordering::SeqCst), 0);
        assert!(run.marks().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_cancel_exit_and_authority_loss_without_deadline() {
    for second in [false, true] {
        for mode in 0..7 {
            let run = LegacyRun::new().await;
            let mut owner = run.queue(0, 0).await;
            if second {
                run.reset(&mut owner).await;
            }
            let writer = run.writer().await;
            run.blocked(&mut owner, if second { 500 } else { 0 }).await;
            let manager = run.app.sessions().read().await.clone();
            match mode {
                0 => run.hooks.cancel.notify_one(),
                1 => {
                    manager.destroy_session(run.sid).await.unwrap();
                }
                2 => {
                    manager.mark_exited(run.sid, 0).await;
                }
                3 => *run.hooks.row.lock().unwrap() = Some(|r| r.token = Uuid::new_v4()),
                4 => {
                    *run.hooks.row.lock().unwrap() =
                        Some(|r| r.created_at += chrono::Duration::seconds(1))
                }
                5 => *run.hooks.row.lock().unwrap() = Some(|r| r.shell = "pi".into()),
                _ => replace_route(&run),
            }
            advance(Duration::from_millis(500)).await;
            if second && mode == 0 {
                pending(&mut owner);
                *run.hooks.row.lock().unwrap() = Some(|r| r.token = Uuid::new_v4());
                drop(writer);
            } else {
                assert!(futures::poll!(&mut owner).is_ready());
                drop(writer);
                assert_eq!(run.writes().len(), if second { 3 } else { 0 });
                run.captured(None);
                assert!(futures::poll!(run.next(run.sid)).is_ready());
                assert!(run.root.path().join("SELF-HANDOFF.md").exists());
                continue;
            }
            owner.await;
            assert_eq!(run.writes().len(), 3);
            assert_eq!(run.marks(), [Cleared]);
            run.captured(None);
            assert_eq!(issue_3189_warnings(&run.app).len(), 2);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_stale_writer_error_before_deadline_is_final() {
    let run = LegacyRun::new().await;
    let mut owner = run.queue(1, 0).await;
    let writer = run.writer().await;
    run.blocked(&mut owner, 0).await;
    replace_route(&run);
    drop(writer);
    assert!(futures::poll!(owner).is_ready());
    advance(Duration::from_secs(1)).await;
    let warnings = issue_3189_warnings(&run.app);
    assert!(warnings
        .iter()
        .any(|w| w.message.contains("stale_pty_route")));
    assert!(warnings.iter().all(|w| !w.key.contains("queue_expired")));
    assert!(run.writes().is_empty());
    run.captured(None);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_continuation_timeout_or_write_failure_restores_before_notice() {
    for mode in 0..3 {
        let run = LegacyRun::new().await;
        let mut owner = run.queue(0, 0).await;
        run.reset(&mut owner).await;
        let writer = run.writer().await;
        run.blocked(&mut owner, 500).await;
        let archive = run.archive();
        let root = run.root.path().join("SELF-HANDOFF.md");
        let mut next = run.next(run.sid);
        if mode == 1 {
            std::fs::write(&root, "new").unwrap();
        }
        if mode == 2 {
            *run.backend.fail_at.lock().unwrap() = Some(3);
            drop(writer);
            pending(&mut owner);
        } else {
            advance(Duration::from_millis(3_599_500)).await;
            pending(&mut owner);
            assert_eq!(run.writes().len(), 3);
            assert_eq!(run.marks(), [Cleared]);
            drop(writer);
        }
        pending(&mut next);
        run.captured(None);
        let original = "resume notes for the test";
        if mode == 1 {
            assert_eq!(std::fs::read_to_string(root).unwrap(), "new");
            assert_eq!(std::fs::read_to_string(archive).unwrap(), original);
        } else {
            assert_eq!(std::fs::read_to_string(root).unwrap(), original);
            assert!(!archive.exists());
        }
        let warnings = issue_3189_warnings(&run.app);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("stage continuation"));
        assert!(!warnings[0].key.contains("queue_expired"));
        owner.await;
        assert!(futures::poll!(next).is_ready());
        let bytes = run.writes();
        assert_eq!(bytes.len(), 6);
        assert!(bytes[3].starts_with(b"[AgentsCommander self-handoff failure]"));
        assert_eq!(run.marks(), [Cleared, Content]);
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_competitive_restore_preserves_both_versions() {
    let run = LegacyRun::new().await;
    let root = run.root.path();
    let source = root.join("SELF-HANDOFF.md");
    let archive = root.join("archived");
    std::fs::rename(&source, &archive).unwrap();
    assert!(!super::super::settle::restore_handoff(
        root,
        &archive,
        "clear",
        || {
            std::fs::write(&source, "replacement").unwrap();
        }
    ));
    assert_eq!(
        std::fs::read_to_string(archive).unwrap(),
        "resume notes for the test"
    );
    assert_eq!(std::fs::read_to_string(source).unwrap(), "replacement");
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_diagnostic_holds_head_and_releases_only_its_capture() {
    use crate::config::settings::{BlockingMenuConfig, BlockingMenuEntry};
    use crate::pty::watchers::frame::LogicalRow;
    let run = LegacyRun::new().await;
    let mut a = run.queue(1, 0).await;
    let menu = InjectionHost::menu(&run.app).unwrap();
    let entry = BlockingMenuEntry::Valid(BlockingMenuConfig {
        pattern: "trust".into(),
        notification: "dialog".into(),
        enabled: true,
        captured_against: None,
    });
    let row = LogicalRow {
        text: "trust".into(),
        start: 0,
        end: 0,
    };
    assert!(
        menu.evaluate_logical_rows(run.sid, &[row], &[entry])
            .is_blocked
    );
    pending(&mut a);
    run.captured(None);
    menu.evaluate_logical_rows(run.sid, &[], &[]);
    let writer = run.writer().await;
    run.blocked(&mut a, 1000).await;
    let mut b = run.queue(0, 1).await;
    run.duplicate(1).await;
    pending(&mut b);
    drop(writer);
    pending(&mut b);
    assert!(run.writes().is_empty());
    a.await;
    run.captured(Some(Timing::seconds(0, 1)));
    pending(&mut b);
    assert!(run.writes().is_empty());
    advance(Duration::from_secs(1)).await;
    run.reset(&mut b).await;
    b.await;
    assert_eq!(run.writes().len(), 6);
    run.captured(None);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_notice_mark_failure_keeps_primary_diagnostic() {
    for revoke in [true, false] {
        let mut run = LegacyRun::new().await;
        let hooks = Arc::get_mut(&mut run.hooks).unwrap();
        hooks.fail = (!revoke).then_some(Content);
        hooks.revoke_after = revoke.then_some(Content);
        *run.backend.fail_at.lock().unwrap() = Some(0);
        let mut owner = run.queue(0, 0).await;
        let mut next = run.next(run.sid);
        pending(&mut owner);
        pending(&mut next);
        owner.await;
        assert!(futures::poll!(next).is_ready());
        let warnings = issue_3189_warnings(&run.app);
        assert_eq!(warnings.len(), 2);
        let primary = warnings
            .iter()
            .find(|w| w.key.ends_with(":failure"))
            .unwrap();
        assert!(primary.message.contains("scripted write rejection"));
        let attempt = primary.key.strip_suffix(":failure").unwrap();
        assert!(warnings
            .iter()
            .any(|w| w.key == format!("{attempt}:notice-mark")));
        assert_eq!(run.writes().len(), 3);
        assert_eq!(run.marks(), [Content]);
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_writer_retry_retains_deadline_and_position() {
    for mode in 0..4 {
        let run = LegacyRun::new().await;
        let mut owner = run.queue(13, 10).await;
        let writer = run.writer().await;
        let mut next = run.next(run.sid);
        pending(&mut owner);
        run.blocked(&mut owner, 10000).await;
        match mode {
            0 => *run.hooks.sample.lock().unwrap() = Some(|_| Sample::Busy),
            1 => *run.hooks.sample.lock().unwrap() = Some(|_| Sample::Contended),
            2 => *run.hooks.sample.lock().unwrap() = None,
            _ => {
                *run.hooks.sample.lock().unwrap() =
                    Some(|_| Sample::Idle(Duration::MAX, Some(Duration::from_secs(4))))
            }
        }
        drop(writer);
        pending(&mut owner);
        pending(&mut next);
        assert!(futures::poll!(std::pin::pin!(run.writer())).is_ready());
        assert!(run.writes().is_empty());
        *run.hooks.sample.lock().unwrap() = Some(|_| Sample::Idle(Duration::MAX, None));
        advance(Duration::from_millis(500)).await;
        pending(&mut owner);
        if mode == 1 {
            assert_eq!(run.writes(), [b"/clear".to_vec()]);
        } else {
            advance(Duration::from_millis(2500)).await;
            assert!(futures::poll!(owner).is_ready());
            assert!(run.writes().is_empty());
            assert!(futures::poll!(next).is_ready());
            run.captured(None);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_handoff_zero_still_needs_mirror() {
    let run = LegacyRun::new().await;
    let mut owner = run.queue(0, 0).await;
    *run.hooks.row.lock().unwrap() = Some(|r| r.waiting_for_input = false);
    pending(&mut owner);
    advance(Duration::from_secs(60)).await;
    pending(&mut owner);
    assert!(run.writes().is_empty());
    *run.hooks.row.lock().unwrap() = None;
    advance(Duration::from_millis(500)).await;
    run.reset(&mut owner).await;
    owner.await;
    assert_eq!(run.writes().len(), 6);
}
