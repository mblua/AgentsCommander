//! Test-only fixture for owned replacement continuations (compiled under `cfg(test)`).
//!
//! Owns `ReplacementFixtureControl`, the named `ReplacementFixtureCut` points, the
//! pause/panic `ReplacementFixtureAction`s, the receipts tests read back and helpers
//! that observe or poison the retained owner.
//! It only records and gates; it grants no product authority and changes no finalizer
//! accounting. The real replacement state lives in `replacement`.

mod retained_create;
use std::sync::atomic::Ordering;

use std::sync::{Arc, Mutex, Weak};

use tokio::sync::oneshot;
use uuid::Uuid;

use crate::pty::manager::PtyManager;
use crate::session::manager::{PendingCreateBinding, SessionManager};

use super::envelope::{EnvelopeHold, OwnedReplacementContinuation};
use super::replacement::{LifecycleEffectSlot, OwnedEffectState, ReplacementOwner};
use super::replacement::{OwnedSourceStop, ReplacementCleanupAuthority, SourceExecutorObservation};
use super::{SelectionCoordinator, COORDINATOR_ADMISSION_CAPACITY};

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplacementFixtureCut {
    TicketSubmitted,
    TicketDrained,
    BeforeTerminalRemoval,
    SourceRetainedReturn,
    Inserted,
    BeforeSourceValidation,
    BeforeBackendSpawn,
    BeforeMetadata,
    BeforeRollback,
    ContextNativeEnter,
    ContextNativeReturned,
    SeedNativeEnter,
    SeedNativeReturned,
    SourceCoreEntered,
    BeforeFinalizer,
    BeforeCommit,
    AfterDisarm,
    BeforeCarry,
    BeforePublication,
    PublicationPrepared,
    BeforeRetirement,
    AdapterOutcomeBeforeLeaseDrop,
    AfterReleaseBeforeSend,
    Submitted,
    SubmitFailed,
    Baseline,
    AdapterReturned,
    AdmissionReleased,
    SourceReceived,
    GateLost,
    Drained,
    ReceiverLost,
    WorkerEntered,
    WorkerUnwound,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) enum ReplacementFixtureAction {
    Pause {
        cut: ReplacementFixtureCut,
        resume: oneshot::Receiver<()>,
    },
    PanicOnce {
        cut: ReplacementFixtureCut,
    },
    CommitBeforeDisarmPanicOnce,
    FixtureStopExactB,
    SimulatedPrecommitFailure,
    BindPreparedTwice,
    PublicationLeaf(crate::config::sessions_persistence::FixturePublicationActionKind),
}

#[cfg(test)]
pub(super) struct ReplacementFixtureEnvelopeTrace<'a> {
    pub(super) hold: &'a mut EnvelopeHold,
    pub(super) control: &'a ReplacementFixtureControl,
    pub(super) owned: &'a OwnedReplacementContinuation,
    pub(super) released: bool,
    pub(super) outcome: Option<ReplacementFixtureOutcome>,
}

#[cfg(test)]
impl ReplacementFixtureEnvelopeTrace<'_> {
    pub(super) fn release(&mut self) {
        self.hold.release();
        self.released = true;
        self.control.record_outcome(
            self.owned,
            ReplacementFixtureCut::AdmissionReleased,
            self.outcome,
        );
    }
}

