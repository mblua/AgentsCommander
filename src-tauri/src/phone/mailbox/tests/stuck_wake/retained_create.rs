use super::{
    child_fixture, close_child, run_child, set_mock_pty_write_failure, wake_message_to_target, Cut,
    CHILD, WAIT,
};
use std::sync::atomic::Ordering;

#[tokio::test]
async fn issue_6094_unarmed() {
    if std::env::var_os(CHILD).is_none() {
        run_child(concat!(
            "phone::mailbox::tests::stuck_wake::retained_create::",
            "issue_6094_unarmed"
        ))
        .await;
        return;
    }

    let child = child_fixture(None).await;
    *child.control.collision_visits.lock().unwrap() = Some(Vec::new());
    let app = child.fixture.app.handle();
    set_mock_pty_write_failure(app, true);
    let msg = wake_message_to_target();
    let error = tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &msg))
        .await
        .unwrap()
        .unwrap_err();
    let control = &child.control;
    let receipts = control.receipts.lock().unwrap().clone();
    let mut ordered = receipts.iter();
    let inserted = ordered.find(|r| r.cut == Cut::Inserted).unwrap();
    assert!(inserted.binding.is_some());
    for cut in [Cut::BeforeMetadata, Cut::BeforeBackendSpawn] {
        let receipt = ordered.find(|r| r.cut == cut).expect("missing ordered cut");
        assert_eq!(receipt.operation, inserted.operation);
        assert_eq!(receipt.binding, inserted.binding);
    }
    let visits = control.collision_visits.lock().unwrap().take().unwrap();
    let arm = visits
        .iter()
        .position(|&v| v == "arm")
        .expect("missing arm");
    assert_eq!(
        visits.get(arm..arm + 4),
        Some(&["arm", "snapshot", "previous", "spawn"][..])
    );
    assert!(control.mock_backend.load(Ordering::Acquire));
    assert!(error.contains("stage=inject_failed"), "{error}");
    assert!(!control.consumed.load(Ordering::Acquire));
    close_child(&child.coordinator).await;
}
use super::{is_permanent_delivery_error, Window};

macro_rules! isolated {
    ($name:ident, $body:expr) => {
        #[tokio::test]
        async fn $name() {
            if std::env::var_os(CHILD).is_none() {
                run_child(concat!(
                    "phone::mailbox::tests::stuck_wake::retained_create::",
                    stringify!($name)
                ))
                .await;
                return;
            }
            $body.await
        }
    };
}
use super::super::support_core::MailboxMockPtyBackend;
use super::{
    fixture_control, retained_source_wait_cut, second_message, ChildFixture,
    ReplacementFixtureAction, ReplacementFixtureControl as Control,
};
use crate::config::sessions_persistence::{
    classify_create_carrier_scope, manual_discard_carrier, CreateCarrierScope,
};
use crate::filesystem::directories::canonical_carrier_cwd;
use crate::phone::mailbox::pty_observation::PtyAuthorityState;
use crate::pty::backend_kind::SessionBackendKind;
use crate::pty::manager::PtyManager;
use crate::session::manager::{
    acquire_carrier_mutation_permit, PendingCreateBinding, SessionManager,
};
use crate::session::selection::ReplacementFixtureReceipt as Receipt;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use uuid::Uuid;

