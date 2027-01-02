//! Response-close live-work veto tests over the real admission, poll and commit paths.

use super::super::native_fixture::{test_busy, PortTestBackend};
use super::closing::{exact, logger, owners, records};
use super::{complete_isolated, run_isolated, run_isolated_case, ProtectedFixture};
use crate::config::settings::SettingsState;
use crate::errors::AppError;
use crate::phone::mailbox::pty_observation::PtyAuthorityState;
use crate::phone::mailbox::response_observation::{
    ResponseAdmissionState, ResponseCompletionState,
};
use crate::phone::mailbox::MailboxPoller;
use crate::phone::types::OutboxMessage;
use crate::pty::backend::{work_query, PtyBackend};
use crate::pty::manager::{
    PtyAuthorityRouteProof, PtyManager, ResponseCloseError, ResponseCloseState,
    ResponseRouteIdentity, ReturnObservationContext,
};
use crate::pty::response_close::{DetachedWork, ServiceScope};
use crate::session::manager::SessionManager;
use crate::session::profile::CodingAgentKind;
use crate::session::selection::SelectionCoordinator;
use crate::session::session::SessionStatus;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;
use uuid::Uuid;

const PREFIX: &str = "commands::session::selection_executor::tests::protected_carrier::work_veto::";

#[derive(Clone)]
struct WorkHost {
    sessions: Arc<tokio::sync::RwLock<SessionManager>>,
    routes: Arc<Mutex<PtyManager>>,
    settings: SettingsState,
    tracker: ResponseCloseState,
    coordinator: SelectionCoordinator,
}

impl PtyAuthorityState for WorkHost {
    fn pty_sessions(&self) -> &Arc<tokio::sync::RwLock<SessionManager>> {
        &self.sessions
    }
    fn pty_routes(&self) -> &Arc<Mutex<PtyManager>> {
        &self.routes
    }
    fn pty_settings(&self) -> &SettingsState {
        &self.settings
    }
}

impl ResponseAdmissionState for WorkHost {
    fn response_tracker(&self) -> Option<&ResponseCloseState> {
        Some(&self.tracker)
    }
}

impl ResponseCompletionState for WorkHost {
    fn response_selection(&self) -> Option<&SelectionCoordinator> {
        Some(&self.coordinator)
    }
}

struct VetoHarness {
    f: ProtectedFixture,
    poller: Arc<MailboxPoller>,
    host: WorkHost,
    tracker: ResponseCloseState,
    member: ResponseRouteIdentity,
    leader: ResponseRouteIdentity,
    outbox: PathBuf,
}

async fn start() -> VetoHarness {
    start_with(false).await
}

async fn start_codex() -> VetoHarness {
    start_with(true).await
}

async fn start_with(codex: bool) -> VetoHarness {
    let f = if codex {
        ProtectedFixture::new_codex().await
    } else {
        ProtectedFixture::new(false).await
    };
    let (tracker, member, leader, _past) = f.prepare_policy(1).await;
    f.remember_registration(&tracker, member.clone(), leader.clone());
    let host = WorkHost {
        sessions: f.native.manager.clone(),
        routes: f.native.pty.clone(),
        settings: f.native.app.state::<SettingsState>().inner().clone(),
        tracker: tracker.clone(),
        coordinator: f.native.coordinator.clone(),
    };
    let outbox = f.native.cwd.path().join("outbox");
    std::fs::create_dir_all(&outbox).unwrap();
    VetoHarness {
        f,
        poller: Arc::new(MailboxPoller::delivery_only_for_tests()),
        host,
        tracker,
        member,
        leader,
        outbox,
    }
}

impl VetoHarness {
    fn backend(&self) -> &Arc<PortTestBackend> {
        &self.f.native.backend
    }

    fn make_message(&self, label: &str) -> (PathBuf, OutboxMessage, String) {
        let id = Uuid::new_v4().to_string();
        let value = serde_json::json!({
            "id": id,
            "token": self.member.token.to_string(),
            "from": self.member.target,
            "to": self.leader.target,
            "body": label,
            "timestamp": "2026-12-31T00:00:00Z"
        });
        let content = value.to_string();
        let msg: OutboxMessage = serde_json::from_value(value).unwrap();
        let path = self.outbox.join(format!("{label}-{}.json", msg.id));
        (path, msg, content)
    }