#[cfg(test)]
impl Drop for ReplacementFixtureEnvelopeTrace<'_> {
    fn drop(&mut self) {
        if !self.released {
            self.control
                .record(self.owned, ReplacementFixtureCut::WorkerUnwound);
            self.release();
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplacementFixtureOutcome {
    Finalized,
    Retained,
    Error,
}

#[cfg(test)]
pub(crate) struct ReplacementFixtureOwnerWeak(Weak<ReplacementOwner>);

#[cfg(test)]
impl ReplacementFixtureOwnerWeak {
    pub(crate) fn is_alive(&self) -> bool {
        self.0.upgrade().is_some()
    }
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct ReplacementFixtureOwnerObservation {
    pub(crate) preparing_released: bool,
    pub(crate) reservations: (bool, bool),
    pub(crate) source_stop: Option<OwnedSourceStop>,
    pub(crate) source_unwound: bool,
    pub(crate) source_stopped: bool,
    pub(crate) source_active: bool,
    pub(crate) source_returned_failed: Option<bool>,
    pub(crate) cleanup_disarmed: bool,
    pub(crate) cleanup_claimed: bool,
    pub(crate) rollback_completed: bool,
    pub(crate) initial_version: Option<u64>,
    pub(crate) terminal: bool,
    pub(crate) transferred: bool,
    pub(crate) carry_attempts: usize,
    pub(crate) carry_recaptured: bool,
    pub(crate) effects_started: usize,
    pub(crate) rename_failed: bool,
    pub(crate) checkpoint_confirmed: bool,
}

#[cfg(test)]
impl ReplacementFixtureOwnerObservation {
    pub(crate) fn preparing_released(&self) -> bool {
        self.preparing_released
    }

    pub(crate) fn source_unwound(&self) -> bool {
        self.source_unwound
    }

    pub(crate) fn source_stopped(&self) -> bool {
        self.source_stopped
    }

    pub(crate) fn source_active(&self) -> bool {
        self.source_active
    }

    pub(crate) fn source_returned_failed(&self) -> Option<bool> {
        self.source_returned_failed
    }

    pub(crate) fn cleanup_disarmed(&self) -> bool {
        self.cleanup_disarmed
    }

    pub(crate) fn cleanup_claimed(&self) -> bool {
        self.cleanup_claimed
    }

    pub(crate) fn rollback_completed(&self) -> bool {
        self.rollback_completed
    }

    pub(crate) fn transferred(&self) -> bool {
        self.transferred
    }

    pub(crate) fn carry_attempts(&self) -> usize {
        self.carry_attempts
    }

    pub(crate) fn carry_recaptured(&self) -> bool {
        self.carry_recaptured
    }

    pub(crate) fn effects_started(&self) -> usize {
        self.effects_started
    }

    pub(crate) fn rename_failed(&self) -> bool {
        self.rename_failed
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReplacementFixtureReceipt {
    pub(crate) operation: Uuid,
    pub(crate) binding: Option<PendingCreateBinding>,
    pub(crate) cut: ReplacementFixtureCut,
    pub(crate) initial_version: Option<u64>,
    pub(crate) outcome: Option<ReplacementFixtureOutcome>,
}

/// Per-operation observations only. Neither these gates nor their receipts
/// participate in product authority or alter common finalizer accounting.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct ReplacementFixtureControl {
    probe: Mutex<retained_create::Probe>,
    pub(crate) native_await_panic: Mutex<Option<NativeAwaitPanicOnce>>,
    pub(crate) context_notification: Mutex<FixtureContextNotification>,
    pub(crate) restoration_failed: std::sync::atomic::AtomicBool,
    pub(crate) restoration_shared: std::sync::atomic::AtomicBool,
    pub(crate) preaccept_identity: Mutex<Option<String>>,
    pub(crate) preaccept_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) preaccept_entered: std::sync::atomic::AtomicBool,
    pub(crate) accepted_core_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) accepted_core_entered: std::sync::atomic::AtomicBool,
    pub(crate) native_results: Mutex<Vec<(ReplacementFixtureCut, String)>>,
    pub(crate) source_panic: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) live_receiver_drop: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) actions: Mutex<Vec<ReplacementFixtureAction>>,
    pub(crate) collision_visits: Mutex<Option<Vec<&'static str>>>,
    pub(crate) collision: Mutex<Option<&'static str>>,
    /// Post-launch point (`prompt` or `commit`) that arms the collision instead of the
    /// pre-launch one.
    pub(crate) late: Mutex<Option<&'static str>>,
    pub(crate) armed: std::sync::atomic::AtomicBool,
    pub(crate) consumed: std::sync::atomic::AtomicBool,
    pub(crate) mock_backend: std::sync::atomic::AtomicBool,
    pub(super) identity: Mutex<Option<(Uuid, Uuid, PendingCreateBinding)>>,
    pub(crate) receipts: Mutex<Vec<ReplacementFixtureReceipt>>,
    pub(crate) baseline_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) before_release_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub(crate) submitted: std::sync::atomic::AtomicBool,
    pub(crate) received: std::sync::atomic::AtomicBool,
    pub(crate) drop_receiver: std::sync::atomic::AtomicBool,
    pub(crate) ticket_only: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) enum NativeAwaitPanicOnce {
    Context(oneshot::Receiver<()>),
    Seed(oneshot::Receiver<()>),
}