impl ChildFixture {
    fn routes(&self) -> Arc<Mutex<PtyManager>> {
        self.fixture.app.handle().pty_routes().clone()
    }
    fn activity(&self) -> (usize, u32, Vec<Uuid>) {
        let backend = self
            .routes()
            .lock()
            .unwrap()
            .backend_for_kind(SessionBackendKind::LocalProcess);
        let mock = backend
            .as_any()
            .downcast_ref::<MailboxMockPtyBackend>()
            .unwrap();
        let mut live: Vec<_> = mock.live.lock().unwrap().iter().copied().collect();
        live.sort();
        (
            mock.kill_attempts.load(Ordering::Acquire),
            mock.write_attempts.load(Ordering::Acquire),
            live,
        )
    }
    async fn manager(&self) -> SessionManager {
        self.fixture
            .app
            .handle()
            .pty_sessions()
            .read()
            .await
            .clone()
    }
    async fn protected(&self, preparing: Option<Uuid>) -> (Uuid, Uuid, u64, u64) {
        let manager = self.manager().await;
        let permit = acquire_carrier_mutation_permit().await;
        let cwd = &self.fixture.target_cwd;
        let msg = wake_message_to_target();
        let CreateCarrierScope::Protected {
            target,
            session_id,
            token,
            version,
            epoch,
            preparing_owner,
        } = classify_create_carrier_scope(&permit, &msg.to, cwd)
        else {
            panic!("missing protection")
        };
        assert_eq!(preparing_owner, preparing);
        if preparing.is_none() {
            // Manual discard takes the canonical source, as the real close path passes it.
            let source = canonical_carrier_cwd(cwd).unwrap();
            manager
                .with_current_carrier_snapshot(&permit, |current| {
                    assert!(
                        manual_discard_carrier(&permit, &source, &target, session_id, current)
                            .is_some()
                    );
                })
                .await;
        }
        (session_id, token, version, epoch)
    }
    async fn shutdown(&self, safe: bool) {
        self.coordinator.shutdown_token().cancel();
        let report = tokio::time::timeout(WAIT, self.coordinator.close_and_join())
            .await
            .unwrap();
        assert_eq!(report.persistence_safe, safe, "{:?}", report.retained);
        assert_eq!(report.retained.is_empty(), safe);
        assert_eq!(
            self.coordinator.fixture_root_count(),
            Some(usize::from(!safe))
        );
    }
    fn fresh(&self) -> (Arc<Control>, oneshot::Sender<()>) {
        let (resume, gate) = oneshot::channel();
        let fresh = fixture_control(Some(gate));
        *self
            .poller
            .test_hooks
            .as_ref()
            .unwrap()
            .replacement_fixture
            .lock()
            .unwrap() = Some(fresh.clone());
        (fresh, resume)
    }
    async fn second(&self) {
        let (fresh, hold) = self.fresh();
        let msg = second_message();
        tokio::select! {
            _=retained_source_wait_cut(&fresh,Cut::SourceCoreEntered)=>(),
            result=self.poller.deliver_wake(self.fixture.app.handle(),&msg)=>{
                panic!("second wake ended early {:?}",result.err())
            }
        }
        drop(hold);
        close_child(&self.coordinator).await;
    }
}
fn pause(c: &Control, cut: Cut) -> oneshot::Sender<()> {
    let (tx, resume) = oneshot::channel();
    c.actions
        .lock()
        .unwrap()
        .push(ReplacementFixtureAction::Pause { cut, resume });
    tx
}
async fn prior_failure(
    child: &ChildFixture,
    metadata: oneshot::Sender<()>,
    rollback: oneshot::Sender<()>,
) {
    let c = &child.control;
    retained_source_wait_cut(c, Cut::BeforeMetadata).await;
    c.check_pending(&child.coordinator);
    let cwd = &child.fixture.target_cwd;
    let away = cwd.with_extension("away");
    std::fs::rename(cwd, &away).unwrap();
    std::fs::create_dir(cwd).unwrap();
    metadata.send(()).unwrap();
    retained_source_wait_cut(c, Cut::BeforeRollback).await;
    let observed = c.observe_owner(&child.coordinator).unwrap();
    assert!(observed.source_stop.is_some() && !observed.rollback_completed());
    std::fs::remove_dir(cwd).unwrap();
    std::fs::rename(away, cwd).unwrap();
    rollback.send(()).unwrap();
}
async fn first(child: &ChildFixture, site: &'static str) -> String {
    let c = &child.control;
    let app = child.fixture.app.handle();
    let msg = wake_message_to_target();
    set_mock_pty_write_failure(app, true);
    let wake = child.poller.deliver_wake(app, &msg);
    if site == "prior" {
        let meta = pause(c, Cut::BeforeMetadata);
        let rollback = pause(c, Cut::BeforeRollback);
        tokio::join!(wake, prior_failure(child, meta, rollback))
            .0
            .unwrap_err()
    } else {
        *c.collision.lock().unwrap() = Some(site);
        *c.collision_visits.lock().unwrap() = Some(Vec::new());
        wake.await.unwrap_err()
    }
}
fn counted(error: &str) {
    assert!(!is_permanent_delivery_error(error));
    assert!(
        error.contains("stage=create_retained rollback=done"),
        "{error}"
    );
}
fn events(c: &Control, prior: bool) {
    let mut expected = vec!["claim", "abort", "drop"];
    if prior {
        expected.push("coercion");
    }
    expected.extend(["peer", "transfer"]);
    assert_eq!(c.events(), expected);
}
fn validate(log: &Window, c: &Control, site: &str) {
    let receipts = c.receipts.lock().unwrap();
    let inserted = receipts.iter().find(|r| r.cut == Cut::Inserted).unwrap();
    assert!(!receipts
        .iter()
        .any(|r| matches!(r.cut, Cut::BeforeBackendSpawn | Cut::BeforeCommit)));
    let id = inserted.binding.unwrap().session_id();
    let ids = format!("operation={} session={id}", inserted.operation);
    let lines = log.log.lines.lock().unwrap();
    let has = |tag: &str| lines.iter().any(|l| l.contains(&ids) && l.contains(tag));
    if site == "prior" {
        assert!(lines.iter().any(|l| l.contains(&ids)
            && l.contains("final=source_stop")
            && l.contains("incoming=Err")));
    } else {
        assert!(c.consumed.load(Ordering::Acquire));
        let visits = c.collision_visits.lock().unwrap().take().unwrap();
        let arm = visits.iter().position(|&v| v == "arm").unwrap();
        assert_eq!(visits.last(), Some(&site));
        assert_eq!(visits[arm + 1], "snapshot");
        assert!(has(&format!("validation=pty_{site}_busy")));
        assert!(has("revalidate=backend"));
        assert!(has("final=owned_blocked_bound incoming=Err"));
    }
}
const STEPS: [&str; 4] = ["preclaim", "claimed", "reservation", "final"];
async fn success(site: &'static str, second: bool, busy: bool) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    let before = child.activity();
    if busy {
        c.contend(child.routes(), STEPS.map(|s| (s, 10)).to_vec());
    }
    let resume = pause(c, Cut::BeforeTerminalRemoval);
    let (error, binding) = tokio::time::timeout(WAIT, async {
        let wake = first(&child, site);
        tokio::pin!(wake);
        let receipt = tokio::select! {
            receipt = retained_source_wait_cut(c, Cut::BeforeTerminalRemoval) => receipt,
            error = &mut wake => panic!("wake ended before terminal removal: {error}"),
        };
        let owner = c.observe_owner(&child.coordinator).unwrap();
        assert!(owner.rollback_completed() && owner.preparing_released() && owner.transferred());
        assert!(owner.terminal && owner.cleanup_claimed());
        assert_eq!(owner.source_returned_failed(), Some(true));
        assert_eq!(owner.reservations, (false, false));
        c.check_no_launch(&child.coordinator);
        resume.send(()).unwrap();
        (wake.await, receipt.binding.unwrap())
    })
    .await
    .unwrap();
    counted(&error);
    validate(&log, c, site);
    events(c, site == "prior");
    if busy {
        let expected: Vec<_> = STEPS.into_iter().flat_map(|s| [s; 10]).collect();
        assert_eq!(c.release_probe(), expected);
    }
    assert_eq!(child.activity(), before);
    assert_eq!(child.coordinator.fixture_root_count(), Some(0));
    assert!(child
        .manager()
        .await
        .get_pending_session(binding)
        .await
        .is_none());
    child.protected(None).await;
    if second {
        tokio::time::timeout(WAIT, child.second()).await.unwrap();
    } else {
        child.shutdown(true).await;
    }
}
isolated!(issue_6094_snapshot_busy, success("snapshot", false, false));
isolated!(issue_6094_previous_busy, success("previous", false, false));
isolated!(issue_6094_prior_rollback, success("prior", false, false));
isolated!(
    issue_6094_release_busy_snapshot,
    success("snapshot", true, true)
);
isolated!(
    issue_6094_release_busy_previous,
    success("previous", true, true)
);
isolated!(issue_6094_release_busy_prior, success("prior", true, true));