    async fn admit(&self, label: &str) -> (PathBuf, ReturnObservationContext) {
        let (path, msg, content) = self.make_message(label);
        let work = self
            .poller
            .admit_response_source(&self.host, &path, &msg, true, &content)
            .await
            .expect("authenticated return must admit");
        (path, work.return_context.expect("return context"))
    }

    async fn deliver(&self, path: &Path) {
        self.poller
            .complete_response_delivery(&self.host, path)
            .await;
    }

    async fn report(&self, label: &str) -> (PathBuf, ReturnObservationContext) {
        let (path, ctx) = self.admit(label).await;
        self.deliver(&path).await;
        (path, ctx)
    }

    async fn restore_idle(&self) {
        let manager = self.f.native.manager.read().await.clone();
        manager.mark_idle(self.member.session_id).await;
        self.tracker
            .observe_detector(self.member.session_id, false, Instant::now());
    }

    async fn poll_now(&self) {
        crate::commands::session::selection_executor::poll_response_close(
            self.f.native.app.handle(),
        )
        .await;
        self.f.native.coordinator.snapshot().await.unwrap();
    }

    async fn poll(&self) {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        self.poll_now().await;
    }

    async fn open(&self) {
        let id = self.member.session_id;
        assert_eq!(self.backend().kill_count(id), 0);
        assert!(self.backend().has_session(id));
        assert!(owners(&self.f).is_empty());
        assert!(crate::session::selection::response_close_registration(id).is_some());
        let row = self
            .f
            .native
            .manager
            .read()
            .await
            .get_session(id)
            .await
            .unwrap();
        assert!(!matches!(row.status, SessionStatus::Exited(_)));
    }

    async fn closed(&self) {
        let id = self.member.session_id;
        assert_eq!(self.backend().kill_count(id), 1);
        assert!(!self.backend().has_session(id));
        assert!(owners(&self.f).is_empty());
        assert!(crate::session::selection::response_close_registration(id).is_none());
        let row = self
            .f
            .native
            .manager
            .read()
            .await
            .get_session(id)
            .await
            .unwrap();
        assert_eq!(row.status, SessionStatus::Exited(0));
    }

    fn expected_codex_scope(&self) -> ServiceScope {
        let proj = std::fs::canonicalize(self.f.native.cwd.path().join("proj-a")).unwrap();
        let agent = std::fs::canonicalize(proj.join(".ac").join("_agent_dev-rust")).unwrap();
        ServiceScope {
            project: proj.to_str().unwrap().to_owned(),
            team: "dev-team".to_owned(),
            agent: agent.to_str().unwrap().to_owned(),
            coding_agent: "codex".to_owned(),
            helper_patterns: vec!["codex-helper".to_owned()],
        }
    }

    async fn finish(self) {
        self.f.native.coordinator.close_and_join().await;
    }
}

async fn run_cases<F, Fut>(name: &str, count: usize, mut case_fn: F)
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if std::env::var("AC_P17_CARRIER_CHILD").is_ok() {
        let case: usize = std::env::var("AC_WORK_VETO_CASE").unwrap().parse().unwrap();
        run_isolated_case(name, Some(case), async {
            case_fn(case).await;
            complete_isolated(name);
        })
        .await;
        return;
    }
    for case in 0..count {
        run_isolated_case(name, Some(case), std::future::pending::<()>()).await;
    }
}

