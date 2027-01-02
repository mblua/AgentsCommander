//! Blocker-notice race, guard, hold, write-failure, barrier, and privacy-seam
//! proofs (Suite B).

use super::super::super::native_fixture::{test_busy, PortTestBackend};
use super::super::closing::exact;
use super::super::{complete_isolated, run_isolated};
use super::{
    assert_barrier_untouched, assert_no_privacy_leaks, diag_records, inject_lines,
    install_notice_logger, run_cases, NoticeHarness,
};
use crate::config::activity_log::ActivityCoalescer;
use crate::config::sessions_persistence::register_published_carrier;
use crate::config::settings::{BlockingMenuConfig, BlockingMenuEntry, SettingsState};
use crate::errors::AppError;
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::pty::context_scrape::ScreenRowsRead;
use crate::pty::inject::host::InjectionHost;
use crate::pty::inject::{
    inject_blocker_notice, inject_text_into_session, reset_seam_observation_entry_count,
    seam_observation_entry_count, BlockedCloseTarget,
};
use crate::pty::manager::{
    BackendWriteAuthority, PtyAuthorityRouteProof, PtyManager, ResponseDeliveryProof,
    ResponseRouteIdentity, ReturnDeliveryProof,
};
use crate::pty::menu_guard::MenuGuard;
use crate::pty::response_close::{Blocker, DetachedWork};
use crate::pty::watchers::frame::LogicalRow;
use crate::session::manager::{acquire_carrier_mutation_permit, SessionManager};
use crate::session::selection::forget_response_close_registration;
use crate::session::selection::response_close::ResponseEffectRegistry;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;
use uuid::Uuid;

const PREFIX: &str =
    "commands::session::selection_executor::tests::protected_carrier::blocker_notice::races::";
const ROW_SENTINEL: &str = "ROW_SENTINEL_PRIVATE_5912";

fn sample_blocker() -> Blocker {
    Blocker {
        pid: 42,
        start: 7,
        label: "codebase-memory-mcp",
    }
}

async fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "wait_until deadline exceeded");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn blocker_target(h: &NoticeHarness, blocker: Blocker, count: usize) -> BlockedCloseTarget {
    let row = h.session(h.member.session_id).await;
    BlockedCloseTarget {
        member: h.member.clone(),
        selection_nonce: Uuid::new_v4(),
        shell: row.shell,
        agent_id: row.agent_id,
        blocker,
        count,
    }
}

async fn swap_member_successor(
    h: &NoticeHarness,
    arm_policy: bool,
    deliver_due: bool,
) -> ResponseRouteIdentity {
    let id = h.member.session_id;
    let old_gen = {
        let pty = h.f.native.pty.lock().unwrap();
        let (cwd_id, replica_id, old_gen) = pty.route_identities(id).unwrap();
        pty.remove_route_if_kind(id, SessionBackendKind::LocalProcess);
        pty.record_route_with_identities(id, SessionBackendKind::LocalProcess, cwd_id, replica_id)
            .unwrap();
        old_gen
    };
    let new_gen = h.tracker.generation(id).unwrap();
    assert!(new_gen > old_gen, "successor must advance route generation");
    let succ = ResponseRouteIdentity {
        generation: new_gen,
        ..h.member.clone()
    };
    let key = arm_policy.then(|| {
        let key = format!("successor:{}", Uuid::new_v4());
        let mut adm = h.tracker.reserve_work(&succ.target, &key).unwrap();
        adm.accept_durable("successor-body").unwrap();
        drop(adm);
        key
    });
    let past = Instant::now() - Duration::from_secs(120);
    h.tracker.register_route(id, new_gen, past);
    h.tracker.publish_manager_row(
        id,
        succ.token,
        new_gen,
        succ.carrier_version,
        true,
        false,
        past,
    );
    h.tracker
        .publish_manager_facts(succ.clone(), true, false, past);
    h.tracker.observe_detector(id, false, past);
    h.tracker.publish_menu(id, Some(false), past);
    h.tracker.publish_hold(id, None, true, past);
    if let Some(key) = key {
        arm_successor_policy(h, &succ, key, past, deliver_due).await;
    }
    succ
}