async fn deadline(stage: &'static str, site: &'static str) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    c.contend(child.routes(), vec![(stage, usize::MAX)]);
    let prior = site == "prior";
    if prior {
        c.release_at_coercion();
    }
    let started = tokio::time::Instant::now();
    let error = tokio::time::timeout(WAIT, first(&child, site))
        .await
        .unwrap();
    assert!(started.elapsed() >= std::time::Duration::from_secs(2));
    let busy = c.release_probe();
    assert!(busy.len() > 10 && busy.iter().all(|&v| v == stage));
    let obs = c.observe_owner(&child.coordinator).unwrap();
    let handoff = matches!(stage, "reservation" | "final");
    if handoff {
        counted(&error);
        events(c, false);
    } else {
        assert!(error.contains("rollback=none"), "{error}");
        let mut expected = vec![];
        if stage == "claimed" {
            expected.push("claim");
        }
        if prior {
            expected.extend(["coercion", "release"]);
        }
        assert_eq!(c.events(), expected);
    }
    assert_eq!(obs.rollback_completed(), handoff);
    assert!(!obs.terminal && !obs.transferred());
    assert_eq!(obs.cleanup_claimed(), stage != "preclaim");
    let lines = log.log.lines.lock().unwrap().clone();
    assert!(lines
        .iter()
        .any(|l| l.contains(&format!("reason={stage}"))
            || l.contains(&format!("verification={stage}"))));
    if prior {
        // The PTY is free here, so only the recorded failure can refuse the peer.
        let reason = if stage == "preclaim" {
            "prior-failure"
        } else {
            "prior-proof"
        };
        let refusal = format!("rollback=refused stage=peer reason={reason} ");
        assert_eq!(lines.iter().filter(|l| l.contains(&refusal)).count(), 1);
    }
    let before = c.events();
    child.shutdown(false).await;
    assert_eq!(before, c.events());
}
isolated!(
    issue_6094_release_busy_preclaim_deadline,
    deadline("preclaim", "prior")
);
isolated!(
    issue_6094_release_busy_claimed_deadline,
    deadline("claimed", "snapshot")
);
isolated!(
    issue_6094_release_busy_claimed_deadline_prior,
    deadline("claimed", "prior")
);
isolated!(
    issue_6094_release_busy_reservation_deadline,
    deadline("reservation", "snapshot")
);
isolated!(
    issue_6094_release_busy_final_deadline,
    deadline("final", "snapshot")
);