#[cfg(test)]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum FixtureContextNotification {
    #[default]
    Unarmed,
    Armed,
    Consumed {
        operation: Uuid,
        executor: Uuid,
        binding: PendingCreateBinding,
        error: String,
        title: String,
        message: String,
    },
}

#[cfg(test)]
pub(crate) struct ReplacementFixtureNativeInvocation {
    pub(super) control: Arc<ReplacementFixtureControl>,
    pub(super) identity: (Uuid, Uuid, PendingCreateBinding),
    pub(super) enter: ReplacementFixtureCut,
    pub(super) returned: ReplacementFixtureCut,
}

#[cfg(test)]
pub(crate) async fn await_fixture_native<F: std::future::Future>(
    native: F,
    panic: Option<oneshot::Receiver<()>>,
) -> F::Output {
    tokio::pin!(native);
    let signal = async {
        if let Some(receiver) = panic {
            if receiver.await.is_ok() {
                return;
            }
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        biased;
        actual = &mut native => actual,
        () = signal => panic!("selected actual native-await source unwind"),
    }
}

#[cfg(test)]
impl ReplacementFixtureNativeInvocation {
    fn reached(&self, cut: ReplacementFixtureCut) {
        assert_eq!(
            *self.control.identity.lock().expect("native identity"),
            Some(self.identity)
        );
        self.control
            .receipts
            .lock()
            .expect("native receipt")
            .push(ReplacementFixtureReceipt {
                operation: self.identity.0,
                binding: Some(self.identity.2),
                cut,
                initial_version: None,
                outcome: None,
            });
        let action = {
            let mut actions = self.control.actions.lock().expect("native fixture actions");
            actions
                .iter()
                .position(|action| {
                    matches!(action,
                ReplacementFixtureAction::Pause { cut: selected, .. } |
                ReplacementFixtureAction::PanicOnce { cut: selected } if *selected == cut)
                })
                .map(|position| actions.remove(position))
        };
        match action {
            Some(ReplacementFixtureAction::Pause { resume, .. }) => {
                resume
                    .blocking_recv()
                    .expect("native fixture observer lost");
            }
            Some(ReplacementFixtureAction::PanicOnce { .. }) => {
                panic!("selected native fixture unwind at {cut:?}")
            }
            _ => {}
        }
    }

    pub(crate) fn enter(&self) {
        self.reached(self.enter);
    }

    pub(crate) fn returned(&self, actual: String) {
        self.control
            .native_results
            .lock()
            .expect("native fixture result")
            .push((self.returned, actual));
        self.reached(self.returned);
    }
}

#[cfg(test)]
impl ReplacementFixtureControl {
    pub(crate) async fn after_pty_core_accept(&self, source_identity: &str) -> bool {
        assert_eq!(
            self.preaccept_identity
                .lock()
                .expect("source identity")
                .as_deref(),
            Some(source_identity)
        );
        self.accepted_core_entered.store(true, Ordering::Release);
        Self::wait_gate(&self.accepted_core_gate).await
    }

    pub(crate) async fn before_source_accept(&self, source_identity: &str) -> bool {
        {
            let mut identity = self
                .preaccept_identity
                .lock()
                .expect("preaccept source identity");
            if let Some(expected) = identity.as_ref() {
                assert_eq!(expected, source_identity);
            } else {
                *identity = Some(source_identity.to_owned());
            }
        }
        self.preaccept_entered.store(true, Ordering::Release);
        Self::wait_gate(&self.preaccept_gate).await
    }
    fn owner(&self, coordinator: &SelectionCoordinator) -> Option<Arc<ReplacementOwner>> {
        let operation = self.identity.lock().ok()?.as_ref()?.0;
        coordinator
            .inner
            .retained_replacements
            .lock()
            .ok()?
            .entries
            .get(&operation)
            .cloned()
    }

    pub(crate) fn owner_weak(
        &self,
        coordinator: &SelectionCoordinator,
    ) -> Option<ReplacementFixtureOwnerWeak> {
        Some(ReplacementFixtureOwnerWeak(Arc::downgrade(
            &self.owner(coordinator)?,
        )))
    }

    pub(crate) fn observe_owner(
        &self,
        coordinator: &SelectionCoordinator,
    ) -> Option<ReplacementFixtureOwnerObservation> {
        let owner = self.owner(coordinator)?;
        let state = owner.state.lock().ok()?;
        let progress = state.replacement.as_ref()?;
        Some(ReplacementFixtureOwnerObservation {
            preparing_released: progress.is_preparing_released(),
            reservations: (
                progress.create_reservation.is_some(),
                progress.work_reservation.is_some(),
            ),
            source_stop: progress.source_stop,
            source_unwound: progress.source_executor == SourceExecutorObservation::Stopped,
            source_stopped: matches!(
                progress.source_executor,
                SourceExecutorObservation::Stopped
                    | SourceExecutorObservation::Returned { failed: true }
            ),
            source_active: progress.source_executor == SourceExecutorObservation::Active,
            source_returned_failed: match progress.source_executor {
                SourceExecutorObservation::Returned { failed } => Some(failed),
                _ => None,
            },
            cleanup_disarmed: progress.cleanup == ReplacementCleanupAuthority::Disarmed,
            cleanup_claimed: matches!(progress.cleanup, ReplacementCleanupAuthority::Claimed(_)),
            rollback_completed: progress.is_rollback_completed(),
            initial_version: progress
                .initial_b
                .as_ref()
                .map(|initial| initial.carrier_version),
            terminal: state.replacement_terminal_is_verified(),
            transferred: progress.is_work_transferred(),
            carry_attempts: usize::from(!matches!(
                state.effects[LifecycleEffectSlot::Carry as usize],
                OwnedEffectState::NotStarted
            )),
            carry_recaptured: matches!(&state.effects[LifecycleEffectSlot::Carry as usize],
                OwnedEffectState::Completed { outcome: Err(error), .. } if error == "carry \
                    recapture: newer B preserved"),
            effects_started: state
                .effects
                .iter()
                .filter(|effect| !matches!(effect, OwnedEffectState::NotStarted))
                .count(),
            rename_failed: matches!(
                &state.effects[LifecycleEffectSlot::CarrierRename as usize],
                OwnedEffectState::Completed {
                    outcome: Err(_),
                    ..
                }
            ),
            checkpoint_confirmed: progress.current_checkpoint.is_some(),
        })
    }

    pub(crate) fn attempt_duplicate(
        &self,
        coordinator: &SelectionCoordinator,
    ) -> Result<(), String> {
        let owner = self
            .owner(coordinator)
            .ok_or_else(|| "fixture owner absent".to_string())?;
        coordinator.insert_lifecycle_entry(&owner)
    }

    pub(crate) fn poison_observed_owner(&self, coordinator: &SelectionCoordinator) {
        let owner = self.owner(coordinator).expect("actual observed owner");
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _state = owner.state.lock().expect("initially readable owner state");
            panic!("selected actual owner observation poison");
        }));
        assert!(panic.is_err());
        assert!(owner.state.is_poisoned());
    }
    #[cfg(test)]
    pub(crate) fn cleanup_observed_stopped<'a>(
        &'a self,
        coordinator: &'a SelectionCoordinator,
        manager: &'a SessionManager,
        pty: &'a Arc<Mutex<PtyManager>>,
    ) -> impl std::future::Future<Output = bool> + 'a {
        let owner = self
            .identity
            .lock()
            .ok()
            .and_then(|identity| *identity)
            .and_then(|(operation, nonce, _)| {
                let root = coordinator.inner.retained_replacements.lock().ok()?;
                let owner = root.entries.get(&operation)?.clone();
                Some((owner, nonce))
            });
        async move {
            let Some((owner, executor_nonce)) = owner else {
                return false;
            };
            OwnedReplacementContinuation {
                owner,
                coordinator: Arc::downgrade(&coordinator.inner),
                executor_nonce,
                source_validation: None,
                fixture: None,
            }
            .cleanup_stopped_source(manager, pty)
            .await
            .is_ok()
        }
    }
    pub(super) async fn receive<T>(
        &self,
        owned: &OwnedReplacementContinuation,
        receiver: oneshot::Receiver<T>,
    ) -> Option<T> {
        self.validate_identity(owned);
        let panic = self
            .source_panic
            .lock()
            .expect("source panic control")
            .take();
        let drop_receiver = self
            .live_receiver_drop
            .lock()
            .expect("receiver control")
            .take();
        async fn signal(receiver: Option<oneshot::Receiver<()>>) {
            if let Some(receiver) = receiver {
                if receiver.await.is_ok() {
                    return;
                }
            }
            std::future::pending::<()>().await;
        }
        tokio::select! {
            result = receiver => result.ok(),
            () = signal(panic) => panic!("selected actual source response-wait unwind"),
            () = signal(drop_receiver) => None,
        }
    }
    pub(super) fn validate_identity(&self, owned: &OwnedReplacementContinuation) {
        if owned.owner.state.is_poisoned() {
            // An unknown-proof fixture must not turn a real poisoned owner
            // into a second panic from a trace Drop. Check the immutable
            // operation/executor against the already-bound observation only;
            // record_outcome honestly leaves binding/version absent. This
            // observation grants no finalization or cleanup authority.
            let expected = self
                .identity
                .lock()
                .expect("fixture identity")
                .expect("identity was bound before owner poison");
            assert_eq!(expected.0, owned.owner.operation);
            assert_eq!(expected.1, owned.executor_nonce);
            return;
        }
        let identity = (
            owned.owner.operation,
            owned.executor_nonce,
            owned.binding().expect("fixture actual B binding"),
        );
        let mut expected = self.identity.lock().expect("fixture identity");
        match *expected {
            Some(expected) => assert_eq!(identity, expected, "fixture operation/B mismatch"),
            None => *expected = Some(identity),
        }
    }

    pub(super) fn take_action(
        &self,
        owned: &OwnedReplacementContinuation,
        select: impl Fn(&ReplacementFixtureAction) -> bool,
    ) -> Option<ReplacementFixtureAction> {
        self.validate_identity(owned);
        let mut actions = self.actions.lock().expect("fixture actions");
        let position = actions.iter().position(select)?;
        Some(actions.remove(position))
    }

    pub(super) async fn reached(
        &self,
        owned: &OwnedReplacementContinuation,
        cut: ReplacementFixtureCut,
    ) -> bool {
        let action = self.take_action(owned, |action| {
            matches!(action,
            ReplacementFixtureAction::Pause { cut: selected, .. } |
            ReplacementFixtureAction::PanicOnce { cut: selected } if *selected == cut)
        });
        self.capture_at(cut, owned);
        self.record(owned, cut);
        match action {
            Some(ReplacementFixtureAction::Pause { resume, .. }) => resume.await.is_ok(),
            Some(ReplacementFixtureAction::PanicOnce { .. }) => {
                panic!("selected fixture unwind at {cut:?}")
            }
            _ => true,
        }
    }
    pub(crate) fn observe_retained(
        &self,
        coordinator: &SelectionCoordinator,
    ) -> Option<(bool, bool, bool, bool, usize)> {
        let operation = self.receipts.lock().ok()?.last()?.operation;
        let owner = coordinator
            .inner
            .retained_replacements
            .lock()
            .ok()?
            .entries
            .get(&operation)?
            .clone();
        let state = owner.state.lock().ok()?;
        Some((
            state.publication_observed,
            state.envelope_released,
            !matches!(
                state.effects[LifecycleEffectSlot::WorkTransfer as usize],
                OwnedEffectState::NotStarted
            ),
            state.replacement.as_ref()?.is_work_transferred(),
            COORDINATOR_ADMISSION_CAPACITY - coordinator.inner.admission.available_permits(),
        ))
    }

    fn visit_collision(&self, site: &'static str) {
        if let Some(visits) = self.collision_visits.lock().unwrap().as_mut() {
            visits.push(site);
        }
    }

    pub(super) fn record(&self, owned: &OwnedReplacementContinuation, cut: ReplacementFixtureCut) {
        self.record_outcome(owned, cut, None);
    }

    pub(super) fn record_outcome(
        &self,
        owned: &OwnedReplacementContinuation,
        cut: ReplacementFixtureCut,
        outcome: Option<ReplacementFixtureOutcome>,
    ) {
        self.validate_identity(owned);
        if cut == ReplacementFixtureCut::BeforeBackendSpawn {
            self.visit_collision("spawn");
        }
        let receipt = ReplacementFixtureReceipt {
            operation: owned.owner.operation,
            binding: owned.binding(),
            cut,
            outcome,
            initial_version: owned.owner.state.lock().ok().and_then(|state| {
                state
                    .replacement
                    .as_ref()?
                    .initial_b
                    .as_ref()
                    .map(|initial| initial.carrier_version)
            }),
        };
        self.receipts
            .lock()
            .expect("fixture receipt lock")
            .push(receipt);
    }

    pub(super) async fn wait_gate(gate: &Mutex<Option<oneshot::Receiver<()>>>) -> bool {
        let receiver = gate.lock().expect("fixture gate lock").take();
        match receiver {
            Some(receiver) => receiver.await.is_ok(),
            None => true,
        }
    }
}

