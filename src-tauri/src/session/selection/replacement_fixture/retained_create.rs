//! Isolated wake observations and contention around actual PTY probes.
use super::{ReplacementFixtureControl, SelectionCoordinator};
use crate::pty::manager::PtyManager;
use crate::session::selection::envelope::OwnedReplacementContinuation;
use crate::session::selection::replacement::{
    LifecycleEffectSlot as Slot, OwnedEffectState as Effect,
    ReplacementCleanupAuthority as Authority, ReplacementStage,
};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

#[derive(Default, Debug)]
pub(super) struct Probe {
    capture: Option<(Cut, oneshot::Sender<OwnedReplacementContinuation>)>,
    steps: Vec<(&'static str, usize)>,
    busy: Vec<&'static str>,
    holder: Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
    pty: std::sync::Weak<Mutex<PtyManager>>,
    events: Vec<&'static str>,
    prior: Option<(Uuid, Uuid, String)>,
    context: bool,
    retry: Option<tokio::sync::oneshot::Receiver<()>>,
    waiting: bool,
    release_at_coercion: bool,
}
impl Probe {
    fn unlock(&mut self) {
        if let Some((release, thread)) = self.holder.take() {
            release.send(()).unwrap();
            thread.join().unwrap();
        }
    }

    fn hold(&mut self) {
        let pty = self.pty.upgrade().unwrap();
        let (ready, acquired) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let limit = Duration::from_secs(8);
        let thread = std::thread::spawn(move || {
            let _guard = pty.lock().unwrap();
            ready.send(()).unwrap();
            gate.recv_timeout(limit).unwrap();
        });
        acquired.recv_timeout(limit).unwrap();
        self.holder = Some((release, thread));
    }
}

impl ReplacementFixtureControl {
    pub(crate) fn contend(&self, pty: Arc<Mutex<PtyManager>>, steps: Vec<(&'static str, usize)>) {
        let mut p = self.probe.lock().unwrap();
        p.pty = Arc::downgrade(&pty);
        p.steps = steps;
    }
    pub(crate) fn release_probe(&self) -> Vec<&'static str> {
        let mut p = self.probe.lock().unwrap();
        p.unlock();
        p.busy.clone()
    }
    /// How many probes found the PTY busy, without releasing it.
    pub(crate) fn busy(&self) -> usize {
        self.probe.lock().unwrap().busy.len()
    }
    /// B was launched and never committed. Returns the arguments of that launch.
    pub(crate) fn launched(&self, coordinator: &SelectionCoordinator) -> Vec<String> {
        let owner = self.owner(coordinator).unwrap();
        let s = owner.state.lock().unwrap();
        let p = s.replacement.as_ref().unwrap();
        assert!(p.committed.is_none());
        assert!(matches!(
            s.effects[Slot::BackendSpawn as usize],
            Effect::Completed { outcome: Ok(_), .. }
        ));
        let launch = p.launch.as_ref().expect("recorded launch");
        launch.info.effective_shell_args.clone().unwrap()
    }
    /// The reason of a rollback effect that completed with `Err`.
    pub(crate) fn rollback_error(&self, coordinator: &SelectionCoordinator) -> Option<String> {
        let owner = self.owner(coordinator)?;
        let s = owner.state.lock().unwrap();
        match &s.effects[Slot::PendingRollback as usize] {
            Effect::Completed { outcome, .. } => outcome.as_ref().err().cloned(),
            _ => None,
        }
    }
    /// Frees the PTY after the failed create rollback and before the peer sees `Retained`.
    pub(crate) fn release_at_coercion(&self) {
        self.probe.lock().unwrap().release_at_coercion = true;
    }
    pub(crate) fn events(&self) -> Vec<&'static str> {
        self.probe.lock().unwrap().events.clone()
    }
    pub(crate) fn refuse_context(&self) {
        self.probe.lock().unwrap().context = true;
    }
    pub(crate) fn pause_retry(&self) -> tokio::sync::oneshot::Sender<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.probe.lock().unwrap().retry = Some(rx);
        tx
    }
    pub(crate) async fn waiting_retry(&self) {
        while !self.probe.lock().unwrap().waiting {
            tokio::task::yield_now().await;
        }
    }
    pub(crate) fn check_no_launch(&self, coordinator: &SelectionCoordinator) {
        let owner = self.owner(coordinator).unwrap();
        let s = owner.state.lock().unwrap();
        let p = s.replacement.as_ref().unwrap();
        assert!(p.launch.is_none() && p.committed.is_none());
        assert!(matches!(
            s.effects[Slot::BackendSpawn as usize],
            Effect::NotStarted
        ));
    }
    pub(crate) fn check_pending(&self, coordinator: &SelectionCoordinator) {
        let owner = self.owner(coordinator).unwrap();
        let s = owner.state.lock().unwrap();
        assert!(matches!(s.stage, ReplacementStage::PendingCreate));
        let p = s.replacement.as_ref().unwrap();
        assert!(p.launch.is_none() && p.committed.is_none());
        assert!(matches!(
            s.effects[Slot::BackendSpawn as usize],
            Effect::NotStarted
        ));
    }
}
impl OwnedReplacementContinuation {
    pub(in crate::session::selection) fn fixture_probe(&self, stage: &'static str, busy: bool) {
        let Some(c) = &self.fixture else { return };
        let mut p = c.probe.lock().unwrap();
        if !p.steps.first().is_some_and(|s| s.0 == stage) {
            return;
        }
        if busy {
            p.busy.push(stage);
            p.steps[0].1 -= 1;
            if p.steps[0].1 == 0 {
                p.unlock();
                p.steps.remove(0);
            }
        } else if p.holder.is_none() {
            p.hold();
        }
    }
    pub(in crate::session::selection) async fn fixture_retry(&self) {
        let Some(c) = &self.fixture else { return };
        let gate = {
            let mut p = c.probe.lock().unwrap();
            p.waiting = true;
            p.retry.take()
        };
        if let Some(rx) = gate {
            rx.await.unwrap();
        }
    }
    pub(in crate::session::selection) fn fixture_context(&self, slot: Slot) {
        let Some(c) = &self.fixture else { return };
        if slot != Slot::ContextPreparation || !c.probe.lock().unwrap().context {
            return;
        }
        let mut s = self.owner.state.lock().unwrap();
        if matches!(s.stage, ReplacementStage::PendingCreate) {
            let effect = &mut s.effects[slot as usize];
            assert!(matches!(effect, Effect::NotStarted));
            *effect = Effect::Completed {
                attempt: Uuid::new_v4(),
                outcome: Ok(None),
            };
            drop(s);
            c.probe.lock().unwrap().context = false;
        }
    }
    pub(crate) fn fixture_milestone(&self, event: &'static str) {
        let Some(c) = &self.fixture else { return };
        let mut probe = c.probe.lock().unwrap();
        probe.events.push(event);
        if event == "coercion" && probe.release_at_coercion {
            assert!(probe.holder.is_some(), "PTY must still be held");
            probe.unlock();
            probe.steps.clear();
            probe.events.push("release");
        }
        if !matches!(event, "coercion" | "peer") {
            return;
        }
        let Ok(s) = self.owner.state.lock() else {
            return;
        };
        let p = s.replacement.as_ref().unwrap();
        if !p.rollback_completed {
            return;
        }
        let Authority::Claimed(nonce) = p.cleanup else {
            panic!()
        };
        let Effect::Completed {
            attempt,
            outcome: Ok(Some(tag)),
        } = &s.effects[Slot::PendingRollback as usize]
        else {
            panic!()
        };
        assert_eq!(tag, "wake-before-spawn");
        let original = s.completion.as_ref().unwrap().as_ref().err().unwrap();
        let mark = (nonce, *attempt, original.clone());
        if event == "coercion" {
            assert_eq!(original, "targetCreateGateUnavailable");
            assert!(p.source_stop.is_some());
            probe.prior = Some(mark);
        } else if p.source_stop.is_some() {
            assert_eq!(probe.prior.as_ref(), Some(&mark));
        }
    }
}