/// The second wake runs beside the first, as its own operation with its own session.
fn check_both_wakes(child: &ChildFixture, w1: &Receipt, w2: &Receipt) {
    assert_ne!(w1.operation, w2.operation);
    assert_ne!(w1.binding, w2.binding);
    assert_eq!(child.coordinator.fixture_root_count(), Some(2));
}
async fn overlap(site: &'static str) {
    let child = child_fixture(None).await;
    let c = &child.control;
    let retry = c.pause_retry();
    c.contend(child.routes(), vec![("final", 1)]);
    let one = first(&child, site);
    tokio::pin!(one);
    tokio::select! {
        ()=c.waiting_retry()=>(),
        e=&mut one=>panic!("no retry {e}")
    }
    assert_eq!(c.release_probe(), ["final"]);
    events(c, site == "prior");
    let w1 = retained_source_wait_cut(c, Cut::Inserted).await;
    let (fresh, resume) = child.fresh();
    *fresh.collision.lock().unwrap() = Some("snapshot");
    let msg = second_message();
    let two = child.poller.deliver_wake(child.fixture.app.handle(), &msg);
    tokio::pin!(two);
    let w2 = tokio::select! {
        r=retained_source_wait_cut(&fresh,Cut::SourceCoreEntered)=>r,
        e=&mut two=>panic!("W2 stopped {:?}",e.err()),
        e=&mut one=>panic!("W1 stopped {e}")
    };
    check_both_wakes(&child, &w1, &w2);
    let before = child.protected(Some(w2.operation)).await;
    let state = fresh.fingerprint(&child.coordinator);
    retry.send(()).unwrap();
    counted(&one.await);
    assert_eq!(child.coordinator.fixture_root_count(), Some(1));
    assert!(c.observe_owner(&child.coordinator).is_none());
    assert_eq!(fresh.fingerprint(&child.coordinator), state);
    assert_eq!(child.protected(Some(w2.operation)).await, before);
    resume.send(()).unwrap();
    counted(&two.await.unwrap_err());
    assert!(fresh.consumed.load(Ordering::Acquire));
    events(&fresh, false);
    assert_eq!(child.protected(None).await.0, before.0);
    child.shutdown(true).await;
}
async fn bounded_overlap(site: &'static str) {
    tokio::time::timeout(WAIT, overlap(site)).await.unwrap();
}
isolated!(
    issue_6094_successor_overlap_snapshot,
    bounded_overlap("snapshot")
);
isolated!(issue_6094_successor_overlap_prior, bounded_overlap("prior"));

async fn context() {
    let log = Window::install();
    let child = child_fixture(None).await;
    let config = child.fixture.app.handle().pty_settings();
    for agent in &mut config.write().await.agents {
        agent.instructions_filename = Some("AGENTS.md".into());
    }
    let before = child.activity();
    let c = &child.control;
    c.refuse_context();
    let error = tokio::time::timeout(WAIT, first(&child, "context"))
        .await
        .unwrap();
    counted(&error);
    let r = retained_source_wait_cut(c, Cut::Inserted).await;
    let ids = format!(
        "operation={} session={}",
        r.operation,
        r.binding.unwrap().session_id()
    );
    let lines = log.log.lines.lock().unwrap().clone();
    let matched: Vec<_> = lines.iter().filter(|l| l.contains(&ids)).collect();
    assert_eq!(
        matched
            .iter()
            .filter(|l| l.contains("context_effect_refused"))
            .count(),
        1
    );
    let observation = matched
        .iter()
        .position(|l| l.contains("context_effect_refused"))
        .unwrap();
    let decision = matched
        .iter()
        .position(|l| l.contains("final=body_retained"))
        .unwrap();
    assert!(observation < decision);
    assert_eq!(child.activity(), before);
    child.shutdown(true).await;
}
isolated!(issue_6094_context_refused, context());

async fn no_release(cut: Cut) {
    let child = child_fixture(None).await;
    let c = &child.control;
    let captured = c.capture(cut);
    let resume = pause(c, cut);
    let msg = wake_message_to_target();
    let app = child.fixture.app.handle();
    let transferred = cut == Cut::BeforeTerminalRemoval;
    set_mock_pty_write_failure(app, !transferred);
    let result = tokio::time::timeout(WAIT, async {
        tokio::join!(child.poller.deliver_wake(app, &msg), async {
            let owned = captured.await.unwrap();
            let receipt = retained_source_wait_cut(c, cut).await;
            let state = c.fingerprint(&child.coordinator);
            let activity = child.activity();
            let preparing = (!transferred).then_some(receipt.operation);
            let protection = child.protected(preparing).await;
            let manager = child.manager().await;
            owned
                .check_refusal(&manager, &child.routes(), transferred)
                .await;
            assert_eq!(state, c.fingerprint(&child.coordinator));
            assert_eq!(activity, child.activity());
            assert_eq!(protection, child.protected(preparing).await);
            resume.send(()).unwrap();
        })
        .0
    })
    .await
    .unwrap();
    if transferred {
        assert!(result.is_ok());
    } else {
        assert!(result.unwrap_err().contains("inject_failed"));
    }
    close_child(&child.coordinator).await;
}
isolated!(
    issue_6094_no_release_launch,
    no_release(Cut::BeforeFinalizer)
);
isolated!(
    issue_6094_no_release_transfer,
    no_release(Cut::BeforeTerminalRemoval)
);