async fn arm_successor_policy(
    h: &NoticeHarness,
    succ: &ResponseRouteIdentity,
    key: String,
    past: Instant,
    deliver_due: bool,
) {
    let ctx = h
        .tracker
        .reserve_policy_candidate(
            succ.clone(),
            h.leader.clone(),
            key,
            "successor-body".into(),
            past,
        )
        .unwrap();
    h.tracker.mark_request_submitted(&ctx, true);
    let manager = h.f.native.manager.read().await.clone();
    let permit = acquire_carrier_mutation_permit().await;
    manager
        .with_current_carrier_snapshot(&permit, |current| {
            register_published_carrier(&permit, &h.f.carrier, current, |_| {
                h.tracker
                    .register_request(
                        ResponseDeliveryProof {
                            context: ctx,
                            member: succ.clone(),
                            coordinator: h.leader.clone(),
                            published_carrier_version: h.f.carrier.version,
                        },
                        past,
                    )
                    .ok()
            })
        })
        .await
        .expect("successor policy registration must succeed");
    drop(permit);
    forget_response_close_registration(succ.session_id);
    h.f.remember_registration(&h.tracker, succ.clone(), h.leader.clone());
    if deliver_due {
        let ret = h
            .tracker
            .admit_return(
                succ,
                &h.leader,
                format!("succ-ret-{}", Uuid::new_v4()),
                "succ-ret-body".into(),
                past,
            )
            .unwrap();
        h.tracker
            .observe_return_success(ReturnDeliveryProof { context: ret }, past)
            .unwrap();
    }
}

async fn run_queued_guarded_rejection_on<F, Fut>(
    h: NoticeHarness,
    expected_code: &'static str,
    mutate: F,
) where
    F: FnOnce(SessionManager, Uuid) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let id = h.member.session_id;
    let manager = h.f.native.manager.read().await.clone();
    let target = blocker_target(&h, sample_blocker(), 1).await;
    let nonce = target.selection_nonce;

    BlockedCloseTarget::reset_guarded_rejection_for_test();
    let held = PtyManager::acquire_input_writer(&h.f.native.pty, id)
        .await
        .unwrap();
    assert_eq!(h.tracker.test_writer_count(id), 1);

    h.clear_logs();
    let app = h.f.native.app.handle().clone();
    let task = tokio::spawn(async move {
        inject_blocker_notice(&app, target).await;
    });
    wait_until(|| h.tracker.test_writer_count(id) == 2).await;
    assert_eq!(BlockedCloseTarget::take_guarded_rejection_for_test(), None);

    mutate(manager, id).await;
    drop(held);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        BlockedCloseTarget::take_guarded_rejection_for_test(),
        Some(expected_code)
    );
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", nonce);
    exact(&notices[0], "member", id);
    exact(&notices[0], "outcome", expected_code);
    exact(&notices[0], "partial", false);
    assert!(h.backend().written_bytes(id).is_empty());
    assert!(inject_lines(&h.log).is_empty());
    h.finish().await;
}

async fn run_queued_guarded_rejection<F, Fut>(expected_code: &'static str, mutate: F)
where
    F: FnOnce(SessionManager, Uuid) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let h = NoticeHarness::start_codex().await;
    run_queued_guarded_rejection_on(h, expected_code, mutate).await;
}

// ---------------------------------------------------------------------------
// Group 6 — Guarded writer generation swap & 2 s acquisition timeout
// ---------------------------------------------------------------------------

