//! Pending cleanup claims, runtime checks and rollback handoff.
use crate::config::sessions_persistence::PublishedCarrier;
use crate::pty::backend::{KillEvidence, PtyBackend, SessionBackendKind};
use crate::pty::manager::{PtyManager, PtyRouteRemovalError};
use crate::session::manager::{CarrierMutationPermit, PendingCreateBinding, SessionManager};
use crate::session::selection::envelope::OwnedReplacementContinuation;
use crate::session::selection::replacement::{
    LifecycleEffectGuard, LifecycleEffectSlot, OwnedEffectState, OwnedReplacementDescriptor,
    OwnedReplacementWork, PendingCleanupEvidence, ReplacementCleanupAuthority, ReplacementPhase,
    ReplacementStage, ReplacementState, SourceExecutorObservation,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

/// How long a killed B may take to prove its exit.
const EXIT_WAIT: Duration = Duration::from_secs(5);

/// The backend that B's route names, read together with its identity.
type RoutedBackend = Option<(SessionBackendKind, Arc<dyn PtyBackend>)>;

impl ReplacementState {
    fn wake_pre_spawn(&self, nonce: Uuid, binding: PendingCreateBinding) -> bool {
        use LifecycleEffectSlot::{BackendSpawn, Publication};
        self.executor_nonce == nonce
            && !self.publication_observed
            && matches!(
                self.stage,
                ReplacementStage::Admitted | ReplacementStage::PendingCreate
            )
            && [BackendSpawn, Publication]
                .iter()
                .all(|s| matches!(self.effects[*s as usize], OwnedEffectState::NotStarted))
            && self.replacement.as_ref().is_some_and(|p| {
                p.binding == binding
                    && !p.phase.work_transferred()
                    && p.initial_b.is_none()
                    && p.committed.is_none()
                    && p.launch.is_none()
                    && p.pending_carrier.is_none()
                    && p.current_checkpoint.is_none()
                    && matches!(
                        p.context_prerequisite,
                        None | Some(OwnedEffectState::Completed { .. })
                    )
            })
    }

    pub(in crate::session::selection) fn wake_rollback(
        &self,
        nonce: Uuid,
        binding: PendingCreateBinding,
        transfer: Option<(Uuid, bool)>,
    ) -> Option<(Uuid, Uuid)> {
        self.wake_rollback_at(nonce, binding, transfer, ReplacementPhase::RolledBack)
    }

    fn wake_rollback_at(
        &self,
        nonce: Uuid,
        binding: PendingCreateBinding,
        transfer: Option<(Uuid, bool)>,
        expected: ReplacementPhase,
    ) -> Option<(Uuid, Uuid)> {
        use LifecycleEffectSlot::{PendingRollback, WorkTransfer};
        use OwnedEffectState::{Completed, NotStarted, Running};
        let p = self.replacement.as_ref()?;
        let ReplacementCleanupAuthority::Claimed(claim) = p.cleanup else {
            return None;
        };
        let rollback = &self.effects[PendingRollback as usize];
        let Completed {
            attempt,
            outcome: Ok(Some(tag)),
        } = rollback
        else {
            return None;
        };
        let source = match transfer {
            None => SourceExecutorObservation::Active,
            Some(_) => SourceExecutorObservation::Returned { failed: true },
        };
        let slot = &self.effects[WorkTransfer as usize];
        let handoff = match transfer {
            None => matches!(slot, NotStarted),
            Some((id, false)) => matches!(slot, Running(a) if *a == id),
            Some((id, true)) => matches!(
                slot, Completed { attempt, outcome: Ok(None) } if *attempt == id
            ),
        };
        (self.wake_pre_spawn(nonce, binding)
            && tag == "wake-before-spawn"
            && handoff
            && p.phase == expected
            && matches!(self.completion, Some(Err(_)))
            && p.source_executor == source
            && p.work_reservation.is_none()
            && p.create_reservation.is_none()
            && self.effects.iter().enumerate().all(|(i, e)| {
                i == WorkTransfer as usize || matches!(e, NotStarted | Completed { .. })
            }))
        .then_some((claim, *attempt))
    }
}
impl OwnedReplacementContinuation {
    /// Called after the producer receives the real failed create result and
    /// observes its existing source handoff, with lexical target guards gone.
    pub(crate) async fn finish_rolled_back_work(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        effect: LifecycleEffectGuard,
        observed: bool,
    ) -> bool {
        if !observed || !self.precommit_rollback_completed() {
            effect.complete(Err("replacement rollback handoff not observed".into()));
            return false;
        }
        let attempt = effect.attempt;
        let Some(binding) = self.binding() else {
            effect.complete(Err("binding".into()));
            return false;
        };
        let proof = |s: &ReplacementState, done| {
            s.wake_rollback(self.executor_nonce, binding, Some((attempt, done)))
        };
        let initial = self.owner.state.lock().ok().and_then(|s| {
            let p = s.replacement.as_ref()?;
            let marker = matches!(&s.effects[LifecycleEffectSlot::PendingRollback as usize],
                OwnedEffectState::Completed { outcome: Ok(Some(tag)), .. }
                    if tag == "wake-before-spawn"
            );
            if marker && !self.ordinary_wake() {
                return None;
            }
            if marker {
                Some(Some(proof(&s, false)?))
            } else if p.phase.preparing_released()
                && p.create_reservation.is_none()
                && p.work_reservation.is_none()
                && matches!(
                    s.stage,
                    ReplacementStage::Admitted | ReplacementStage::PendingCreate
                )
                && matches!(
                    p.context_prerequisite,
                    None | Some(OwnedEffectState::Completed { .. })
                )
            {
                Some(None)
            } else {
                None
            }
        });
        let Some(mark) = initial else {
            effect.complete(Err("rollback-proof".into()));
            return false;
        };
        effect.complete(Ok(None));
        #[cfg(test)]
        if mark.is_some() {
            self.fixture_milestone("transfer");
        }
        if let Err(stage) = self
            .verify_rollback(manager, pty, binding, attempt, mark)
            .await
        {
            self.log_create_retained(&format!("verification={stage}"));
            return false;
        }
        self.remove_verified().await;
        true
    }

    async fn verify_rollback(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        binding: PendingCreateBinding,
        attempt: Uuid,
        mark: Option<(Uuid, Uuid)>,
    ) -> Result<(), &'static str> {
        let proof = |s: &ReplacementState| {
            s.wake_rollback(self.executor_nonce, binding, Some((attempt, true)))
        };
        let mut release = Retry::default();
        loop {
            release.check("reservation")?;
            match self.observe_release(pty) {
                Ok(true) => break release.check("reservation")?,
                Err("busy") => release.wait("reservation").await?,
                _ => return Err("reservation"),
            }
        }
        let mut deadline = Retry::default();
        loop {
            let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
            deadline.check("final")?;
            let (previous, tracker) = {
                let Ok(s) = self.owner.state.lock() else {
                    return Err("snapshot-lock");
                };
                let p = s.replacement.as_ref().ok_or("progress")?;
                if !s.effects_are_terminal()
                    || proof(&s) != mark
                    || !p.phase.rollback_completed()
                    || p.create_reservation.is_some()
                    || p.work_reservation.is_some()
                    || s.executor_nonce != self.executor_nonce
                    || p.binding != binding
                {
                    return Err("snapshot-proof");
                }
                (
                    p.previous_carrier.clone(),
                    p.tracker.clone().ok_or("tracker")?,
                )
            };
            let id = binding.session_id();
            let current = manager
                .with_current_carrier_snapshot(&permit, |current| {
                    if current.rows.iter().any(|r| r.id == id)
                        || (mark.is_none()
                            // `rollback_completed` proves A went back to `Protected`; another
                            // ordinary wake may own it by now.
                            && !self.ordinary_wake()
                            && crate::config::sessions_persistence::current_protected_carrier(
                                &permit, &previous, current,
                            )
                            .is_none())
                    {
                        return Ok(false);
                    }
                    self.probe_pty(pty, "final", |owner, p| {
                        if mark.is_some() {
                            p.response_close_state().same_state(&tracker)
                                && tracker.publishers_bound()
                                && owner.wake_absent(binding, p)
                        } else {
                            !p.has_session(id)
                                && p.backend_kind(id).is_none()
                                && p.response_close_state().generation(id).is_none()
                        }
                    })
                })
                .await;
            match current {
                Err("busy") => {
                    drop(permit);
                    deadline.wait("final").await?;
                    #[cfg(test)]
                    self.fixture_retry().await;
                    deadline.check("final")?;
                    continue;
                }
                Ok(true) => deadline.check("final")?,
                _ => return Err("final"),
            }
            let Ok(mut state) = self.owner.state.lock() else {
                return Err("terminal-lock");
            };
            if proof(&state) != mark {
                return Err("terminal-proof");
            }
            let progress = state.replacement.as_mut().ok_or("progress")?;
            if !progress.phase.mark_rollback_settled() {
                return Err("terminal-proof");
            }
            state.publication_observed = true;
            state.envelope_released = true;
            self.owner
                .transition(&mut state, ReplacementStage::RolledBack);
            break Ok(());
        }
    }
    // The caller holds U; this decision holds only the owner lock and never awaits.
    pub(in crate::session::selection) fn claim_pending_cleanup_state(
        &self,
        binding: PendingCreateBinding,
        pending_exists: bool,
        launch_generation: Option<u64>,
        cleanup_nonce: Uuid,
        evidence: PendingCleanupEvidence<'_>,
    ) -> Result<crate::config::sessions_persistence::PublishedCarrier, &'static str> {
        let Ok(mut state) = self.owner.state.lock() else {
            return Err("claim-lock");
        };
        if state.executor_nonce != self.executor_nonce {
            return Err("executor-nonce");
        }
        if !matches!(
            state.stage,
            ReplacementStage::Admitted | ReplacementStage::PendingCreate
        ) {
            return Err("claim-stage");
        }
        for effect in &state.effects {
            match effect {
                OwnedEffectState::Running(_) => return Err("effect-running"),
                OwnedEffectState::Ambiguous(_) => return Err("effect-ambiguous"),
                _ => {}
            }
        }
        let stage = state.stage;
        if matches!(evidence, PendingCleanupEvidence::WakeRetainedBeforeSpawn(_))
            && (!self.ordinary_wake()
                || !state.wake_pre_spawn(self.executor_nonce, binding)
                || state.completion.is_some()
                || !state.replacement.as_ref().is_some_and(|p| {
                    p.source_executor == SourceExecutorObservation::Active
                        && p.phase == ReplacementPhase::Initial
                })
                || ![
                    LifecycleEffectSlot::PendingRollback,
                    LifecycleEffectSlot::WorkTransfer,
                ]
                .iter()
                .all(|s| matches!(state.effects[*s as usize], OwnedEffectState::NotStarted)))
        {
            return Err("wake-claim");
        }
        let progress = state.replacement.as_mut().ok_or("progress-missing")?;
        if matches!(
            evidence,
            PendingCleanupEvidence::ObservedSourceStoppedOrReturnedFailure
        ) {
            match progress.source_executor {
                SourceExecutorObservation::Active => return Err("source-active"),
                SourceExecutorObservation::NotStarted => return Err("source-not-started"),
                SourceExecutorObservation::Returned { failed: false } => {
                    return Err("source-success")
                }
                SourceExecutorObservation::Stopped
                | SourceExecutorObservation::Returned { failed: true } => {}
            }
            if stage != ReplacementStage::PendingCreate {
                return Err("source-stage");
            }
        }
        if progress.cleanup != ReplacementCleanupAuthority::Executor(self.executor_nonce) {
            return Err("cleanup-authority");
        }
        if progress.initial_b.is_some() {
            return Err("initial-b");
        }
        if progress.committed.is_some() {
            return Err("committed-present");
        }
        if progress.pending_carrier.is_some() {
            return Err("pending-carrier");
        }
        if progress.launch.as_ref().map(|launch| launch.generation) != launch_generation {
            return Err("launch-generation");
        }
        if stage == ReplacementStage::PendingCreate && !pending_exists {
            return Err("pending-missing");
        }
        progress.cleanup = ReplacementCleanupAuthority::Claimed(cleanup_nonce);
        let carrier = progress.previous_carrier.clone();
        if let PendingCleanupEvidence::ActualSetupFailure(error)
        | PendingCleanupEvidence::WakeRetainedBeforeSpawn(error) = evidence
        {
            state.completion = Some(Err(error.to_owned()));
        }
        Ok(carrier)
    }

    fn ordinary_wake(&self) -> bool {
        matches!(&self.owner.descriptor, OwnedReplacementDescriptor::Replacement(d)
            if matches!(d.work, OwnedReplacementWork::OrdinaryOwned { .. }))
    }

    pub(crate) async fn rollback_create_error(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        error: &str,
    ) {
        let wake = self.ordinary_wake()
            && self.owner.state.lock().is_ok_and(|s| {
                matches!(
                    s.effects[LifecycleEffectSlot::BackendSpawn as usize],
                    OwnedEffectState::NotStarted
                ) && s
                    .replacement
                    .as_ref()
                    .is_some_and(|p| p.source_stop.is_some() && p.launch.is_none())
            });
        if !wake {
            self.rollback_failed_create(manager, pty, error).await;
        } else if let Err(reason) = self
            .claim_and_cleanup_pending(
                manager,
                pty,
                PendingCleanupEvidence::WakeRetainedBeforeSpawn(error),
            )
            .await
        {
            self.log_create_retained(&format!(
                "rollback=refused stage=create_error reason={reason}"
            ));
            if let Ok(mut s) = self.owner.state.lock() {
                if s.completion.is_none()
                    && s.replacement.as_ref().is_some_and(|p| {
                        p.cleanup == ReplacementCleanupAuthority::Executor(self.executor_nonce)
                            && p.source_stop.is_some()
                            && s.wake_pre_spawn(self.executor_nonce, p.binding)
                    })
                    && matches!(
                        s.effects[LifecycleEffectSlot::WorkTransfer as usize],
                        OwnedEffectState::NotStarted
                    )
                {
                    s.completion = Some(Err(error.into()));
                }
            }
        }
    }

    pub(crate) async fn rollback_retained_wake(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        error: &str,
    ) -> Result<(), &'static str> {
        if !self.ordinary_wake() {
            return Err("foreign-work");
        }
        {
            let Ok(s) = self.owner.state.lock() else {
                return Err("owner-lock");
            };
            let p = s.replacement.as_ref().ok_or("progress")?;
            if p.cleanup != ReplacementCleanupAuthority::Executor(self.executor_nonce) {
                return (p.source_stop.is_some()
                    && s.wake_rollback(self.executor_nonce, p.binding, None)
                        .is_some())
                .then_some(())
                .ok_or("prior-proof");
            }
            if s.completion.is_some() {
                return Err("prior-failure");
            }
        }
        self.claim_and_cleanup_pending(
            manager,
            pty,
            PendingCleanupEvidence::WakeRetainedBeforeSpawn(error),
        )
        .await
    }

    fn wake_absent(&self, b: PendingCreateBinding, p: &PtyManager) -> bool {
        let t = p.response_close_state();
        self.pending_cleanup_runtime_matches(b, None, p)
            && t.generation(b.session_id()).is_none()
            && t.is_healthy()
    }

    pub(in crate::session::selection) async fn claim_and_cleanup_pending(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        evidence: PendingCleanupEvidence<'_>,
    ) -> Result<(), &'static str> {
        use crate::session::manager::acquire_carrier_mutation_permit as permit;
        let wake = matches!(evidence, PendingCleanupEvidence::WakeRetainedBeforeSpawn(_));
        let observe = async |stage: &'static str| {
            let mut deadline = Retry::default();
            loop {
                deadline.check(stage)?;
                let b = self.binding().ok_or("binding-missing")?;
                let guard = permit().await;
                let pending = manager.get_pending_session(b).await;
                deadline.check(stage)?;
                let launch = {
                    let Ok(s) = self.owner.state.lock() else {
                        return Err("launch-lock");
                    };
                    s.replacement.as_ref().and_then(|p| p.launch.clone())
                };
                if let Some(l) = &launch {
                    if wake {
                        return Err("launch-present");
                    }
                    let row = pending.as_ref().ok_or("row-missing")?;
                    if row.token != l.token {
                        return Err("row-token");
                    }
                    if row.backend_kind != l.backend {
                        return Err("row-backend");
                    }
                }
                match self.probe_pty(pty, stage, |owner, p| {
                    let matches = if wake {
                        owner.wake_absent(b, p)
                    } else {
                        owner.pending_cleanup_runtime_matches(b, launch.as_ref(), p)
                    };
                    let kind = p.backend_kind(b.session_id());
                    let same_backend = kind.is_none_or(|kind| {
                        pending.as_ref().is_some_and(|row| row.backend_kind == kind)
                    });
                    (matches && same_backend)
                        .then(|| kind.map(|kind| (kind, p.backend_for_kind(kind))))
                }) {
                    Err("busy") => {
                        drop((guard, pending, launch));
                        deadline.wait(stage).await?;
                    }
                    Err(_) => return Err(if wake { stage } else { "pty-lock" }),
                    Ok(None) => return Err("runtime-mismatch"),
                    Ok(Some(routed)) => {
                        deadline.check(stage)?;
                        break Ok((guard, b, pending, launch, routed));
                    }
                }
            }
        };
        let claim = Uuid::new_v4();
        let (guard, binding, pending, launch, routed) = observe("preclaim").await?;
        let existed = pending.is_some();
        let generation = launch.as_ref().map(|l| l.generation);
        let carrier =
            self.claim_pending_cleanup_state(binding, existed, generation, claim, evidence)?;
        #[cfg(test)]
        if wake {
            self.fixture_milestone("claim");
        }
        drop(guard);
        let effect = self
            .start_effect(LifecycleEffectSlot::PendingRollback)
            .ok_or("effect-start")?;
        drop((pending, launch));

        if !wake {
            let result = self
                .finish_legacy_cleanup(manager, pty, binding, claim, carrier, routed)
                .await;
            effect.complete(result.map(|()| None).map_err(Into::into));
            if result.is_ok() {
                if let Ok(mut state) = self.owner.state.lock() {
                    if let Some(progress) = state.replacement.as_mut() {
                        let _ = progress.phase.mark_rolled_back();
                    }
                }
            }
            return result;
        }
        let attempt = effect.attempt;
        let guard = match observe("claimed").await {
            Ok((guard, b, row, ..)) if b == binding && row.is_some() == existed => Ok(guard),
            Ok(_) => Err("claimed-row"),
            Err(reason) => Err(reason),
        };
        let result = match guard {
            Ok(guard) => {
                self.restore_wake(manager, guard, binding, claim, attempt, carrier)
                    .await
            }
            Err(reason) => Err(reason),
        };
        self.complete_wake_rollback(result, effect, binding, claim)
    }

    pub(in crate::session::selection) fn complete_wake_rollback(
        &self,
        result: Result<(), &'static str>,
        effect: LifecycleEffectGuard,
        binding: PendingCreateBinding,
        claim: Uuid,
    ) -> Result<(), &'static str> {
        let attempt = effect.attempt;
        if let Err(e) = result {
            effect.complete(Err(e.into()));
            return Err(e);
        }
        effect.complete(Ok(Some("wake-before-spawn".into())));
        if let Ok(mut s) = self.owner.state.lock() {
            if s.wake_rollback_at(
                self.executor_nonce,
                binding,
                None,
                ReplacementPhase::RollbackPreparingReleased,
            ) != Some((claim, attempt))
            {
                return Err("rollback-proof");
            }
            let Some(p) = s.replacement.as_mut() else {
                return Err("rollback-proof");
            };
            if !p.phase.mark_rolled_back() {
                return Err("rollback-proof");
            }
        } else {
            return Err("rollback-lock");
        }
        Ok(())
    }

    async fn finish_legacy_cleanup(
        &self,
        manager: &SessionManager,
        pty: &Arc<Mutex<PtyManager>>,
        binding: PendingCreateBinding,
        cleanup_nonce: Uuid,
        carrier: PublishedCarrier,
        routed: RoutedBackend,
    ) -> Result<(), &'static str> {
        let kind = routed.as_ref().map(|(kind, _)| *kind);
        if let Some((_, backend)) = routed {
            // Neither the PTY mutex nor the carrier permit is held here.
            let id = binding.session_id();
            let evidence = backend.kill_with_evidence(id).map_err(|error| {
                log::warn!("[selection] pending runtime kill failed session={id}: {error}");
                "kill"
            })?;
            confirm_exit(evidence).await?;
        }
        let permit = self
            .confirm_runtime_absent(pty, binding, cleanup_nonce, kind)
            .await?;
        manager
            .rollback_pending_create_with_carrier_permit(&permit, binding)
            .await
            .map_err(|error| {
                let id = binding.session_id();
                log::warn!("[selection] pending row rollback failed session={id}: {error}");
                "manager-rollback"
            })?;
        let released = manager
            .with_current_carrier_snapshot(&permit, |current| {
                crate::config::sessions_persistence::abort_owned_carrier_replacement(
                    &permit,
                    &carrier,
                    self.owner.operation,
                    binding.session_id(),
                    current,
                )
            })
            .await;
        if !released {
            return Err("carrier-release");
        }
        let reservations = self.owner.state.lock().ok().and_then(|mut state| {
            let progress = state.replacement.as_mut()?;
            if !progress.phase.mark_rollback_preparing_released() {
                return None;
            }
            Some((
                progress.create_reservation.take(),
                progress.work_reservation.take(),
            ))
        });
        drop(permit);
        drop(reservations);
        Ok(())
    }

    /// Drops B's route and proves that nothing of B is left. Returns the carrier permit under
    /// which that proof holds.
    async fn confirm_runtime_absent(
        &self,
        pty: &Mutex<PtyManager>,
        binding: PendingCreateBinding,
        cleanup_nonce: Uuid,
        routed: Option<SessionBackendKind>,
    ) -> Result<CarrierMutationPermit, &'static str> {
        let mut deadline = Retry::default();
        loop {
            let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
            deadline.check("absence")?;
            if !self.pending_cleanup_is_claimed(cleanup_nonce) {
                return Err("claim-lost");
            }
            let absent = self.probe_pty(pty, "absence", |owner, p| {
                let removed = routed.map_or(Ok(()), |kind| {
                    p.try_remove_route_if_kind(binding.session_id(), kind)
                });
                match removed {
                    Ok(()) => Ok(owner.pending_cleanup_runtime_matches(binding, None, p)),
                    Err(PtyRouteRemovalError::Busy) => Err("busy"),
                    Err(PtyRouteRemovalError::LockPoisoned) => Err("poison"),
                }
            });
            match absent.and_then(|absent| absent) {
                Ok(true) => return Ok(permit),
                Err("busy") => {
                    drop(permit);
                    deadline.wait("absence").await?;
                }
                _ => return Err("runtime-absence-unverified"),
            }
        }
    }

    async fn restore_wake(
        &self,
        manager: &SessionManager,
        guard: CarrierMutationPermit,
        binding: PendingCreateBinding,
        claim: Uuid,
        attempt: Uuid,
        carrier: PublishedCarrier,
    ) -> Result<(), &'static str> {
        use LifecycleEffectSlot::{PendingRollback, WorkTransfer};
        use OwnedEffectState::{Completed, NotStarted, Running};
        {
            let Ok(s) = self.owner.state.lock() else {
                return Err("claimed-lock");
            };
            let p = s.replacement.as_ref().ok_or("progress")?;
            if !s.wake_pre_spawn(self.executor_nonce, binding)
                || p.cleanup != ReplacementCleanupAuthority::Claimed(claim)
                || p.source_executor != SourceExecutorObservation::Active
                || p.phase != ReplacementPhase::Initial
                || !matches!(s.completion, Some(Err(_)))
                || !matches!(s.effects[WorkTransfer as usize], NotStarted)
                || !s.effects.iter().enumerate().all(|(i, e)| {
                    if i == PendingRollback as usize {
                        matches!(e, Running(a) if *a == attempt)
                    } else {
                        matches!(e, NotStarted | Completed { .. })
                    }
                })
            {
                return Err("claimed-state");
            }
        }
        if manager
            .rollback_pending_create_with_carrier_permit(&guard, binding)
            .await
            .is_err()
        {
            return Err("manager-rollback");
        }
        let released = manager
            .with_current_carrier_snapshot(&guard, |current| {
                use crate::config::sessions_persistence::{
                    abort_owned_carrier_replacement, current_protected_carrier,
                };
                abort_owned_carrier_replacement(
                    &guard,
                    &carrier,
                    self.owner.operation,
                    binding.session_id(),
                    current,
                ) && (!current.rows.iter().any(|r| r.id == binding.session_id())
                    && current_protected_carrier(&guard, &carrier, current).is_some())
            })
            .await;
        if !released {
            return Err("carrier-release");
        }
        #[cfg(test)]
        self.fixture_milestone("abort");
        let reservations = self.owner.state.lock().ok().and_then(|mut s| {
            if !s.wake_pre_spawn(self.executor_nonce, binding) {
                return None;
            }
            let p = s.replacement.as_mut()?;
            if p.cleanup != ReplacementCleanupAuthority::Claimed(claim) {
                return None;
            }
            if !p.phase.mark_rollback_preparing_released() {
                return None;
            }
            Some((p.create_reservation.take(), p.work_reservation.take()))
        });
        drop(guard);
        let extracted = reservations.is_some();
        drop(reservations);
        #[cfg(test)]
        self.fixture_milestone("drop");
        if !extracted {
            return Err("reservation-take");
        }
        Ok(())
    }
}

async fn confirm_exit(mut evidence: KillEvidence) -> Result<(), &'static str> {
    let end = tokio::time::Instant::now() + EXIT_WAIT;
    loop {
        if let Some(settled) = evidence.settled() {
            return settled;
        }
        if tokio::time::Instant::now() >= end {
            return Err("exit-timeout");
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[derive(Default)]
struct Retry(Option<tokio::time::Instant>);

impl Retry {
    fn check(&self, stage: &'static str) -> Result<(), &'static str> {
        if self.0.is_some_and(|end| tokio::time::Instant::now() >= end) {
            Err(stage)
        } else {
            Ok(())
        }
    }

    async fn wait(&mut self, stage: &'static str) -> Result<(), &'static str> {
        self.0
            .get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_secs(2));
        self.check(stage)?;
        tokio::time::sleep(Duration::from_millis(5)).await;
        self.check(stage)
    }
}