async fn isolated_checks(poison: bool) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    let captured = c.capture(Cut::BeforeMetadata);
    let resume = pause(c, Cut::BeforeMetadata);
    let (error, ()) = tokio::time::timeout(WAIT, async {
        tokio::join!(first(&child, "snapshot"), async {
            let owned = captured.await.unwrap();
            if poison {
                let ids = owned.poison_context(&child.coordinator);
                let lines = log.log.lines.lock().unwrap();
                let matching: Vec<_> = lines.iter().filter(|l| l.contains(&ids)).collect();
                assert_eq!(matching.len(), 1);
                assert!(matching[0].contains("context_effect_refused"));
            } else {
                let _permit = acquire_carrier_mutation_permit().await;
                owned.isolated_claims(&child.coordinator);
                drop(_permit);
                let manager = child.manager().await;
                let (routes, backend) = super::super::support_core::make_test_pty_manager();
                let binding = owned.binding().unwrap();
                backend.set_live(binding.session_id());
                owned
                    .reject_runtime(&child.coordinator, &manager, &routes, "runtime-mismatch")
                    .await;
                assert_eq!(backend.kill_attempts.load(Ordering::Acquire), 0);
                assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let _guard = routes.lock().unwrap();
                    panic!("isolated PTY poison");
                }))
                .is_err());
                owned
                    .reject_runtime(&child.coordinator, &manager, &routes, "preclaim")
                    .await;
            }
            resume.send(()).unwrap();
        })
    })
    .await
    .unwrap();
    counted(&error);
    child.shutdown(true).await;
}
isolated!(issue_6094_no_release_isolated, isolated_checks(false));
isolated!(issue_6094_context_refused_poison, isolated_checks(true));

// #6153: B was launched and never published, so the cleanup must close it first.
use crate::pty::backend::NativeExit;

const LATE_STEPS: [&str; 4] = ["preclaim", "absence", "reservation", "final"];