pub(super) fn shutdown_work(message_id: String) -> super::OwnedReplacementWork {
    super::OwnedReplacementWork::OrdinaryOwned {
        message_id,
        body: "private-body".into(),
        payload: serde_json::json!("private-payload"),
        recipient: "private-recipient".into(),
        request: serde_json::json!("private-request"),
    }
}

pub(super) fn shutdown_pty_work(injection: Uuid) -> super::OwnedReplacementWork {
    super::OwnedReplacementWork::PtyDurableReference {
        version: 1,
        injection_id: injection.to_string(),
        op_id: "private-op".into(),
        sender: "private-sender".into(),
        target: "private-target".into(),
        source_plane: String::new(),
        payload_sha256: String::new(),
        payload_bytes: 0,
        issued_at: String::new(),
        expires_at: String::new(),
        queued_at: String::new(),
        lease_owner: String::new(),
        attempt: 0,
        authority_session_id: String::new(),
        authority_client_id: None,
        authority_client_generation: None,
        sender_identity_fingerprint: String::new(),
        target_identity_fingerprint: String::new(),
        requested_agent_id: None,
    }
}

pub(super) fn shutdown_owner(
    coordinator: &SelectionCoordinator,
    binding: PendingCreateBinding,
    mut previous: crate::session::session::Session,
    work: super::OwnedReplacementWork,
    finalized: bool,
) -> Arc<ReplacementOwner> {
    use super::replacement::ReplacementStage::{FinalizedPublish, FinalizedRetire, PendingCreate};
    use crate::config::sessions_persistence::PublishedCarrier;
    previous.id = Uuid::new_v4();
    let cwd = previous.working_directory.clone();
    let descriptor = super::ResolvedReplacement {
        target: "shutdown-target".into(),
        directory: cwd.clone().into(),
        carrier: PublishedCarrier::isolated_for_shutdown(previous.id, cwd.clone().into()),
        shell: previous.shell.clone(),
        shell_args: previous.shell_args.clone(),
        requested_agent_id: None,
        requested_profile: None,
        launch_recipe: serde_json::Value::Null,
        cwd_identity: crate::path_identity::verify_directory(std::path::Path::new(&cwd))
            .unwrap()
            .into(),
        replica_identity: None,
        cwd,
        backend: previous.backend_kind,
        previous,
        work,
    };
    let mut owner = coordinator
        .prepare_owned_replacement(descriptor, binding)
        .owner;
    Arc::get_mut(&mut owner).unwrap().started_at = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(2))
        .unwrap();
    coordinator.insert_lifecycle_entry(&owner).unwrap();
    {
        let mut state = owner.state.lock().unwrap();
        state.retained_reason = Some("private-reason".into());
        state.completion = Some(Err("private-error".into()));
        let progress = state.replacement.as_mut().unwrap();
        if finalized {
            progress.set_preparing_released_for_fixture();
            state.publication_observed = true;
            state.envelope_released = true;
            owner.transition(&mut state, FinalizedRetire);
            owner.transition(&mut state, FinalizedPublish);
        } else {
            progress.source_executor = SourceExecutorObservation::Active;
            owner.transition(&mut state, PendingCreate);
            owner.transition(&mut state, PendingCreate);
        }
    }
    owner
}

