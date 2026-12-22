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
use crate::session::manager::{acquire_carrier_mutation_permit, SessionManager};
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
    assert!(observed.source_stop.is_some() && !observed.rollback_completed);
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
        assert!(owner.rollback_completed && owner.preparing_released && owner.transferred);
        assert!(owner.terminal && owner.cleanup_claimed);
        assert_eq!(owner.source_returned_failed, Some(true));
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
    assert_eq!(obs.rollback_completed, handoff);
    assert!(!obs.terminal && !obs.transferred);
    assert_eq!(obs.cleanup_claimed, stage != "preclaim");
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
    assert_ne!(w1.operation, w2.operation);
    assert_ne!(w1.binding, w2.binding);
    assert_eq!(child.coordinator.fixture_root_count(), Some(2));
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