impl ChildFixture {
    fn mock<T>(&self, read: impl FnOnce(&MailboxMockPtyBackend) -> T) -> T {
        let backend = self
            .routes()
            .lock()
            .unwrap()
            .backend_for_kind(SessionBackendKind::LocalProcess);
        read(backend.as_any().downcast_ref().unwrap())
    }
    fn next_exit(&self, exit: NativeExit) {
        self.mock(|mock| *mock.next_exit.lock().unwrap() = Some(exit));
    }
    /// Runs a wake to its error. `collision` names the post-launch point where the PTY is
    /// found busy; `None` provokes no collision, so the caller's own cut stops the create.
    async fn late_wake(&self, collision: Option<&'static str>) -> String {
        *self.control.collision.lock().unwrap() = collision.map(|_| "previous");
        *self.control.late.lock().unwrap() = collision;
        let msg = wake_message_to_target();
        let wake = self.poller.deliver_wake(self.fixture.app.handle(), &msg);
        tokio::time::timeout(WAIT, wake).await.unwrap().unwrap_err()
    }
    /// A second wake reaches its own launch. Returns the arguments of that launch.
    async fn second_launch(&self) -> Vec<String> {
        let (fresh, _resume) = self.fresh();
        fresh.actions.lock().unwrap().clear();
        let _hold = pause(&fresh, Cut::BeforeCommit);
        let msg = second_message();
        tokio::select! {
            _ = retained_source_wait_cut(&fresh, Cut::BeforeCommit) => (),
            result = self.poller.deliver_wake(self.fixture.app.handle(), &msg) => {
                panic!("second wake ended early {:?}", result.err())
            }
        }
        fresh.launched(&self.coordinator)
    }
    async fn starts_fresh(&self, id: Uuid) -> bool {
        let row = self.manager().await.get_session(id).await.unwrap();
        row.start_fresh_on_restore
    }
}
/// The log lines of this wake's own operation and B.
fn own_lines(log: &Window, c: &Control) -> Vec<String> {
    let receipts = c.receipts.lock().unwrap();
    let inserted = receipts.iter().find(|r| r.cut == Cut::Inserted).unwrap();
    let id = inserted.binding.unwrap().session_id();
    let ids = format!("operation={} session={id}", inserted.operation);
    let lines = log.log.lines.lock().unwrap();
    lines.iter().filter(|l| l.contains(&ids)).cloned().collect()
}
fn has(lines: &[String], tag: &str) -> bool {
    lines.iter().any(|line| line.contains(tag))
}
fn check_point(lines: &[String], point: &str) {
    let last = match point {
        "prompt" => "final=owned_blocked_bound incoming=Err",
        _ => "final=body_retained incoming=Retained",
    };
    assert!(has(lines, "validation=pty_previous_busy"), "{lines:?}");
    assert!(has(lines, last), "{lines:?}");
}
fn check_released_owner(child: &ChildFixture) {
    let owner = child.control.observe_owner(&child.coordinator).unwrap();
    assert!(owner.rollback_completed() && owner.preparing_released() && owner.transferred());
    assert!(owner.terminal && owner.cleanup_claimed());
    assert_eq!(owner.reservations, (false, false));
}
fn check_released_report(log: &Window, c: &Control, point: &str, error: &str) {
    assert!(!is_permanent_delivery_error(error));
    let done = "stage=create_retained rollback=done_postlaunch";
    assert!(error.contains(done), "{error}");
    let lines = own_lines(log, c);
    check_point(&lines, point);
    let warn = "rollback=done stage=peer_postlaunch";
    assert!(has(&lines, warn), "{lines:?}");
    assert_eq!(c.events(), ["peer_postlaunch"]);
}
async fn check_row_gone(child: &ChildFixture, binding: PendingCreateBinding) {
    let manager = child.manager().await;
    assert!(manager.get_pending_session(binding).await.is_none());
    assert!(manager.get_session(binding.session_id()).await.is_none());
}
async fn released(point: &'static str, busy: bool) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    let before = child.activity();
    let (previous, ..) = child.protected(None).await;
    let fresh = child.starts_fresh(previous).await;
    child.next_exit(NativeExit::Observed);
    if busy {
        c.contend(child.routes(), LATE_STEPS.map(|s| (s, 10)).to_vec());
    }
    let resume = pause(c, Cut::BeforeTerminalRemoval);
    let (error, binding, args) = {
        let wake = child.late_wake(Some(point));
        tokio::pin!(wake);
        let receipt = tokio::select! {
            receipt = retained_source_wait_cut(c, Cut::BeforeTerminalRemoval) => receipt,
            error = &mut wake => panic!("wake ended before terminal removal: {error}"),
        };
        let args = c.launched(&child.coordinator);
        check_released_owner(&child);
        resume.send(()).unwrap();
        (wake.await, receipt.binding.unwrap(), args)
    };
    check_released_report(&log, c, point, &error);
    if busy {
        let expected: Vec<_> = LATE_STEPS.into_iter().flat_map(|s| [s; 10]).collect();
        assert_eq!(c.release_probe(), expected);
    }
    assert_eq!(child.activity(), (before.0 + 1, before.1, before.2));
    assert_eq!(child.coordinator.fixture_root_count(), Some(0));
    check_row_gone(&child, binding).await;
    assert_eq!(child.protected(None).await.0, previous);
    assert_eq!(child.starts_fresh(previous).await, fresh);

    let second = tokio::time::timeout(WAIT, child.second_launch())
        .await
        .unwrap();
    assert_eq!(second, args);
    assert!(args.join(" ").contains("resume --last"), "{args:?}");
    close_child(&child.coordinator).await;
}
isolated!(issue_6153_prompt_released, released("prompt", false));
isolated!(issue_6153_commit_released, released("commit", false));
isolated!(issue_6153_prompt_released_busy, released("prompt", true));
isolated!(issue_6153_commit_released_busy, released("commit", true));

impl ChildFixture {
    /// B's row and A's `Preparing` are intact, and another wake expires without a launch.
    async fn still_held(&self) {
        let receipt = retained_source_wait_cut(&self.control, Cut::Inserted).await;
        let binding = receipt.binding.unwrap();
        let manager = self.manager().await;
        assert!(manager.get_pending_session(binding).await.is_some());
        let before = self.protected(Some(receipt.operation)).await;
        let activity = self.activity();
        let (fresh, _resume) = self.fresh();
        let hooks = self.poller.test_hooks.as_ref().unwrap();
        *hooks.wake_delivery_deadline.lock().unwrap() = Some(std::time::Duration::from_secs(1));
        let msg = second_message();
        let wake = self.poller.deliver_wake(self.fixture.app.handle(), &msg);
        let error = tokio::time::timeout(WAIT, wake).await.unwrap().unwrap_err();
        assert!(error.contains("stage=deadline"), "{error}");
        assert!(fresh.receipts.lock().unwrap().is_empty());
        assert_eq!(self.activity(), activity);
        assert_eq!(self.protected(Some(receipt.operation)).await, before);
    }
    fn check_refused(&self, log: &Window, error: &str, reason: &str) {
        assert!(error.contains("rollback=none"), "{error}");
        let lines = own_lines(log, &self.control);
        let refusal = format!("rollback=refused stage=peer_postlaunch reason={reason} ");
        assert!(has(&lines, &refusal), "{lines:?}");
        assert!(self.control.events().is_empty());
    }
}