// Compare complete entries, allowing only elapsed time and vector order to vary.
pub(super) struct ExpectedRetention {
    pub(super) line: String,
    pub(super) started: std::time::Instant,
}

impl ExpectedRetention {
    pub(super) fn replacement(
        owner: &ReplacementOwner,
        session: Uuid,
        wake: Uuid,
        cleanup: bool,
        finalized: bool,
    ) -> Self {
        let operation = owner.operation;
        let (reason, state, detail) = if cleanup {
            ("owned-entry-cleanup-authority", "retained", "source-active")
        } else if finalized {
            ("retained-lifecycle-entry", "unsafe", "terminal-unverified")
        } else {
            (
                "retained-lifecycle-entry",
                "unsafe",
                "publication-unobserved",
            )
        };
        let transition = if finalized {
            "from=FinalizedRetire stage=FinalizedPublish"
        } else {
            "from=Admitted stage=PendingCreate"
        };
        let mut line = format!(
            "reason={reason} operation={operation} state={state} session={session} wake={wake} \
             age_ms=AGE {transition} detail={detail}"
        );
        if !cleanup {
            line.push_str(&format!(
                " publication={finalized} envelope={finalized} claim=false retained_reason=true \
                 work_transferred=false terminal_verified=false reservations_released=false \
                 preparing_released={finalized}"
            ));
        }
        Self {
            line,
            started: owner.started_at,
        }
    }
}

