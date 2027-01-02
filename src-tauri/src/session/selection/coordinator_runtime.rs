//! Runtime side of `SelectionCoordinator`: spawns the worker loop (`start_with_host`), runs
//! tracked blocking seed work, submits conditional response-close jobs, and drives restart
//! and root lifecycle entries through admission to the worker queue.
//!
//! Also defines `RestoreBarrierGuard`, which releases the restore barrier on finish or drop.
//! It does not execute jobs; that happens in `worker` and `execute`. Construction and
//! retained-entry bookkeeping live in `coordinator_lifecycle`.

use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use tokio::sync::oneshot;
use uuid::Uuid;

use crate::pty::manager::PtyManager;
use crate::session::session::SessionInfo;

use super::admission::{
    BlockingSeedAwaitGuard, BlockingSeedTaskError, BlockingSeedWorkerResult, CriticalAdmissionKey,
    CriticalAdmissionKind, WorkerCompletionGuard,
};
use super::envelope::CoordinatorEnvelope;
use super::envelope::{
    ConditionalResponseClose, CoordinatorInner, CoordinatorJob, CriticalAdmissionGuard,
    SelectionCoordinator,
};
use super::payload::SelectionCoordinatorError;
use super::replacement::{
    LifecycleEffectGuard, LifecycleEffectSlot, OwnedEffectState, OwnedLifecycleEntry,
    OwnedReplacementDescriptor, ReplacementOwner, ReplacementStage,
};
use super::replacement::{LifecycleLease, RestartJobRequest, RootJobRequest};
use super::response_close::{
    response_registration_route, response_registration_row, ResponseCloseRegistration,
};
use super::transaction::SelectionTransaction;
use super::transaction::{LifecycleAdmission, LifecycleExecutor, SelectionContext, SelectionHost};
use super::turn::IN_SELECTION_WORKER;