async fn unconfirmed_exit(reason: &'static str) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let (gate, reaped) = std::sync::mpsc::channel::<Result<(), String>>();
    match reason {
        "exit-timeout" | "exit-wait-failed" => {
            let reaper = std::thread::spawn(move || reaped.recv().unwrap_or(Ok(())));
            child.next_exit(NativeExit::Reaping(reaper));
        }
        "kill" => child.mock(|mock| mock.fail_kill_once.store(true, Ordering::Release)),
        _ => (),
    }
    if reason == "exit-wait-failed" {
        gate.send(Err("wait".into())).unwrap();
    }
    let kills = child.activity().0;
    let error = child.late_wake(Some("prompt")).await;
    child.check_refused(&log, &error, reason);
    let recorded = child.control.rollback_error(&child.coordinator);
    assert_eq!(recorded.as_deref(), Some(reason));
    assert_eq!(child.activity().0, kills + 1);
    child.still_held().await;
    child.shutdown(false).await;
    assert_eq!(child.activity().0, kills + 1);
    drop(gate);
}
isolated!(issue_6153_exit_timeout, unconfirmed_exit("exit-timeout"));
isolated!(
    issue_6153_exit_unobserved,
    unconfirmed_exit("exit-unobserved")
);
isolated!(
    issue_6153_exit_wait_failed,
    unconfirmed_exit("exit-wait-failed")
);
isolated!(issue_6153_kill_failed, unconfirmed_exit("kill"));

async fn already_gone() {
    let child = child_fixture(None).await;
    let c = &child.control;
    let kills = child.activity().0;
    let resume = pause(c, Cut::BeforeCommit);
    let (error, ()) = tokio::join!(child.late_wake(None), async {
        let receipt = retained_source_wait_cut(c, Cut::BeforeCommit).await;
        let id = receipt.binding.unwrap().session_id();
        let routes = child.routes();
        let routes = routes.lock().unwrap();
        routes
            .kill_for_kind(id, SessionBackendKind::LocalProcess)
            .unwrap();
        resume.send(()).unwrap();
    });
    assert!(error.contains("rollback=done_postlaunch"), "{error}");
    assert_eq!(child.activity().0, kills + 1, "only the test's own kill");
    child.protected(None).await;
    child.shutdown(true).await;
}
isolated!(issue_6153_already_gone, already_gone());

async fn published() {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    let captured = c.capture(Cut::AfterDisarm);
    let resume = pause(c, Cut::AfterDisarm);
    let (error, (owned, state, activity)) = tokio::join!(child.late_wake(None), async {
        let owned = captured.await.unwrap();
        retained_source_wait_cut(c, Cut::AfterDisarm).await;
        let observed = (c.fingerprint(&child.coordinator), child.activity());
        drop(resume);
        (owned, observed.0, observed.1)
    });
    assert!(error.contains("rollback=none"), "{error}");
    let lines = own_lines(&log, c);
    let refusal = "rollback=refused stage=peer reason=prior-proof ";
    assert!(has(&lines, refusal), "{lines:?}");
    let refused = owned
        .try_rollback_failed_create(&child.manager().await, &child.routes(), "published")
        .await;
    assert_eq!(refused, Err("row-missing"));
    assert_eq!(c.fingerprint(&child.coordinator), state);
    assert_eq!(child.activity(), activity);
    let id = owned.binding().unwrap().session_id();
    assert!(activity.2.contains(&id));
    assert!(child.manager().await.get_session(id).await.is_some());
    close_child(&child.coordinator).await;
}
isolated!(issue_6153_published_untouched, published());

async fn kill_without_pty_lock() {
    let child = child_fixture(None).await;
    let routes = Arc::downgrade(&child.routes());
    child.mock(|mock| *mock.watched_pty.lock().unwrap() = Some(routes));
    child.next_exit(NativeExit::Observed);
    let error = child.late_wake(Some("prompt")).await;
    let free = child.mock(|mock| mock.pty_free_at_kill.lock().unwrap().clone());
    assert_eq!(free, [true]);
    assert!(error.contains("rollback=done_postlaunch"), "{error}");
    child.shutdown(true).await;
}
isolated!(issue_6153_kill_without_pty_lock, kill_without_pty_lock());