pub(super) fn matches_retention(
    actual: &[String],
    expected: &[ExpectedRetention],
    combined: bool,
) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    let mut remaining: Vec<_> = expected.iter().collect();
    let mut rendered = Vec::new();
    for line in actual {
        let Some(age) = line
            .split_whitespace()
            .find_map(|word| word.strip_prefix("age_ms="))
            .and_then(|age| age.parse::<u128>().ok())
        else {
            return false;
        };
        let prefix = if combined { "owner=selection " } else { "" };
        let Some(index) = remaining.iter().position(|entry| {
            (2000..=entry.started.elapsed().as_millis()).contains(&age)
                && format!("{prefix}{}", entry.line.replace("AGE", &age.to_string())) == *line
        }) else {
            return false;
        };
        let entry = remaining.remove(index);
        rendered.push(format!(
            "{prefix}{}",
            entry.line.replace("AGE", &age.to_string())
        ));
    }
    rendered.join(", ") == actual.join(", ")
}

pub(super) fn reject_altered_retention(
    actual: &[String],
    expected: &[ExpectedRetention],
    pending: Uuid,
    wake: Uuid,
    other: Uuid,
    other_wake: Uuid,
) {
    let rejects = |lines: &[String]| assert!(!matches_retention(lines, expected, false));
    for (index, line) in actual.iter().enumerate() {
        let mut missing = actual.to_vec();
        missing.remove(index);
        rejects(&missing);
        let mut duplicate = actual.to_vec();
        duplicate.push(line.clone());
        rejects(&duplicate);
        for field in ["detail", "age_ms", "stage"] {
            let mut changed = actual.to_vec();
            let word = line
                .split_whitespace()
                .find(|w| w.starts_with(field))
                .unwrap();
            changed[index] = line.replace(word, &format!("{field}=0"));
            rejects(&changed);
        }
        for suffix in [" private-body", " stage=PendingCreate", "\n"] {
            let mut changed = actual.to_vec();
            changed[index].push_str(suffix);
            rejects(&changed);
        }
    }
    for (a, b) in [(pending, other), (wake, other_wake)] {
        let crossed: Vec<_> = actual
            .iter()
            .map(|line| {
                line.replace(&a.to_string(), "SWAP")
                    .replace(&b.to_string(), &a.to_string())
                    .replace("SWAP", &b.to_string())
            })
            .collect();
        rejects(&crossed);
    }
}

impl OwnedReplacementContinuation {
    pub(crate) fn arm_collision(&self) {
        if let Some(c) = &self.fixture {
            c.visit_collision("arm");
            let early = c.late.lock().unwrap().is_none();
            c.armed.store(
                early && c.collision.lock().unwrap().is_some(),
                Ordering::Release,
            );
        }
    }

    pub(crate) fn arm_late(&self, point: &'static str) {
        if let Some(c) = &self.fixture {
            if *c.late.lock().unwrap() == Some(point) {
                c.armed.store(true, Ordering::Release);
            }
        }
    }

    pub(super) fn collide<'a>(
        &self,
        site: &'static str,
        pty: &'a Mutex<PtyManager>,
    ) -> Option<std::sync::MutexGuard<'a, PtyManager>> {
        let c = self.fixture.as_ref()?;
        c.visit_collision(site);
        if *c.collision.lock().unwrap() != Some(site) || !c.armed.swap(false, Ordering::AcqRel) {
            return None;
        }
        assert!(!c.consumed.swap(true, Ordering::AcqRel));
        Some(pty.lock().unwrap())
    }
}