impl ReplacementFixtureControl {
    pub(crate) fn fingerprint(&self, coordinator: &SelectionCoordinator) -> String {
        let owner = self.owner(coordinator).unwrap();
        let s = owner.state.lock().unwrap();
        let p = s.replacement.as_ref().unwrap();
        let effects = s
            .effects
            .iter()
            .map(|e| match e {
                Effect::NotStarted => String::new(),
                Effect::Completed { attempt, outcome } => {
                    format!("completed {attempt} {outcome:?}")
                }
                Effect::Running(a) => format!("running {a}"),
                Effect::Ambiguous(a) => format!("ambiguous {a}"),
            })
            .collect::<Vec<_>>();
        format!(
            "{:?} {:?} {:?} {} {} {} {:?}",
            s.stage,
            p.binding,
            effects,
            p.create_reservation.is_some(),
            p.work_reservation.is_some(),
            p.preparing_nonce,
            p.launch.as_ref().map(|l| l.generation)
        )
    }
}
use super::ReplacementFixtureCut as Cut;
use crate::session::manager::SessionManager;
use crate::session::selection::replacement::{
    OwnedReplacementDescriptor, PendingCleanupEvidence, SourceExecutorObservation,
};
use tokio::sync::oneshot;

impl ReplacementFixtureControl {
    pub(crate) fn capture(&self, cut: Cut) -> oneshot::Receiver<OwnedReplacementContinuation> {
        let (tx, rx) = oneshot::channel();
        self.probe.lock().unwrap().capture = Some((cut, tx));
        rx
    }
    pub(super) fn capture_at(&self, cut: Cut, owned: &OwnedReplacementContinuation) {
        let mut p = self.probe.lock().unwrap();
        if p.capture
            .as_ref()
            .is_some_and(|(selected, _)| *selected == cut)
        {
            p.capture.take().unwrap().1.send(owned.clone()).unwrap();
        }
    }
}
impl OwnedReplacementContinuation {
    pub(crate) async fn check_refusal(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        transferred: bool,
    ) {
        {
            let s = self.owner.state.lock().unwrap();
            let p = s.replacement.as_ref().unwrap();
            assert!(p.launch.is_some());
            assert_eq!(p.work_transferred, transferred);
        }
        assert!(self
            .rollback_retained_wake(manager, pty, "postlaunch")
            .await
            .is_err());
    }
    fn isolated(&self, coordinator: &SelectionCoordinator) -> Self {
        let OwnedReplacementDescriptor::Replacement(d) = &self.owner.descriptor else {
            panic!()
        };
        let prepared =
            coordinator.prepare_owned_replacement((**d).clone(), self.binding().unwrap());
        let owner = prepared.owner;
        let executor_nonce = {
            let mut s = owner.state.lock().unwrap();
            let p = s.replacement.as_mut().unwrap();
            p.preparing_started = true;
            p.source_executor = SourceExecutorObservation::Active;
            s.stage = ReplacementStage::PendingCreate;
            s.executor_nonce
        };
        Self {
            owner,
            executor_nonce,
            coordinator: std::sync::Weak::new(),
            fixture: None,
            source_validation: None,
        }
    }
    pub(crate) fn isolated_claims(&self, coordinator: &SelectionCoordinator) {
        let binding = self.binding().unwrap();
        let attempt = Uuid::new_v4();
        let claim = |c: &Self| {
            c.claim_pending_cleanup_state(
                binding,
                true,
                None,
                Uuid::new_v4(),
                PendingCleanupEvidence::WakeRetainedBeforeSpawn("isolated"),
            )
        };
        assert!(claim(&self.isolated(coordinator)).is_ok());
        for condition in ["completed", "executor", "ambiguous", "claimed"] {
            let mut c = self.isolated(coordinator);
            {
                let mut s = c.owner.state.lock().unwrap();
                let spawn = &mut s.effects[Slot::BackendSpawn as usize];
                match condition {
                    "completed" => {
                        *spawn = Effect::Completed {
                            attempt,
                            outcome: Ok(None),
                        }
                    }
                    "executor" => c.executor_nonce = Uuid::new_v4(),
                    "ambiguous" => {
                        s.effects[Slot::ConfigSeed as usize] = Effect::Ambiguous(attempt);
                    }
                    _ => s.replacement.as_mut().unwrap().cleanup = Authority::Claimed(attempt),
                }
            }
            assert!(claim(&c).is_err(), "{condition}");
            assert!(c.owner.state.lock().unwrap().completion.is_none());
        }
    }
    pub(crate) fn poison_context(&self, coordinator: &SelectionCoordinator) -> String {
        let c = self.isolated(coordinator);
        let ids = format!(
            "operation={} session={}",
            c.operation(),
            c.binding().unwrap().session_id()
        );
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = c.owner.state.lock().unwrap();
            panic!("isolated owner poison");
        }));
        assert!(poisoned.is_err() && c.owner.state.is_poisoned());
        assert!(c.start_effect(Slot::ContextPreparation).is_none());
        ids
    }
}

impl OwnedReplacementContinuation {
    pub(crate) async fn reject_runtime(
        &self,
        coordinator: &SelectionCoordinator,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        reason: &str,
    ) {
        let c = self.isolated(coordinator);
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            c.rollback_retained_wake(manager, pty, "isolated"),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(reason));
        let s = c.owner.state.lock().unwrap();
        assert!(s.completion.is_none());
        assert!(matches!(
            s.effects[Slot::PendingRollback as usize],
            Effect::NotStarted
        ));
    }
}