#[cfg(test)]
static REJECT_NEXT_RESPONSE_CLOSE_RESERVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl SelectionCoordinator {
    #[cfg(test)]
    pub(crate) fn reject_next_response_close_reserve_for_test() {
        REJECT_NEXT_RESPONSE_CLOSE_RESERVE.store(true, std::sync::atomic::Ordering::Release);
    }
    pub(crate) fn start_with_host<C: SelectionContext>(
        &self,
        host: C::Host,
        executor: Option<Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>>,
    ) -> Result<(), SelectionCoordinatorError> {
        let Some(executor) = executor else {
            log::error!("[selection] lifecycle executor binding missing at coordinator start");
            return Err(SelectionCoordinatorError::Unavailable);
        };
        if let Some(pty) = host.pty_optional() {
            let container_backend = pty
                .lock()
                .map_err(|_| SelectionCoordinatorError::Unavailable)?
                .container_backend();
            let mut cleanup_pty = self
                .inner
                .cleanup_pty
                .lock()
                .map_err(|_| SelectionCoordinatorError::Unavailable)?;
            *cleanup_pty = Some(Arc::downgrade(pty));
            let mut cleanup_container_backend = self
                .inner
                .cleanup_container_backend
                .lock()
                .map_err(|_| SelectionCoordinatorError::Unavailable)?;
            *cleanup_container_backend = Some(Arc::downgrade(&container_backend));
        }
        let receiver = self
            .inner
            .receiver
            .lock()
            .map_err(|_| SelectionCoordinatorError::Unavailable)?
            .take()
            .ok_or(SelectionCoordinatorError::Unavailable)?;
        let inner = Arc::clone(&self.inner);
        let worker_host = host.clone();
        let handle = host
            .tasks()
            .spawn(Box::pin(IN_SELECTION_WORKER.scope((), async move {
                SelectionTransaction::<C>::worker_loop(worker_host, inner, receiver, executor)
                    .await;
            })));
        let mut worker = self
            .inner
            .worker
            .lock()
            .map_err(|_| SelectionCoordinatorError::Unavailable)?;
        *worker = Some(handle);
        Ok(())
    }

    pub(crate) async fn run_blocking_seed_work<F, T>(
        &self,
        work: F,
    ) -> Result<T, BlockingSeedTaskError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let tracker = Arc::clone(&self.inner.blocking_seed_work);
        let id = tracker.register(&self.inner.phase)?;
        let worker_tracker = Arc::clone(&tracker);
        let handle = tokio::task::spawn_blocking(move || {
            if !worker_tracker.begin(id) {
                return BlockingSeedWorkerResult::CanceledBeforeStart;
            }
            let _completion = WorkerCompletionGuard {
                tracker: worker_tracker,
                id,
            };
            BlockingSeedWorkerResult::Completed(work())
        });
        tracker.attach_abort(id, handle.abort_handle());
        let mut waiter = BlockingSeedAwaitGuard {
            tracker,
            id,
            armed: true,
        };
        let joined = handle.await;
        waiter.disarm();
        match joined {
            Ok(BlockingSeedWorkerResult::Completed(result)) => Ok(result),
            Ok(BlockingSeedWorkerResult::CanceledBeforeStart) => {
                Err(BlockingSeedTaskError::CanceledBeforeStart)
            }
            Err(error) if error.is_cancelled() => Err(BlockingSeedTaskError::CanceledBeforeStart),
            Err(error) => Err(BlockingSeedTaskError::Join(error.to_string())),
        }
    }

    pub(super) async fn try_response_close<C: SelectionContext>(
        &self,
        host: &C::Host,
        registration: &ResponseCloseRegistration,
    ) -> Result<(), SelectionCoordinatorError> {
        let tracker = host.response_close_required().clone();
        let pty = host.pty_required().clone();
        let manager = self.inner.manager.read().await.clone();
        let settings = host.settings_required();
        Self::sample_response_close_work(&tracker, &pty, &manager, settings, registration).await;
        let key = CriticalAdmissionKey {
            session_id: registration.member.session_id,
            kind: CriticalAdmissionKind::ResponseClose,
        };
        let critical = {
            let mut keys = self.inner.critical_keys.lock().map_err(|_| {
                registration.diagnostic_poll_outcome(3, "critical_key_lock_error");
                SelectionCoordinatorError::Unavailable
            })?;
            if !keys.insert(key) {
                registration.diagnostic_poll_outcome(4, "duplicate_critical_key");
                return Ok(());
            }
            CriticalAdmissionGuard::new(&self.inner, key)
        };
        #[cfg(test)]
        if REJECT_NEXT_RESPONSE_CLOSE_RESERVE.swap(false, std::sync::atomic::Ordering::AcqRel) {
            registration.diagnostic_poll_outcome(5, "reserve_envelope_error");
            return Err(SelectionCoordinatorError::Busy);
        }
        let (admission, slot) = self.try_reserve_envelope().inspect_err(|_| {
            registration.diagnostic_poll_outcome(5, "reserve_envelope_error");
        })?;
        let settings = settings.read().await;
        let carrier_permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        if self.restore_is_active() {
            registration.diagnostic_poll_outcome(6, "restore_active");
            return Ok(());
        }
        let mut diagnostic_reason = (7, "ticket_absent");
        let ticket = manager
            .with_current_carrier_snapshot(&carrier_permit, |current| {
                let (member, coordinator) =
                    Self::response_close_rows(current, registration, &pty, &mut diagnostic_reason)?;
                let now = Instant::now();
                tracker.apply_settings(
                    settings.response_close_enabled,
                    settings.response_close_idle_seconds,
                    now,
                );
                tracker.publish_manager_facts(
                    registration.member.clone(),
                    true,
                    crate::session::session::is_working(member),
                    now,
                );
                tracker.publish_manager_facts(
                    registration.coordinator.clone(),
                    false,
                    crate::session::session::is_working(coordinator),
                    now,
                );
                Self::select_response_close_ticket(&tracker, member.id, now, &mut diagnostic_reason)
            })
            .await;
        drop(carrier_permit);
        let Some(ticket) = ticket else {
            registration.diagnostic_poll_outcome(diagnostic_reason.0, diagnostic_reason.1);
            return Ok(());
        };
        if ticket.committed_binding().member != registration.member {
            registration.diagnostic_poll_outcome(16, "committed_binding_mismatch");
            return Ok(());
        }
        drop(slot.send(CoordinatorEnvelope {
            job: CoordinatorJob::ConditionalResponseClose {
                request: ConditionalResponseClose { ticket },
            },
            _admission: admission,
            _create_ticket: None,
            _critical_admission: Some(critical),
        }));
        registration.diagnostic_poll_outcome(17, "envelope_submitted");
        Ok(())
    }

    fn select_response_close_ticket(
        tracker: &crate::pty::manager::ResponseCloseState,
        member_id: Uuid,
        now: Instant,
        diagnostic_reason: &mut (u64, &'static str),
    ) -> Option<crate::pty::manager::ResponseCloseTicket> {
        match tracker.select_ticket(member_id, now) {
            Ok(ticket) => Some(ticket),
            Err(error) => {
                if log::log_enabled!(
                    target: "agentscommander_lib::response_close_diag",
                    log::Level::Debug
                ) {
                    use crate::pty::manager::ResponseCloseError;
                    *diagnostic_reason = match error {
                        ResponseCloseError::Unavailable => (12, "select_ticket_unavailable"),
                        ResponseCloseError::Unknown => (13, "select_ticket_unknown"),
                        ResponseCloseError::Conflict => (14, "select_ticket_conflict"),
                        ResponseCloseError::ClosingDeferred => {
                            (15, "select_ticket_closing_deferred")
                        }
                    };
                }
                None
            }
        }
    }

    async fn sample_response_close_work(
        tracker: &crate::pty::manager::ResponseCloseState,
        pty: &Arc<Mutex<PtyManager>>,
        manager: &crate::session::manager::SessionManager,
        settings: &crate::config::settings::SettingsState,
        registration: &ResponseCloseRegistration,
    ) {
        let Some(mark) = tracker.sample_work_mark(&registration.member, &registration.coordinator)
        else {
            return;
        };
        let work = match manager.get_session(registration.member.session_id).await {
            Some(row) => {
                let helpers = settings
                    .read()
                    .await
                    .response_close_helper_patterns(row.agent_id.as_deref());
                let backend = pty
                    .lock()
                    .ok()
                    .map(|pty| pty.backend_for_kind(registration.member.backend));
                crate::pty::backend::probe_detached_work(
                    backend,
                    registration.member.clone(),
                    registration.coordinator.clone(),
                    row,
                    helpers,
                )
                .await
            }
            None => crate::pty::response_close::DetachedWork::Unknown {
                reason: "session_missing",
            },
        };
        let _ = tracker.note_detached_work(mark, work, "sample");
    }

    pub(crate) async fn restart_lifecycle_with_host<C: SelectionContext>(
        &self,
        host: C::Host,
        request: RestartJobRequest,
        executor: Option<Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>>,
    ) -> Result<SessionInfo, String> {
        let executor =
            executor.ok_or_else(|| SelectionCoordinatorError::Unavailable.to_string())?;
        self.submit_lifecycle_entry::<C>(
            host,
            OwnedReplacementDescriptor::EntryRestart(request),
            executor,
        )
        .await
        .map(|(info, _)| info)
    }

    pub(crate) async fn root_lifecycle_with_disposition_and_host<C: SelectionContext>(
        &self,
        host: C::Host,
        request: RootJobRequest,
        executor: Option<Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>>,
    ) -> Result<(SessionInfo, bool), String> {
        let executor =
            executor.ok_or_else(|| SelectionCoordinatorError::Unavailable.to_string())?;
        self.submit_lifecycle_entry::<C>(
            host,
            OwnedReplacementDescriptor::EntryRoot(request),
            executor,
        )
        .await
    }

    async fn submit_lifecycle_entry<C: SelectionContext>(
        &self,
        host: C::Host,
        descriptor: OwnedReplacementDescriptor,
        executor: Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>,
    ) -> Result<(SessionInfo, bool), String> {
        // Original real capacity probe precedes acceptance and validation.
        let (admission, slot) = self
            .try_reserve_envelope()
            .map_err(|error| error.to_string())?;
        let (owner, executor_nonce) = Self::prepare_lifecycle_owner(descriptor);
        let (publication, result) = oneshot::channel();
        self.insert_lifecycle_entry(&owner)?;
        drop(slot);
        drop(admission);
        let coordinator = self.clone();
        crate::config::sessions_persistence::run_owned_persist_core(async move {
            let execution = coordinator
                .execute_accepted_entry::<C>(&host, owner.clone(), executor_nonce, executor)
                .await;
            coordinator
                .finish_lifecycle_entry(&owner, executor_nonce, execution, publication)
                .await;
        })
        .await;
        result
            .await
            .map_err(|_| SelectionCoordinatorError::Unavailable.to_string())?
    }

    async fn execute_accepted_entry<C: SelectionContext>(
        &self,
        host: &C::Host,
        owner: Arc<ReplacementOwner>,
        executor_nonce: Uuid,
        executor: Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>,
    ) -> (Result<SessionInfo, String>, bool) {
        if let Err(error) = self.wait_for_restore_release().await {
            return (Err(error), true);
        }
        let transaction = SelectionTransaction::<C>::new_host(host.clone(), Weak::new())
            .with_lifecycle_executor(Arc::clone(&executor));
        if matches!(&owner.descriptor, OwnedReplacementDescriptor::EntryRoot(_)) {
            let effect = Self::initial_root_directory_effect(&owner, executor_nonce);
            let Some(effect) = effect else {
                return std::future::pending().await;
            };
            if let Err(error) = executor.ensure_root_directory(effect) {
                return (Err(error), true);
            }
        }
        let root_directory = Self::completed_root_directory(&owner);
        let (requested, root_request) = match &owner.descriptor {
            OwnedReplacementDescriptor::EntryRestart(request) => (Some(request.session_id), false),
            OwnedReplacementDescriptor::EntryRoot(_) => (None, true),
            OwnedReplacementDescriptor::Replacement(_) => return std::future::pending().await,
        };
        let authority = match self
            .admit_lifecycle_entry(
                &transaction,
                &owner,
                executor_nonce,
                &executor,
                (requested, root_request),
                root_directory,
            )
            .await
        {
            Ok(authority) => authority,
            Err(error) => return (Err(error), true),
        };
        if let Ok(mut state) = owner.state.lock() {
            state.claim.record_claim(executor.has_claim(&authority));
        }
        let (admission, slot) = match self.try_reserve_envelope() {
            Ok(capacity) => capacity,
            Err(error) => {
                let released = executor.release(authority);
                if let Ok(mut state) = owner.state.lock() {
                    state.claim.record_sidecar_release(released);
                }
                return (Err(error.to_string()), true);
            }
        };
        let (response, receiver) = oneshot::channel();
        let entry = OwnedLifecycleEntry {
            owner: owner.clone(),
            executor_nonce,
            authority: Some(authority),
        };
        if let Ok(mut state) = owner.state.lock() {
            owner.transition(&mut state, ReplacementStage::Queued);
        }
        let job = match &owner.descriptor {
            OwnedReplacementDescriptor::EntryRestart(request) => CoordinatorJob::RestartLifecycle {
                request: request.clone(),
                entry,
                response,
            },
            OwnedReplacementDescriptor::EntryRoot(request) => CoordinatorJob::RootLifecycle {
                request: request.clone(),
                entry,
                response,
            },
            OwnedReplacementDescriptor::Replacement(_) => return std::future::pending().await,
        };
        drop(slot.send(CoordinatorEnvelope {
            job,
            _admission: admission,
            _create_ticket: None,
            _critical_admission: None,
        }));
        match receiver.await {
            Ok(result) => (result, false),
            Err(_) => {
                // Lost internal outcome has no public fabricated result or retry.
                Self::retain_ambiguous_entry(&owner);
                std::future::pending().await
            }
        }
    }

    async fn admit_lifecycle_entry<T>(
        &self,
        transaction: &T,
        owner: &Arc<ReplacementOwner>,
        executor_nonce: Uuid,
        executor: &Arc<dyn LifecycleExecutor<T>>,
        (requested, root_request): (Option<Uuid>, bool),
        mut root_directory: Option<String>,
    ) -> Result<LifecycleLease, String> {
        loop {
            self.wait_for_restore_release().await?;
            if self.inner.shutdown.is_cancelled() {
                return Err(SelectionCoordinatorError::Unavailable.to_string());
            }
            let admission = tokio::select! {
                biased;
                () = self.inner.shutdown.cancelled() => {
                    return Err(SelectionCoordinatorError::Unavailable.to_string());
                }
                admission = executor.prepare(
                    transaction, owner.operation, requested, root_request,
                    root_directory.as_deref(),
                ) => admission,
            };
            match admission {
                Ok(LifecycleAdmission::Ready(authority)) => return Ok(authority),
                Ok(LifecycleAdmission::Waiting) => {
                    // Every failed probe has dropped its own stripe/exact/claim.
                    tokio::task::yield_now().await;
                }
                Ok(LifecycleAdmission::NeedsRootDirectory) => {
                    let effect = Self::pending_root_directory_effect(owner, executor_nonce);
                    let Some(effect) = effect else {
                        return std::future::pending().await;
                    };
                    root_directory = Some(executor.ensure_root_directory(effect)?);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn response_close_rows<'a>(
        current: &'a crate::session::manager::CarrierSnapshot,
        registration: &ResponseCloseRegistration,
        pty: &Arc<Mutex<PtyManager>>,
        diagnostic_reason: &mut (u64, &'static str),
    ) -> Option<(
        &'a crate::session::session::Session,
        &'a crate::session::session::Session,
    )> {
        let member = response_registration_row(current, &registration.member).or_else(|| {
            if log::log_enabled!(
                target: "agentscommander_lib::response_close_diag",
                log::Level::Debug
            ) {
                *diagnostic_reason = (8, "current_member_rejected");
            }
            None
        })?;
        let coordinator =
            response_registration_row(current, &registration.coordinator).or_else(|| {
                if log::log_enabled!(
                    target: "agentscommander_lib::response_close_diag",
                    log::Level::Debug
                ) {
                    *diagnostic_reason = (9, "current_coordinator_rejected");
                }
                None
            })?;
        if member.backend_kind != crate::pty::backend::SessionBackendKind::LocalProcess
            || member.is_root_agent
            || member.is_coordinator
            || member.agent_kind.is_none()
            || !coordinator.is_coordinator
            || coordinator.is_root_agent
        {
            if log::log_enabled!(
                target: "agentscommander_lib::response_close_diag",
                log::Level::Debug
            ) {
                *diagnostic_reason = (10, "role_or_backend_rejected");
            }
            return None;
        }
        if !response_registration_route(pty, &registration.member, member)
            || !response_registration_route(pty, &registration.coordinator, coordinator)
        {
            if log::log_enabled!(
                target: "agentscommander_lib::response_close_diag",
                log::Level::Debug
            ) {
                *diagnostic_reason = (11, "member_or_coordinator_route_rejected");
            }
            return None;
        }
        Some((member, coordinator))
    }

    fn retain_ambiguous_entry(owner: &Arc<ReplacementOwner>) {
        if let Ok(mut state) = owner.state.lock() {
            owner.transition(&mut state, ReplacementStage::Ambiguous);
            state
                .retained_reason
                .get_or_insert_with(|| "lifecycle internal result lost".into());
        }
    }

    fn completed_root_directory(owner: &Arc<ReplacementOwner>) -> Option<String> {
        owner.state.lock().ok().and_then(|state| {
            match &state.effects[LifecycleEffectSlot::RootDirectory as usize] {
                OwnedEffectState::Completed {
                    outcome: Ok(Some(path)),
                    ..
                } => Some(path.clone()),
                _ => None,
            }
        })
    }

    fn pending_root_directory_effect(
        owner: &Arc<ReplacementOwner>,
        executor_nonce: Uuid,
    ) -> Option<LifecycleEffectGuard> {
        owner.state.lock().ok().and_then(|mut state| {
            if state.executor_nonce != executor_nonce
                || !matches!(
                    state.effects[LifecycleEffectSlot::RootDirectory as usize],
                    OwnedEffectState::NotStarted
                )
            {
                return None;
            }
            let attempt = Uuid::new_v4();
            state.effects[LifecycleEffectSlot::RootDirectory as usize] =
                OwnedEffectState::Running(attempt);
            Some(LifecycleEffectGuard {
                owner: owner.clone(),
                slot: LifecycleEffectSlot::RootDirectory,
                attempt,
                completed: false,
            })
        })
    }

    fn initial_root_directory_effect(
        owner: &Arc<ReplacementOwner>,
        executor_nonce: Uuid,
    ) -> Option<LifecycleEffectGuard> {
        owner.state.lock().ok().and_then(|mut state| {
            if state.executor_nonce != executor_nonce
                || state.stage != ReplacementStage::EntryWaiting
            {
                return None;
            }
            let attempt = Uuid::new_v4();
            state.effects[LifecycleEffectSlot::RootDirectory as usize] =
                OwnedEffectState::Running(attempt);
            Some(LifecycleEffectGuard {
                owner: owner.clone(),
                slot: LifecycleEffectSlot::RootDirectory,
                attempt,
                completed: false,
            })
        })
    }
}

pub struct RestoreBarrierGuard {
    pub(super) coordinator: Weak<CoordinatorInner>,
    pub(super) nonce: Uuid,
    pub(super) release: Option<oneshot::Sender<()>>,
}

impl RestoreBarrierGuard {
    pub(crate) fn transaction_with_host<C: SelectionContext>(
        &self,
        host: C::Host,
    ) -> SelectionTransaction<C> {
        let mut transaction = SelectionTransaction::<C>::new_host(host, self.coordinator.clone());
        transaction.restore_nonce = Some(self.nonce);
        transaction
    }

    fn release_worker(&mut self) {
        if let Some(release) = self.release.take() {
            if release.send(()).is_err() {
                log::warn!("[selection] restore barrier worker ended before completion signal");
            }
        }
    }

    pub fn finish(mut self) {
        self.release_worker();
    }
}

impl Drop for RestoreBarrierGuard {
    fn drop(&mut self) {
        if self.release.is_some() {
            log::warn!("[selection] restore barrier released by dropped owner");
            self.release_worker();
        }
    }
}