async fn run_guarded_writer_case(timeout_case: bool) {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    let target = blocker_target(&h, sample_blocker(), 1).await;
    let nonce = target.selection_nonce;
    let held = PtyManager::acquire_input_writer(&h.f.native.pty, id)
        .await
        .unwrap();
    assert_eq!(h.tracker.test_writer_count(id), 1);
    h.clear_logs();

    if timeout_case {
        let started = Instant::now();
        inject_blocker_notice(h.f.native.app.handle(), target).await;
        assert!(
            started.elapsed() >= Duration::from_millis(1900),
            "notice acquisition should wait the 2s timeout"
        );
        drop(held);
        let notices = diag_records(&h.log, "child_block_notice");
        assert_eq!(notices.len(), 1, "{notices:?}");
        exact(&notices[0], "nonce", nonce);
        exact(&notices[0], "outcome", "acquire_timeout");
        exact(&notices[0], "partial", false);
        assert!(h.backend().written_bytes(id).is_empty());
        assert!(inject_lines(&h.log).is_empty());
        h.assert_open().await;
    } else {
        let app = h.f.native.app.handle().clone();
        let task = tokio::spawn(async move {
            inject_blocker_notice(&app, target).await;
        });
        wait_until(|| h.tracker.test_writer_count(id) == 2).await;
        let _ = swap_member_successor(&h, false, false).await;
        drop(held);
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        let notices = diag_records(&h.log, "child_block_notice");
        assert_eq!(notices.len(), 1, "{notices:?}");
        exact(&notices[0], "nonce", nonce);
        exact(&notices[0], "outcome", "stale");
        exact(&notices[0], "partial", false);
        assert!(h.backend().written_bytes(id).is_empty());
        assert!(h.f.native.pty.lock().unwrap().has_session(id));
        assert_eq!(h.backend().kill_count(id), 0);
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn guarded_writer_generation_swap_and_timeout() {
    let name = format!("{PREFIX}guarded_writer_generation_swap_and_timeout");
    run_cases(&name, 2, |case| async move {
        match case {
            0 => run_guarded_writer_case(false).await,
            1 => run_guarded_writer_case(true).await,
            _ => unreachable!(),
        }
    })
    .await;
}

// ---------------------------------------------------------------------------
// Group 7 — Direct guarded-check rejections (7 cases)
// ---------------------------------------------------------------------------

async fn assert_direct_target_rejection(
    h: &NoticeHarness,
    target: BlockedCloseTarget,
    expected_code: &'static str,
) {
    let id = target.member.session_id;
    let nonce = target.selection_nonce;
    BlockedCloseTarget::reset_guarded_rejection_for_test();
    h.clear_logs();
    inject_blocker_notice(h.f.native.app.handle(), target).await;
    assert_eq!(BlockedCloseTarget::take_guarded_rejection_for_test(), None);
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", nonce);
    exact(&notices[0], "member", id);
    exact(&notices[0], "outcome", expected_code);
    exact(&notices[0], "partial", false);
    assert!(h.backend().written_bytes(id).is_empty());
}

async fn run_pending_rejection_case() {
    let h = NoticeHarness::start_codex().await;
    let manager = h.f.native.manager.read().await.clone();
    let cwd = h.f.native.cwd.path().to_string_lossy().into_owned();
    let pending_id = manager.insert_pending_session_for_test(cwd).await;
    h.f.native
        .pty
        .lock()
        .unwrap()
        .try_record_route(pending_id, SessionBackendKind::LocalProcess)
        .unwrap();
    let generation = h.tracker.generation(pending_id).unwrap();
    let (token, version) = manager
        .with_response_close_facts(|current| {
            let row = current.rows.iter().find(|r| r.id == pending_id).unwrap();
            (row.token, current.versions[&pending_id])
        })
        .await;
    let member = ResponseRouteIdentity {
        target: h.member.target.clone(),
        session_id: pending_id,
        token,
        generation,
        carrier_version: version,
        backend: SessionBackendKind::LocalProcess,
    };
    let now = Instant::now();
    h.tracker
        .publish_manager_row(pending_id, token, generation, version, false, false, now);
    h.tracker
        .publish_manager_facts(member.clone(), false, false, now);
    let target = BlockedCloseTarget {
        member,
        selection_nonce: Uuid::new_v4(),
        shell: "sh".to_string(),
        agent_id: None,
        blocker: sample_blocker(),
        count: 1,
    };
    assert_direct_target_rejection(&h, target, "pending").await;
    h.finish().await;
}

async fn run_direct_guarded_rejection_case(case: usize) {
    match case {
        0 => {
            // Changed token (precheck) + changed carrier version (guarded writer).
            let h = NoticeHarness::start_codex().await;
            let mut bad_token = blocker_target(&h, sample_blocker(), 1).await;
            bad_token.member.token = Uuid::new_v4();
            assert_direct_target_rejection(&h, bad_token, "stale_token").await;
            run_queued_guarded_rejection_on(h, "stale_version", |manager, id| async move {
                manager
                    .rename_session(id, "renamed-member".to_string())
                    .await
                    .unwrap();
            })
            .await;
        }
        1 => run_pending_rejection_case().await,
        2 => {
            // Missing row under guarded writer.
            run_queued_guarded_rejection("missing_row", |manager, id| async move {
                manager.destroy_session(id).await.unwrap();
            })
            .await;
        }
        3 => {
            // Stale provider / agent_id (mismatched and absent).
            let h = NoticeHarness::start_codex().await;
            let mut other_agent = blocker_target(&h, sample_blocker(), 1).await;
            other_agent.agent_id = Some("claude".to_string());
            assert_direct_target_rejection(&h, other_agent, "agent_changed").await;
            let mut none_agent = blocker_target(&h, sample_blocker(), 1).await;
            none_agent.agent_id = None;
            assert_direct_target_rejection(&h, none_agent, "agent_changed").await;
            h.finish().await;
        }
        4 => {
            // Root (is_root_agent) under guarded writer.
            run_queued_guarded_rejection("role_changed", |manager, id| async move {
                manager.set_is_root_agent(id, true).await;
            })
            .await;
        }
        5 => {
            // Exited status under guarded writer.
            run_queued_guarded_rejection("exited", |manager, id| async move {
                assert!(!manager.mark_exited(id, 0).await);
            })
            .await;
        }
        6 => {
            // Changed shell.
            let h = NoticeHarness::start_codex().await;
            let mut bad_shell = blocker_target(&h, sample_blocker(), 1).await;
            bad_shell.shell = "claude".to_string();
            assert_direct_target_rejection(&h, bad_shell, "shell_changed").await;
            h.finish().await;
        }
        _ => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_guarded_check_rejections() {
    let name = format!("{PREFIX}direct_guarded_check_rejections");
    run_cases(&name, 7, run_direct_guarded_rejection_case).await;
}

// ---------------------------------------------------------------------------
// Group 8 — Menu guard, typing hold, unsupported shell
// ---------------------------------------------------------------------------

async fn run_hold_or_unsupported_case(case: usize) {
    let h = if case == 2 {
        NoticeHarness::start_plain().await
    } else {
        NoticeHarness::start_codex().await
    };
    let id = h.member.session_id;
    let expected_outcome = match case {
        0 => {
            let menu = h.f.native.app.state::<Arc<MenuGuard>>();
            let rows = [LogicalRow {
                start: 0,
                end: 0,
                text: "Hooks need review".to_string(),
            }];
            let entries = [BlockingMenuEntry::Valid(BlockingMenuConfig {
                pattern: "Hooks need review".to_string(),
                notification: "Review hooks".to_string(),
                enabled: true,
                captured_against: None,
            })];
            let eval = menu.evaluate_logical_rows(id, &rows, &entries);
            assert!(eval.is_blocked);
            "menu_guard_deferred"
        }
        1 => {
            {
                let settings = h.f.native.app.state::<SettingsState>();
                settings.write().await.typing_hold_seconds = 60;
            }
            let hold = crate::pty::input_activity::new_typing_hold_state();
            assert!(h.f.native.app.manage(hold.clone()));
            hold.lock().unwrap().note_qualifying_key(id);
            "typing_hold_deferred"
        }
        2 => "unsupported_session",
        _ => unreachable!(),
    };

    h.report("m1").await;
    h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
    h.clear_logs();
    h.poll().await;
    h.assert_open().await;

    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", &blocks[0]["nonce"]);
    exact(&notices[0], "outcome", expected_outcome);
    exact(&notices[0], "partial", false);
    assert!(h.backend().written_bytes(id).is_empty());
    assert!(inject_lines(&h.log).is_empty());

    if case == 2 {
        // Unsupported shell keeps veto; clean follow-up closes cleanly.
        assert!(h.tracker.test_policy_snapshot(id).is_some());
        h.report("m2").await;
        h.poll().await;
        h.assert_closed().await;
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn menu_guard_typing_hold_and_unsupported_shell() {
    let name = format!("{PREFIX}menu_guard_typing_hold_and_unsupported_shell");
    run_cases(&name, 3, run_hold_or_unsupported_case).await;
}

// ---------------------------------------------------------------------------
// Group 9 — Write failures & partial outcome
// ---------------------------------------------------------------------------

async fn run_write_failure_case(fail_index: usize) {
    let (expected_outcome, expected_partial, expected_writes) = match fail_index {
        0 => ("text_write_failed", false, 0usize),
        1 => ("enter_1_failed", false, 1usize),
        2 => ("sent", true, 2usize),
        _ => unreachable!(),
    };
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    h.report("m1").await;
    let (nonce_before, epoch_before, _, _) = h.tracker.test_policy_snapshot(id).unwrap();
    h.backend().set_fail_write_at(Some(fail_index));
    h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
    h.clear_logs();
    h.poll().await;
    h.assert_open().await;

    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", &blocks[0]["nonce"]);
    exact(&notices[0], "member", id);
    exact(&notices[0], "outcome", expected_outcome);
    exact(&notices[0], "partial", expected_partial);

    // Zero retry: exact write count and policy preserved.
    assert_eq!(h.backend().written_bytes(id).len(), expected_writes);
    let after = h.tracker.test_policy_snapshot(id).unwrap();
    assert_eq!(
        (after.0, after.1, after.2),
        (nonce_before, epoch_before, false)
    );
    assert!(inject_lines(&h.log).is_empty());
    assert_no_privacy_leaks(&h.log, &["scripted_write_failure", "codex"]);

    // Session remains closable on clean report after clearing the scripted fault.
    h.backend().set_fail_write_at(None);
    h.restore_idle().await;
    h.report("m2").await;
    h.poll().await;
    h.assert_closed().await;
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_failures_and_partial_outcome() {
    let name = format!("{PREFIX}write_failures_and_partial_outcome");
    run_cases(&name, 3, run_write_failure_case).await;
}

// ---------------------------------------------------------------------------
// Group 10 — Four swap & role-change barriers
// ---------------------------------------------------------------------------

async fn run_barrier_10a_post_busy() {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;

    // A non-Busy (Unknown) rejection must NOT consume the post-Busy barrier.
    ResponseEffectRegistry::clear_post_busy_barrier_for_test();
    let (probe_tx, mut probe_rx) = tokio::sync::oneshot::channel();
    let (probe_release_tx, probe_release_rx) = tokio::sync::oneshot::channel();
    drop(probe_release_tx);
    ResponseEffectRegistry::arm_post_busy_barrier_for_test(probe_tx, probe_release_rx);
    h.report("m0").await;
    h.backend().script_work([
        DetachedWork::Clear,
        DetachedWork::Unknown {
            reason: "transient",
        },
    ]);
    h.poll().await;
    assert_barrier_untouched(
        &mut probe_rx,
        "Unknown rejection consumed post-Busy barrier",
    );
    ResponseEffectRegistry::clear_post_busy_barrier_for_test();

    // Commit Busy pauses before stage=child_block.
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    ResponseEffectRegistry::arm_post_busy_barrier_for_test(entered_tx, release_rx);
    h.report("m1").await;
    h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    h.clear_logs();
    let app = h.f.native.app.handle().clone();
    let coord = h.f.native.coordinator.clone();
    let task = tokio::spawn(async move {
        crate::commands::session::selection_executor::poll_response_close(&app).await;
        coord.snapshot().await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), entered_rx)
        .await
        .unwrap()
        .unwrap();
    assert!(diag_records(&h.log, "child_block").is_empty());

    let _succ = swap_member_successor(&h, true, true).await;
    let succ_policy = h.tracker.test_policy_snapshot(id).unwrap();
    assert_eq!(h.tracker.test_writer_count(id), 0);

    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();

    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", &blocks[0]["nonce"]);
    exact(&notices[0], "outcome", "stale");
    assert!(
        !notices[0].contains_key("partial"),
        "handle_rejected_close guard must reject before inject_blocker_notice: {notices:?}"
    );
    assert!(h.backend().written_bytes(id).is_empty());
    assert_eq!(h.tracker.test_policy_snapshot(id), Some(succ_policy));
    assert_eq!(h.tracker.test_writer_count(id), 0);

    // Successor closes cleanly immediately without sleeping.
    h.poll_now().await;
    h.assert_closed().await;
    h.finish().await;
}

async fn run_barrier_10b_or_10c(pre_prepare: bool) {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    BlockedCloseTarget::reset_guarded_rejection_for_test();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    if pre_prepare {
        PtyAuthorityRouteProof::clear_notice_pre_prepare_barrier_for_test();
        PtyAuthorityRouteProof::arm_notice_pre_prepare_barrier_for_test(entered_tx, release_rx);
    } else {
        BlockedCloseTarget::clear_pre_proof_barrier_for_test();
        BlockedCloseTarget::arm_pre_proof_barrier_for_test(entered_tx, release_rx);
    }

    h.report("m1").await;
    h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    h.clear_logs();
    let app = h.f.native.app.handle().clone();
    let coord = h.f.native.coordinator.clone();
    let task = tokio::spawn(async move {
        crate::commands::session::selection_executor::poll_response_close(&app).await;
        coord.snapshot().await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), entered_rx)
        .await
        .unwrap()
        .unwrap();

    // Swap same-UUID successor with armed policy and immediately-due clean return.
    let _succ = swap_member_successor(&h, true, true).await;
    let succ_policy = h.tracker.test_policy_snapshot(id).unwrap();
    assert!(succ_policy.2, "successor must have success_at armed");
    assert_eq!(h.tracker.test_writer_count(id), 0);

    let pre_prepare_rx = (!pre_prepare).then(|| {
        PtyAuthorityRouteProof::clear_notice_pre_prepare_barrier_for_test();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (rel_tx, rel_rx) = tokio::sync::oneshot::channel();
        drop(rel_tx);
        PtyAuthorityRouteProof::arm_notice_pre_prepare_barrier_for_test(tx, rel_rx);
        rx
    });
    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    if let Some(mut rx) = pre_prepare_rx {
        assert_barrier_untouched(
            &mut rx,
            "proof.rs:87 guard must reject before pre-prepare barrier",
        );
        PtyAuthorityRouteProof::clear_notice_pre_prepare_barrier_for_test();
    }

    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", &blocks[0]["nonce"]);
    exact(&notices[0], "outcome", "stale");
    exact(&notices[0], "partial", false);
    assert_eq!(BlockedCloseTarget::take_guarded_rejection_for_test(), None);
    assert!(h.backend().written_bytes(id).is_empty());
    assert_eq!(h.tracker.test_policy_snapshot(id), Some(succ_policy));
    assert_eq!(h.tracker.test_writer_count(id), 0);

    // Immediate poll_now closes successor only if stale notice never touched it.
    h.poll_now().await;
    h.assert_closed().await;
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn swap_and_role_change_barriers() {
    let name = format!("{PREFIX}swap_and_role_change_barriers");
    run_cases(&name, 4, |case| async move {
        match case {
            0 => run_barrier_10a_post_busy().await,
            1 => run_barrier_10b_or_10c(false).await,
            2 => run_barrier_10b_or_10c(true).await,
            3 => {
                run_queued_guarded_rejection("role_changed", |manager, id| async move {
                    manager.set_is_coordinator(id, true).await;
                })
                .await;
            }
            _ => unreachable!(),
        }
    })
    .await;
}

// ---------------------------------------------------------------------------
// Group 11 — Privacy seam observation counter (3 vs 0 + row sentinel)
// ---------------------------------------------------------------------------

struct SeamSentinelBackend {
    inner: Arc<PortTestBackend>,
    sentinel: String,
}

impl SeamSentinelBackend {
    fn new(sentinel: &str) -> Self {
        Self {
            inner: Arc::new(PortTestBackend::default()),
            sentinel: sentinel.to_string(),
        }
    }
}

impl PtyBackend for SeamSentinelBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        spec: BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), AppError>> {
        PtyBackend::spawn(self.inner.as_ref(), spec)
    }

    fn write(
        &self,
        authority: &BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), AppError> {
        PtyBackend::write(self.inner.as_ref(), authority, id, data)
    }

    fn resize(&self, id: Uuid, cols: u16, rows: u16) -> Result<(), AppError> {
        PtyBackend::resize(self.inner.as_ref(), id, cols, rows)
    }

    fn kill(&self, id: Uuid) -> Result<(), AppError> {
        PtyBackend::kill(self.inner.as_ref(), id)
    }

    fn has_session(&self, id: Uuid) -> bool {
        PtyBackend::has_session(self.inner.as_ref(), id)
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, id: Uuid) -> Option<(u16, u16)> {
        PtyBackend::get_pty_size(self.inner.as_ref(), id)
    }

    fn get_screen_rows(&self, id: Uuid) -> ScreenRowsRead {
        if self.has_session(id) {
            ScreenRowsRead::Rows(vec![self.sentinel.clone()])
        } else {
            ScreenRowsRead::SessionOver
        }
    }

    fn register_response_watcher(
        &self,
        _session_id: Uuid,
        _request_id: String,
        _response_dir: PathBuf,
    ) {
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

struct SentinelHost {
    sessions: Arc<tokio::sync::RwLock<SessionManager>>,
    routes: Arc<Mutex<PtyManager>>,
}

impl InjectionHost for SentinelHost {
    fn sessions(&self) -> &Arc<tokio::sync::RwLock<SessionManager>> {
        &self.sessions
    }
    fn routes(&self) -> &Arc<Mutex<PtyManager>> {
        &self.routes
    }
    fn menu(&self) -> Option<&Arc<MenuGuard>> {
        None
    }
    async fn typing_hold_defers_injection(&self, _id: Uuid) -> bool {
        false
    }
    fn note_held_wake(&self, _id: Uuid, _message: &str) {}
    fn clear_held_wake(&self, _id: Uuid, _message: &str) {}
    async fn mark_successful_pty_write_busy(&self, _id: Uuid, _bytes: usize) {}
    fn clear_control_write_mark(&self, _id: Uuid) {}
}

async fn setup_sentinel_host(
    dir: &tempfile::TempDir,
) -> (
    SentinelHost,
    Arc<SeamSentinelBackend>,
    ResponseRouteIdentity,
    Uuid,
) {
    let cwd = dir.path().to_string_lossy().into_owned();
    let sentinel = Arc::new(SeamSentinelBackend::new(ROW_SENTINEL));
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(sentinel.clone())));
    let tracker = pty.lock().unwrap().response_close_state();
    let manager =
        SessionManager::with_response_close(tracker.clone(), Arc::new(ActivityCoalescer::new()));
    let session = manager
        .create_session(
            "codex".to_string(),
            Vec::new(),
            cwd,
            Some("codex".to_string()),
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let id = session.id;
    manager
        .set_agent_kind(id, Some(crate::session::profile::CodingAgentKind::Codex))
        .await;
    sentinel.inner.set_live(id, true);
    let cwd_id = crate::path_identity::verify_directory(dir.path()).unwrap();
    pty.lock()
        .unwrap()
        .record_route_with_identities(id, SessionBackendKind::LocalProcess, Some(cwd_id), None)
        .unwrap();
    let generation = tracker.generation(id).unwrap();
    let version = manager
        .with_response_close_facts(|current| current.versions[&id])
        .await;
    let member = ResponseRouteIdentity {
        target: "proj-a:wg-1-dev-team/dev-rust".to_string(),
        session_id: id,
        token: session.token,
        generation,
        carrier_version: version,
        backend: SessionBackendKind::LocalProcess,
    };
    let now = Instant::now();
    tracker.publish_manager_row(id, session.token, generation, version, true, false, now);
    tracker.publish_manager_facts(member.clone(), true, false, now);
    let host = SentinelHost {
        sessions: Arc::new(tokio::sync::RwLock::new(manager)),
        routes: pty,
    };
    (host, sentinel, member, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn privacy_seam_observation_counter() {
    let name = format!("{PREFIX}privacy_seam_observation_counter");
    run_isolated(&name, async {
        let log = install_notice_logger();
        let dir = tempfile::tempdir().unwrap();
        let (host, sentinel, member, id) = setup_sentinel_host(&dir).await;

        reset_seam_observation_entry_count();
        log.lock().unwrap().clear();
        inject_text_into_session(&host, id, "ordinary ping")
            .await
            .unwrap();
        assert_eq!(seam_observation_entry_count(), 3);
        let ordinary_logs = inject_lines(&log);
        let sentinel_row = format!("<screen> chars={} ", ROW_SENTINEL.chars().count());
        let observed = |l: &&String| l.contains(&sentinel_row);
        assert_eq!(
            ordinary_logs.iter().filter(observed).count(),
            3,
            "control must observe the sentinel row: {ordinary_logs:?}"
        );
        assert!(
            !ordinary_logs.iter().any(|l| l.contains(ROW_SENTINEL)),
            "the text of a row stays out of the log: {ordinary_logs:?}"
        );
        assert!(
            ordinary_logs.iter().any(|l| l.contains("codex")),
            "control must capture shell name: {ordinary_logs:?}"
        );

        let cases = [
            (None, "sent", false),
            (Some(0usize), "text_write_failed", false),
            (Some(1usize), "enter_1_failed", false),
            (Some(2usize), "sent", true),
        ];
        let token_str = member.token.to_string();
        for (offset, expected_outcome, expected_partial) in cases {
            let base = sentinel.inner.written_bytes(id).len();
            sentinel
                .inner
                .set_fail_write_at(offset.map(|step| base + step));
            reset_seam_observation_entry_count();
            log.lock().unwrap().clear();
            let target = BlockedCloseTarget {
                member: member.clone(),
                selection_nonce: Uuid::new_v4(),
                shell: "codex".to_string(),
                agent_id: Some("codex".to_string()),
                blocker: sample_blocker(),
                count: 1,
            };
            let nonce = target.selection_nonce;
            inject_blocker_notice(&host, target).await;
            assert_eq!(seam_observation_entry_count(), 0);
            assert!(inject_lines(&log).is_empty());
            let notices = diag_records(&log, "child_block_notice");
            assert_eq!(notices.len(), 1, "{notices:?}");
            exact(&notices[0], "nonce", nonce);
            exact(&notices[0], "outcome", expected_outcome);
            exact(&notices[0], "partial", expected_partial);
            assert_no_privacy_leaks(
                &log,
                &[
                    ROW_SENTINEL,
                    "codex",
                    "scripted_write_failure",
                    token_str.as_str(),
                ],
            );
        }
        complete_isolated(&name);
    })
    .await;
}