async fn late_deadline(stage: &'static str) {
    let log = Window::install();
    let child = child_fixture(None).await;
    let c = &child.control;
    let kills = child.activity().0;
    child.next_exit(NativeExit::Observed);
    c.contend(child.routes(), vec![(stage, usize::MAX)]);
    let started = tokio::time::Instant::now();
    let (error, ()) = tokio::join!(child.late_wake(Some("prompt")), async {
        while c.busy() == 0 {
            tokio::task::yield_now().await;
        }
        // The 2 s window just started, so this permit is taken between two attempts.
        let limit = std::time::Duration::from_secs(1);
        let permit = tokio::time::timeout(limit, acquire_carrier_mutation_permit()).await;
        drop(permit.expect("carrier permit during the retries"));
    });
    assert!(started.elapsed() >= std::time::Duration::from_secs(2));
    let busy = c.release_probe();
    assert!(busy.len() > 10 && busy.iter().all(|&site| site == stage));
    child.check_refused(&log, &error, stage);
    let claimed = stage == "absence";
    let owner = c.observe_owner(&child.coordinator).unwrap();
    assert_eq!(owner.cleanup_claimed(), claimed);
    assert!(!owner.rollback_completed() && !owner.preparing_released());
    assert_eq!(child.activity().0, kills + usize::from(claimed));
    child.still_held().await;
    child.shutdown(false).await;
}
isolated!(issue_6153_preclaim_deadline, late_deadline("preclaim"));
isolated!(issue_6153_absence_deadline, late_deadline("absence"));

async fn late_successor() {
    let child = child_fixture(None).await;
    let c = &child.control;
    child.next_exit(NativeExit::Observed);
    let retry = c.pause_retry();
    c.contend(child.routes(), vec![("final", 1)]);
    let one = child.late_wake(Some("prompt"));
    tokio::pin!(one);
    tokio::select! {
        () = c.waiting_retry() => (),
        error = &mut one => panic!("no retry {error}"),
    }
    assert_eq!(c.release_probe(), ["final"]);
    let (fresh, _resume) = child.fresh();
    let msg = second_message();
    let two = child.poller.deliver_wake(child.fixture.app.handle(), &msg);
    tokio::pin!(two);
    let successor = tokio::select! {
        receipt = retained_source_wait_cut(&fresh, Cut::SourceCoreEntered) => receipt,
        result = &mut two => panic!("second wake stopped {:?}", result.err()),
        error = &mut one => panic!("first wake stopped {error}"),
    };
    assert_eq!(child.coordinator.fixture_root_count(), Some(2));
    let before = child.protected(Some(successor.operation)).await;
    let state = fresh.fingerprint(&child.coordinator);
    retry.send(()).unwrap();
    let error = one.await;
    assert!(error.contains("rollback=done_postlaunch"), "{error}");
    assert_eq!(child.coordinator.fixture_root_count(), Some(1));
    assert!(c.observe_owner(&child.coordinator).is_none());
    assert_eq!(fresh.fingerprint(&child.coordinator), state);
    assert_eq!(child.protected(Some(successor.operation)).await, before);
    close_child(&child.coordinator).await;
}
isolated!(issue_6153_successor_overlap, late_successor());

/// The create returns `Err` after the launch. With `closing`, its own cleanup finds the PTY
/// busy until it gives up, so the shutdown of AC is what cleans B.
async fn create_error(observed: bool, closing: bool) {
    let child = child_fixture(None).await;
    let c = &child.control;
    c.ticket_only.store(true, Ordering::Release);
    let failure = ReplacementFixtureAction::SimulatedPrecommitFailure;
    c.actions.lock().unwrap().push(failure);
    if observed {
        child.next_exit(NativeExit::Observed);
    }
    let (kills, _, live) = child.activity();
    if closing {
        c.contend(child.routes(), vec![("preclaim", usize::MAX)]);
    }
    let msg = wake_message_to_target();
    let wake = child.poller.deliver_wake(child.fixture.app.handle(), &msg);
    let error = tokio::time::timeout(WAIT, wake).await.unwrap().unwrap_err();
    let receipt = retained_source_wait_cut(c, Cut::Inserted).await;
    let binding = receipt.binding.unwrap();
    if closing {
        let busy = c.release_probe();
        assert!(busy.len() > 10 && busy.iter().all(|&site| site == "preclaim"));
        assert_eq!(
            child.activity().0,
            kills,
            "nothing was killed before closing"
        );
        let owner = c.observe_owner(&child.coordinator).unwrap();
        assert!(!owner.cleanup_claimed());
        child.protected(Some(receipt.operation)).await;
        child.shutdown(false).await;
    } else {
        assert!(error.contains("simulated fixture precommit"), "{error}");
        let entries = usize::from(!observed);
        assert_eq!(child.coordinator.fixture_root_count(), Some(entries));
    }
    assert_eq!(child.activity().0, kills + 1);
    let row = child.manager().await.get_pending_session(binding).await;
    assert_eq!(row.is_none(), observed);
    let preparing = (!observed).then_some(receipt.operation);
    child.protected(preparing).await;
    if observed {
        assert_eq!(child.activity().2, live);
    }
    if !closing {
        child.shutdown(observed).await;
    }
}
isolated!(issue_6153_create_error_observed, create_error(true, false));
isolated!(
    issue_6153_create_error_unobserved,
    create_error(false, false)
);
isolated!(issue_6153_close_observed, create_error(true, true));
isolated!(issue_6153_close_unobserved, create_error(false, true));