async fn admission_veto_stays_open_until_clean_report(initial: DetachedWork) {
    let h = start().await;
    h.backend().set_work(initial);
    let (p1, _) = h.admit("m1").await;
    h.backend().set_work(DetachedWork::Clear);
    h.deliver(&p1).await;
    h.poll().await;
    h.open().await;
    h.poll().await;
    h.open().await;
    h.report("m2").await;
    h.poll().await;
    h.closed().await;
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn late_delivery_keeps_the_admission_veto() {
    let name = format!("{PREFIX}late_delivery_keeps_the_admission_veto");
    run_isolated(&name, async {
        admission_veto_stays_open_until_clean_report(test_busy(1)).await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_at_admission_acts_like_busy() {
    let name = format!("{PREFIX}unknown_at_admission_acts_like_busy");
    run_isolated(&name, async {
        admission_veto_stays_open_until_clean_report(DetachedWork::Unknown { reason: "t" }).await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_without_work_closes_like_today() {
    let name = format!("{PREFIX}a_member_without_work_closes_like_today");
    run_isolated(&name, async {
        let h = start().await;
        h.backend().set_exempt_token(Some(h.member.token));
        h.report("m1").await;
        h.poll().await;
        h.closed().await;
        assert!(h.backend().probe_count() >= 3);
        for call in h.backend().probe_calls() {
            assert_eq!(call.id, h.member.session_id);
            assert_eq!(call.token, Some(h.member.token));
            assert_eq!(call.to.as_deref(), Some(h.leader.target.as_str()));
        }
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_send_alone_closes_and_parallel_work_is_kept() {
    let name = format!("{PREFIX}the_send_alone_closes_and_parallel_work_is_kept");
    run_cases(&name, 2, |case| async move {
        let h = start().await;
        h.backend().set_exempt_token(Some(h.member.token));
        if case == 0 {
            h.report("m1").await;
            h.poll().await;
            h.closed().await;
        } else {
            h.backend().set_work(test_busy(2));
            h.report("m1").await;
            h.poll().await;
            h.open().await;
            h.poll().await;
            h.open().await;
            h.backend().set_work(DetachedWork::Clear);
            h.report("m2").await;
            h.poll().await;
            h.closed().await;
        }
        h.finish().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_while_the_report_is_pending_is_seen() {
    let name = format!("{PREFIX}work_while_the_report_is_pending_is_seen");
    run_isolated(&name, async {
        let h = start().await;
        let (p1, _) = h.admit("m1").await;
        let before = h.backend().probe_count();
        h.backend().set_work(test_busy(1));
        for _ in 0..3 {
            h.poll_now().await;
        }
        assert!(h.backend().probe_count() >= before + 3);
        h.backend().set_work(DetachedWork::Clear);
        h.deliver(&p1).await;
        h.poll().await;
        h.open().await;
        h.poll().await;
        h.open().await;
        h.report("m2").await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_seen_by_an_armed_sample_cancels_the_advance() {
    let name = format!("{PREFIX}work_seen_by_an_armed_sample_cancels_the_advance");
    run_isolated(&name, async {
        let h = start().await;
        h.report("m1").await;
        h.backend().script_work([test_busy(1)]);
        h.poll().await;
        h.open().await;
        h.poll().await;
        h.open().await;
        h.report("m2").await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_born_after_the_sample_is_seen_at_commit() {
    let name = format!("{PREFIX}work_born_after_the_sample_is_seen_at_commit");
    run_isolated(&name, async {
        let h = start().await;
        h.report("m1").await;
        h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
        for _ in 0..3 {
            h.poll().await;
            h.open().await;
        }
        h.report("m2").await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

async fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "wait_until deadline exceeded");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn commit_lock_order_a_leader_held() {
    let h = start().await;
    h.report("m1").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let leader_route =
        PtyManager::snapshot_route_proof(&h.f.native.pty, h.leader.session_id).unwrap();
    let leader_auth =
        PtyManager::authority_route_proof(&h.f.native.pty, h.leader.session_id).unwrap();
    let leader_kind = h.leader.backend;
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _guard = leader_auth
            .lock_verified(
                leader_kind,
                leader_route.saved_cwd(),
                leader_route.saved_replica(),
            )
            .unwrap();
        let _ = entered_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(30));
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let before = h.backend().probe_count();
    h.poll_now().await;
    assert_eq!(h.backend().probe_count(), before + 1);
    h.open().await;
    let _ = release_tx.send(());
    holder.join().unwrap();
    h.poll_now().await;
    h.closed().await;
    h.finish().await;
}

async fn commit_lock_order_b_precedence(log: &super::PollLog) {
    let h = start().await;
    h.report("m1").await;
    let leader_route =
        PtyManager::snapshot_route_proof(&h.f.native.pty, h.leader.session_id).unwrap();
    let leader_auth =
        PtyManager::authority_route_proof(&h.f.native.pty, h.leader.session_id).unwrap();
    let leader_kind = h.leader.backend;
    h.backend().script_work([test_busy(1)]);
    let commit_nth = h.backend().probe_count() + 2;
    h.backend().hook_probe(Some(commit_nth), move |_| {
        let err = std::thread::spawn(move || {
            leader_auth
                .lock_verified(
                    leader_kind,
                    leader_route.saved_cwd(),
                    leader_route.saved_replica(),
                )
                .unwrap_err()
        })
        .join()
        .unwrap();
        assert!(
            matches!(err, AppError::PtyError(ref msg) if msg == "pty_route_busy"),
            "unexpected competing leader lock result: {err:?}"
        );
        test_busy(1)
    });
    log.lock().unwrap().clear();
    h.poll().await;
    h.open().await;
    let commit_recs: Vec<_> = records(log, "work_veto")
        .into_iter()
        .filter(|r| r.get("source").is_some_and(|s| s == "commit"))
        .collect();
    assert_eq!(commit_recs.len(), 1, "{commit_recs:?}");
    exact(&commit_recs[0], "outcome", "busy");
    h.finish().await;
}

async fn commit_lock_order_c_would_block(hold_registry: bool) {
    let h = start().await;
    h.report("m1").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let commit_nth = h.backend().probe_count() + 2;
    let (entered, release_probe) = h.backend().pause_probe(commit_nth);
    let app = h.f.native.app.handle().clone();
    let coord = h.f.native.coordinator.clone();
    let poll_task = tokio::spawn(async move {
        crate::commands::session::selection_executor::poll_response_close(&app).await;
        coord.snapshot().await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), entered)
        .await
        .unwrap()
        .unwrap();
    let member_auth =
        PtyManager::authority_route_proof(&h.f.native.pty, h.member.session_id).unwrap();
    let (barrier_entered, barrier_release, barrier_thread) = if hold_registry {
        let _ = PtyAuthorityRouteProof::take_route_registry_would_block_for_test();
        member_auth.hold_route_registry_for_test()
    } else {
        let _ = h.tracker.take_try_lock_would_block_for_test();
        h.tracker.hold_inner_lock_for_test()
    };
    barrier_entered
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    h.backend().set_work(test_busy(1));
    release_probe.send(()).unwrap();
    wait_until(|| {
        if hold_registry {
            PtyAuthorityRouteProof::take_route_registry_would_block_for_test()
        } else {
            h.tracker.take_try_lock_would_block_for_test()
        }
    })
    .await;
    let _ = barrier_release.send(());
    barrier_thread.join().unwrap();
    tokio::time::timeout(Duration::from_secs(10), poll_task)
        .await
        .unwrap()
        .unwrap();
    h.open().await;
    h.poll().await;
    h.open().await;
    h.backend().set_work(DetachedWork::Clear);
    h.report("m2").await;
    h.poll().await;
    h.closed().await;
    h.finish().await;
}

async fn commit_lock_order_d_reserve_saturation() {
    let h = start().await;
    let (p1, _) = h.admit("m1").await;
    let before = h.backend().probe_count();
    h.backend().set_work(test_busy(1));
    SelectionCoordinator::reject_next_response_close_reserve_for_test();
    h.poll_now().await;
    assert_eq!(h.backend().probe_count(), before + 1);
    h.backend().set_work(DetachedWork::Clear);
    h.deliver(&p1).await;
    h.poll().await;
    h.open().await;
    h.report("m2").await;
    h.poll().await;
    h.closed().await;
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commit_lock_and_order_proofs() {
    let name = format!("{PREFIX}commit_lock_and_order_proofs");
    run_cases(&name, 5, |case| async move {
        match case {
            0 => commit_lock_order_a_leader_held().await,
            1 => {
                let log = logger();
                commit_lock_order_b_precedence(&log).await;
            }
            2 => commit_lock_order_c_would_block(true).await,
            3 => commit_lock_order_c_would_block(false).await,
            4 => commit_lock_order_d_reserve_saturation().await,
            _ => unreachable!(),
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pty_activity_during_the_commit_probe_keeps_the_veto() {
    let name = format!("{PREFIX}pty_activity_during_the_commit_probe_keeps_the_veto");
    run_isolated(&name, async {
        let h = start().await;
        h.report("m1").await;
        tokio::time::sleep(Duration::from_millis(1200)).await;
        h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
        let commit_nth = h.backend().probe_count() + 2;
        let (entered, release) = h.backend().pause_probe(commit_nth);
        let app = h.f.native.app.handle().clone();
        let coord = h.f.native.coordinator.clone();
        let task = tokio::spawn(async move {
            crate::commands::session::selection_executor::poll_response_close(&app).await;
            coord.snapshot().await.unwrap();
        });
        tokio::time::timeout(Duration::from_secs(10), entered)
            .await
            .unwrap()
            .unwrap();
        h.tracker
            .observe_raw_output(h.member.session_id, Instant::now());
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .unwrap()
            .unwrap();
        h.open().await;
        h.poll().await;
        h.open().await;
        h.poll().await;
        h.open().await;
        h.report("m2").await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

async fn reverse_settlement_case(veto_b: bool) {
    let h = start().await;
    if !veto_b {
        h.backend().set_work(test_busy(1));
    }
    let (pa, _) = h.admit("a").await;
    h.backend().set_work(if veto_b {
        test_busy(1)
    } else {
        DetachedWork::Clear
    });
    let (pb, _) = h.admit("b").await;
    h.backend().set_work(DetachedWork::Clear);
    h.deliver(&pb).await;
    h.deliver(&pa).await;
    h.poll().await;
    if veto_b {
        h.open().await;
    } else {
        h.closed().await;
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reverse_settlement_cannot_rearm() {
    let name = format!("{PREFIX}reverse_settlement_cannot_rearm");
    run_cases(&name, 2, |case| async move {
        reverse_settlement_case(case == 0).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_return_keeps_the_veto() {
    let name = format!("{PREFIX}a_failed_return_keeps_the_veto");
    run_isolated(&name, async {
        let h = start().await;
        h.report("m1").await;
        h.backend().set_work(test_busy(1));
        let (_pb, ctx_b) = h.admit("b").await;
        h.backend().set_work(DetachedWork::Clear);
        h.tracker
            .settle_return_terminal(&ctx_b, Instant::now())
            .unwrap();
        h.poll().await;
        h.open().await;
        h.report("m2").await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_probe_never_cancels_a_later_message() {
    let name = format!("{PREFIX}an_older_probe_never_cancels_a_later_message");
    run_isolated(&name, async {
        let h = start().await;
        h.report("m1").await;
        let m1 = h.tracker.sample_work_mark(&h.member, &h.leader).unwrap();
        h.report("m2").await;
        assert!(!h.tracker.note_detached_work(m1, test_busy(1), "t"));
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

fn scope_matches(actual: Option<&ServiceScope>, expected: &ServiceScope) -> bool {
    actual.is_some_and(|s| {
        s.project == expected.project
            && s.team == expected.team
            && s.agent == expected.agent
            && s.coding_agent == expected.coding_agent
            && s.helper_patterns == expected.helper_patterns
    })
}

async fn codex_stage_rejection_case(stage: usize, selector_mismatch: bool) {
    let h = start_codex().await;
    let mut expected = h.expected_codex_scope();
    if selector_mismatch {
        match stage {
            0 => expected.project.push_str("-other"),
            1 => expected.team = "other-team".to_owned(),
            2 => expected.agent.push_str("-other"),
            _ => expected.coding_agent = "claude".to_owned(),
        }
    }
    let nth = (stage % 3) + 1;
    let check_scope = expected.clone();
    h.backend().hook_probe(Some(nth), move |query| {
        if selector_mismatch && scope_matches(query.and_then(|q| q.scope.as_ref()), &check_scope) {
            DetachedWork::Clear
        } else {
            test_busy(1)
        }
    });
    h.report("m1").await;
    h.poll().await;
    h.open().await;
    h.finish().await;
}

async fn codex_approved_and_query_selectors() {
    let h = start_codex().await;
    let row =
        h.f.native
            .manager
            .read()
            .await
            .get_session(h.member.session_id)
            .await
            .unwrap();
    assert_eq!(row.shell, "codex");
    assert_eq!(row.agent_id.as_deref(), Some("codex"));
    assert_eq!(row.agent_kind, Some(CodingAgentKind::Codex));
    let expected = h.expected_codex_scope();
    let mut missing_agent = row.clone();
    missing_agent.agent_id = None;
    assert!(work_query(&h.member, &h.leader, &missing_agent, vec![])
        .scope
        .is_none());
    let mut bad_member = h.member.clone();
    bad_member.target = "other:wg-1-dev-team/dev-rust".to_owned();
    assert!(work_query(&bad_member, &h.leader, &row, vec![])
        .scope
        .is_none());
    h.report("m1").await;
    h.poll().await;
    h.closed().await;
    let calls = h.backend().probe_calls();
    assert!(calls.len() >= 3);
    for call in &calls {
        assert_eq!(call.id, h.member.session_id);
        assert_eq!(call.token, Some(h.member.token));
        assert_eq!(call.to.as_deref(), Some(h.leader.target.as_str()));
        assert!(scope_matches(call.scope.as_ref(), &expected));
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_codex_scope_and_policy_preservation() {
    let name = format!("{PREFIX}real_codex_scope_and_policy_preservation");
    run_cases(&name, 10, |case| async move {
        match case {
            0 => codex_approved_and_query_selectors().await,
            1..=4 => codex_stage_rejection_case(case - 1, true).await,
            5..=7 => codex_stage_rejection_case(case - 5, false).await,
            8 => {
                // Historical-only refusal writes 0 bytes and closes directly on clean report.
                let h = start_codex().await;
                h.backend().set_work(test_busy(1));
                let (p1, _) = h.admit("m1").await;
                h.backend().set_work(DetachedWork::Clear);
                h.deliver(&p1).await;
                h.poll().await;
                h.open().await;
                assert!(h.backend().written_bytes(h.member.session_id).is_empty());
                h.report("m2").await;
                h.poll().await;
                h.closed().await;
                h.finish().await;
            }
            9 => {
                // Commit-Busy keeps route.policy intact; restore_idle + clean report closes.
                let h = start_codex().await;
                h.report("m1").await;
                h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
                h.poll().await;
                h.open().await;
                h.restore_idle().await;
                h.report("m2").await;
                h.poll().await;
                h.closed().await;
                h.finish().await;
            }
            _ => unreachable!(),
        }
    })
    .await;
}

async fn test14_cancellation(log: &super::PollLog) {
    let h = start().await;
    h.report("m0").await;
    let nth = h.backend().probe_count() + 1;
    let done_before = h.backend().probes_done();
    let (entered, release) = h.backend().pause_probe(nth);
    let (path1, msg1, content1) = h.make_message("m1");
    let poller = h.poller.clone();
    let host = h.host.clone();
    let p1 = path1.clone();
    let m1 = msg1.clone();
    let c1 = content1.clone();
    let task = tokio::spawn(async move {
        poller
            .admit_response_source(&host, &p1, &m1, true, &c1)
            .await
            .is_some()
    });
    tokio::time::timeout(Duration::from_secs(10), entered)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(h.tracker.pending_return_count(h.member.session_id), 1);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(h.poller.response_sources_empty_for_test());
    assert_eq!(h.tracker.pending_return_count(h.member.session_id), 0);
    let key = format!("fs:{}:{}", path1.to_string_lossy(), msg1.id);
    let digest = crate::phone::types::sha256_hex(content1.as_bytes());
    let mut replay = h.tracker.reserve_work(&msg1.to, &key).unwrap();
    assert_eq!(replay.accept_durable(&digest), Ok(false));
    assert_eq!(
        replay.accept_durable("other-digest"),
        Err(ResponseCloseError::Conflict)
    );
    drop(replay);
    release.send(()).unwrap();
    wait_until(|| h.backend().probes_done() > done_before).await;
    log.lock().unwrap().clear();
    h.poll().await;
    h.open().await;
    let hist: Vec<_> = records(log, "work_veto")
        .into_iter()
        .filter(|r| r.get("source").is_some_and(|s| s == "commit"))
        .collect();
    assert_eq!(hist.len(), 1, "{hist:?}");
    exact(&hist[0], "outcome", "historical");
    h.report("m2").await;
    h.poll().await;
    h.closed().await;
    h.finish().await;
}

async fn test14_duplicate_race(deliver_first: bool) {
    let h = start().await;
    let (path, msg, content) = h.make_message("dup");
    let (entered1, release1) = h.backend().pause_probe(1);
    let spawn_admit = || {
        let poller = h.poller.clone();
        let host = h.host.clone();
        let p = path.clone();
        let m = msg.clone();
        let c = content.clone();
        tokio::spawn(async move { poller.admit_response_source(&host, &p, &m, true, &c).await })
    };
    let task_a = spawn_admit();
    tokio::time::timeout(Duration::from_secs(10), entered1)
        .await
        .unwrap()
        .unwrap();
    let (entered2, release2) = h.backend().pause_probe(2);
    let task_b = spawn_admit();
    tokio::time::timeout(Duration::from_secs(10), entered2)
        .await
        .unwrap()
        .unwrap();
    release1.send(()).unwrap();
    assert!(task_a.await.unwrap().is_some());
    let removals_before = MailboxPoller::response_source_removals_for_test();
    if deliver_first {
        h.deliver(&path).await;
        assert_eq!(
            MailboxPoller::response_source_removals_for_test(),
            removals_before + 1
        );
        release2.send(()).unwrap();
        assert!(task_b.await.unwrap().is_none());
    } else {
        release2.send(()).unwrap();
        assert!(task_b.await.unwrap().is_some());
        assert_eq!(
            MailboxPoller::response_source_removals_for_test(),
            removals_before
        );
        h.deliver(&path).await;
    }
    assert!(h.poller.response_sources_empty_for_test());
    assert_eq!(
        MailboxPoller::response_source_removals_for_test(),
        removals_before + 1
    );
    h.poll().await;
    h.closed().await;
    h.finish().await;
}

async fn test14_commit_panic(log: &super::PollLog) {
    let hp = start().await;
    hp.report("m1").await;
    let commit_nth = hp.backend().probe_count() + 2;
    hp.backend().hook_probe(Some(commit_nth), |_| {
        panic!("deliberate commit probe panic");
    });
    log.lock().unwrap().clear();
    hp.poll().await;
    hp.open().await;
    let recs: Vec<_> = records(log, "work_veto")
        .into_iter()
        .filter(|r| r.get("source").is_some_and(|s| s == "commit"))
        .collect();
    assert_eq!(recs.len(), 1, "{recs:?}");
    exact(&recs[0], "outcome", "unknown");
    exact(&recs[0], "reason", "panic");
    assert!(hp.tracker.is_healthy());
    assert!(hp.f.native.pty.lock().is_ok());
    hp.report("m2").await;
    hp.poll().await;
    hp.closed().await;
    hp.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancellation_duplicate_race_and_panic_containment() {
    let name = format!("{PREFIX}cancellation_duplicate_race_and_panic_containment");
    run_cases(&name, 4, |case| async move {
        match case {
            0 => {
                let log = logger();
                test14_cancellation(&log).await;
            }
            1 => test14_duplicate_race(false).await,
            2 => test14_duplicate_race(true).await,
            3 => {
                let log = logger();
                test14_commit_panic(&log).await;
            }
            _ => unreachable!(),
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_work_ending_after_idle_leaves_member_alive_to_receive_it() {
    let name =
        format!("{PREFIX}background_work_ending_after_idle_leaves_member_alive_to_receive_it");
    run_isolated(&name, async {
        let h = start_codex().await;
        let source = h.member.session_id;
        h.backend().set_work(test_busy(1));
        h.report("m1").await;
        h.restore_idle().await;
        h.poll().await;
        h.open().await;
        h.poll().await;
        h.open().await;
        h.backend().set_work(DetachedWork::Clear);
        h.restore_idle().await;
        h.poll().await;
        h.open().await;
        assert!(h.f.native.pty.lock().unwrap().has_session(source));
        let live_row =
            h.f.native
                .manager
                .read()
                .await
                .get_session(source)
                .await
                .unwrap();
        assert_eq!(live_row.id, source);
        assert!(!matches!(live_row.status, SessionStatus::Exited(_)));
        let before = h.backend().written_bytes(source).len();
        assert!(h.f.native.backend.probe_live_input(source, b"ping").is_ok());
        assert_eq!(
            &h.backend().written_bytes(source)[before..],
            &[b"ping".to_vec()]
        );
        h.tracker.observe_raw_output(source, Instant::now());
        h.report("m2").await;
        h.restore_idle().await;
        h.poll().await;
        h.closed().await;
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}
