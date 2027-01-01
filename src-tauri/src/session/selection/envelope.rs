//! Queue envelope types for the selection coordinator: `CoordinatorEnvelope` carries a job
//! with its admission, critical-key and create-ticket guards; `EnvelopeHold` keeps those
//! guards after the job moves out and releases them before each completion send.
//!
//! Also holds `RestoreSubmissionPhaseGuard` and `FinalizedOwnedCarryCapability`, the sealed
//! carry capability. It does not reserve capacity or run jobs; that lives in the
//! `coordinator_*` and `worker` modules.

use std::collections::HashSet;
use std::fmt;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::pty::container_backend::ContainerTransportBackend;
use crate::pty::manager::PtyManager;
use crate::session::manager::{PendingCreateBinding, SessionManager};
use crate::session::session::SessionInfo;
use crate::session::warnings::SessionWarning;

use super::admission::{BlockingSeedWorkTracker, CoordinatorPhase, CriticalAdmissionKey};
pub(crate) use super::authority::FinalizedOwnedCarryOutcome;
use super::payload::{SelectionCause, SelectionSource, SessionSelection, TrustedResourceIntent};
use super::replacement::{
    OwnedLifecycleEntry, OwnedSourceValidation, PreparedOwnedReplacement, ReplacementOwner,
    RestartJobRequest, RetainedReplacements, RootJobRequest, SourceExecutorGuard,
    SourceExecutorObservation,
};
#[cfg(test)]
use super::replacement_fixture::ReplacementFixtureControl;
use super::task;
#[cfg(test)]
use super::{OpaqueFixtureInput, OpaqueFixtureOutput};

pub(super) struct CriticalAdmissionGuard {
    pub(super) inner: Weak<CoordinatorInner>,
    pub(super) key: CriticalAdmissionKey,
}

impl CriticalAdmissionGuard {
    pub(in crate::session) fn new(
        inner: &Arc<CoordinatorInner>,
        key: CriticalAdmissionKey,
    ) -> Self {
        Self {
            inner: Arc::downgrade(inner),
            key,
        }
    }
}

impl Drop for CriticalAdmissionGuard {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            remove_critical_key(&inner, self.key);
        }
    }
}

pub(super) struct CriticalAdmissionReservation {
    pub(super) admission: OwnedSemaphorePermit,
    pub(super) slot: mpsc::OwnedPermit<CoordinatorEnvelope>,
    pub(super) guard: CriticalAdmissionGuard,
}
fn remove_critical_key(inner: &Arc<CoordinatorInner>, key: CriticalAdmissionKey) {
    match inner.critical_keys.lock() {
        Ok(mut keys) => {
            keys.remove(&key);
        }
        Err(error) => {
            log::error!(
                target: "agentscommander_lib::session::selection::shutdown_cleanup",
                "[selection] critical-key lock poisoned session={} kind={:?}: {}",
                key.session_id,
                key.kind,
                error
            );
        }
    }
}

/// A transient handle to the same data-only owner retained by `CoordinatorInner`.
/// No app, backend, guard, task or future returns from that root.
#[derive(Clone)]
pub(crate) struct OwnedReplacementContinuation {
    pub(super) owner: Arc<ReplacementOwner>,
    pub(super) coordinator: Weak<CoordinatorInner>,
    pub(super) executor_nonce: Uuid,
    // Transient executor/request only. ReplacementOwner never stores this
    // callback, its app captures, or the future it creates.
    pub(super) source_validation: Option<OwnedSourceValidation>,
    #[cfg(test)]
    pub(super) fixture: Option<Arc<ReplacementFixtureControl>>,
}

impl fmt::Debug for OwnedReplacementContinuation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnedReplacementContinuation")
            .field("operation", &self.owner.operation)
            .finish_non_exhaustive()
    }
}

pub(crate) enum ReplacementAdmissionStep {
    Waiting(PreparedOwnedReplacement),
    Accepted(OwnedReplacementContinuation),
}

impl SourceExecutorGuard {
    pub(crate) fn bind(&mut self, continuation: &OwnedReplacementContinuation) -> bool {
        if let Some((owner, nonce)) = &self.bound {
            return Arc::ptr_eq(owner, &continuation.owner)
                && *nonce == continuation.executor_nonce;
        }
        let Ok(mut state) = continuation.owner.state.lock() else {
            return false;
        };
        if state.executor_nonce != continuation.executor_nonce {
            return false;
        }
        let Some(progress) = state.replacement.as_mut() else {
            return false;
        };
        if progress.source_executor != SourceExecutorObservation::NotStarted {
            return false;
        }
        progress.source_executor = SourceExecutorObservation::Active;
        self.bound = Some((continuation.owner.clone(), continuation.executor_nonce));
        true
    }
}

/// Core session destruction logic shared by the Tauri command and the `MailboxPoller`.
/// Kills PTY, detaches Telegram bridge, removes from `SessionManager`, persists, and emits events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestructionSource {
    ManualClose,
    AutoClose,
    SpawnRollback,
    BackgroundCleanup,
    /// #3317 - mailbox purge/close-session discard; behaves as
    /// `BackgroundCleanup` except that it may retire a proven-quiescent response-close Closing.
    ExplicitDiscard,
}

impl DestructionSource {
    pub(crate) fn cause(self) -> SelectionCause {
        match self {
            Self::ManualClose => SelectionCause::ManualClose,
            Self::AutoClose => SelectionCause::AutoClose,
            Self::SpawnRollback => SelectionCause::SpawnRollback,
            Self::BackgroundCleanup | Self::ExplicitDiscard => SelectionCause::BackgroundCleanup,
        }
    }

    pub(crate) fn selection_source(self) -> SelectionSource {
        match self {
            Self::ManualClose => SelectionSource::ManualClose,
            Self::AutoClose => SelectionSource::AutoClose,
            Self::SpawnRollback => SelectionSource::SpawnRollback,
            Self::BackgroundCleanup | Self::ExplicitDiscard => SelectionSource::BackgroundCleanup,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DestroyRequest {
    pub ids: Vec<Uuid>,
    pub source: DestructionSource,
    pub force_destroy_root: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DestroyOutcome {
    pub destroyed_ids: Vec<Uuid>,
    pub retained_exited_ids: Vec<Uuid>,
    pub failed: Vec<(Uuid, String)>,
}

impl DestroyOutcome {
    pub fn succeeded(&self, id: Uuid) -> bool {
        self.destroyed_ids.contains(&id) || self.retained_exited_ids.contains(&id)
    }

    pub(crate) fn into_single_result(self, id: Uuid) -> Result<(), String> {
        if self.succeeded(id) {
            return Ok(());
        }
        let message = self
            .failed
            .into_iter()
            .find(|(failed_id, _)| *failed_id == id)
            .map_or_else(|| "Session not found".to_string(), |(_, message)| message);
        Err(message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionRequest {
    UserSwitch { session_id: Uuid },
    Restore { persisted_target: Option<Uuid> },
}

impl SelectionRequest {
    pub fn user_switch(session_id: Uuid) -> Self {
        Self::UserSwitch { session_id }
    }

    pub(crate) fn restore(persisted_target: Option<Uuid>) -> Self {
        Self::Restore { persisted_target }
    }
}

#[derive(Debug)]
pub(super) struct FinalizeCreateRequest {
    pub(super) owned_replacement: Option<OwnedReplacementContinuation>,
    pub(super) binding: PendingCreateBinding,
    pub(super) cause: SelectionCause,
    pub(super) auto_select_precondition: Option<(String, u64)>,
    pub(super) warnings: Vec<SessionWarning>,
}

pub(super) struct ConditionalResponseClose {
    pub(super) ticket: crate::pty::manager::ResponseCloseTicket,
}

impl fmt::Debug for ConditionalResponseClose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConditionalResponseClose")
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(super) enum CoordinatorJob {
    #[cfg(test)]
    InlineReplacementFixture {
        input: OpaqueFixtureInput,
        control: Arc<ReplacementFixtureControl>,
        response: oneshot::Sender<OpaqueFixtureOutput>,
    },
    Transition {
        request: SelectionRequest,
        response: oneshot::Sender<Result<Option<SessionSelection>, String>>,
    },
    Snapshot {
        response: oneshot::Sender<Result<SessionSelection, String>>,
    },
    FinalizeCreate {
        request: FinalizeCreateRequest,
        response: oneshot::Sender<Result<SessionInfo, String>>,
    },
    RollbackCreate {
        binding: PendingCreateBinding,
    },
    RouteLoss {
        session_id: Uuid,
        exit_code: i32,
        response: oneshot::Sender<Result<(), String>>,
    },
    ConditionalResponseClose {
        request: ConditionalResponseClose,
    },
    Destroy {
        request: DestroyRequest,
        response: oneshot::Sender<Result<DestroyOutcome, String>>,
    },
    RestartLifecycle {
        entry: OwnedLifecycleEntry,
        request: RestartJobRequest,
        response: oneshot::Sender<Result<SessionInfo, String>>,
    },
    RootLifecycle {
        entry: OwnedLifecycleEntry,
        request: RootJobRequest,
        response: oneshot::Sender<Result<SessionInfo, String>>,
    },
    ResourceKill {
        session_id: Uuid,
        intent: TrustedResourceIntent,
        response: oneshot::Sender<Result<crate::resource_monitor::ResourceKillResult, String>>,
    },
    Detach {
        session_id: Uuid,
        geometry: Option<crate::config::settings::WindowGeometry>,
        suppress_selection: bool,
        response: oneshot::Sender<Result<String, String>>,
    },
    Attach {
        session_id: Uuid,
        response: oneshot::Sender<Result<(), String>>,
    },
    RestoreBarrier {
        nonce: Uuid,
        started: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    },
}

pub(super) struct CoordinatorInner {
    pub(super) retained_replacements: Mutex<RetainedReplacements>,
    pub(super) sender: mpsc::Sender<CoordinatorEnvelope>,
    pub(super) receiver: Mutex<Option<mpsc::Receiver<CoordinatorEnvelope>>>,
    pub(super) admission: Arc<Semaphore>,
    pub(super) create_tickets: Arc<Semaphore>,
    pub(super) manager: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) phase: AtomicU8,
    pub(super) blocking_seed_work: Arc<BlockingSeedWorkTracker>,
    pub(super) critical_keys: Mutex<HashSet<CriticalAdmissionKey>>,
    pub(super) shutdown: CancellationToken,
    pub(super) worker: Mutex<Option<Pin<Box<dyn task::SelectionTask>>>>,
    pub(super) retained_workers: Mutex<Vec<Pin<Box<dyn task::SelectionTask>>>>,
    pub(super) retained_cleanup_tasks:
        Mutex<Vec<tokio::task::JoinHandle<crate::pty::container_backend::ContainerShutdownReport>>>,
    pub(super) retained_rollback_tasks: Mutex<Vec<tokio::task::JoinHandle<Vec<String>>>>,
    pub(super) cleanup_pty: Mutex<Option<Weak<Mutex<PtyManager>>>>,
    pub(super) cleanup_container_backend: Mutex<Option<Weak<ContainerTransportBackend>>>,
}

#[derive(Clone)]
pub struct SelectionCoordinator {
    pub(super) inner: Arc<CoordinatorInner>,
}

pub(super) struct CoordinatorEnvelope {
    // Admission and critical key are declared before `job` so an envelope
    // dropped without execution frees both before `job` drops the caller's sender.
    pub(super) _admission: OwnedSemaphorePermit,
    pub(super) _critical_admission: Option<CriticalAdmissionGuard>,
    pub(super) job: CoordinatorJob,
    pub(super) _create_ticket: Option<OwnedSemaphorePermit>,
}

/// The guards an executing envelope still owns after its job moved out.
pub(super) struct EnvelopeHold {
    pub(super) admission: Option<OwnedSemaphorePermit>,
    pub(super) critical_admission: Option<CriticalAdmissionGuard>,
    pub(super) _create_ticket: Option<OwnedSemaphorePermit>,
}

impl CoordinatorEnvelope {
    pub(super) fn into_parts(self) -> (CoordinatorJob, EnvelopeHold) {
        let CoordinatorEnvelope {
            _admission: admission,
            _critical_admission: critical_admission,
            job,
            _create_ticket: create_ticket,
        } = self;
        (
            job,
            EnvelopeHold {
                admission: Some(admission),
                critical_admission,
                _create_ticket: create_ticket,
            },
        )
    }
}

impl EnvelopeHold {
    /// Capacity first, then the dedup key. Runs before every completion send.
    /// The create ticket is not released here. A finalize result drops it before its send;
    /// the `None` arm and the non-owned shutdown drain wake first, then drop it with the hold.
    pub(super) fn release(&mut self) {
        drop(self.admission.take());
        drop(self.critical_admission.take());
    }

    pub(super) fn is_released(&self) -> bool {
        self.admission.is_none() && self.critical_admission.is_none()
    }

    /// Releases, then sends. Use only for a completion send.
    pub(super) fn respond<T>(&mut self, response: oneshot::Sender<T>, value: T) -> Result<(), T> {
        self.release();
        response.send(value)
    }
}

/// A canceled admission must not strand startup in Restoring. Never overwrite
/// a concurrent Closing transition when returning the unaccepted admission.
pub(super) struct RestoreSubmissionPhaseGuard<'a> {
    pub(super) phase: &'a AtomicU8,
}

impl Drop for RestoreSubmissionPhaseGuard<'_> {
    fn drop(&mut self) {
        let _ = self.phase.compare_exchange(
            CoordinatorPhase::Restoring as u8,
            CoordinatorPhase::Bootstrapping as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

/// Constructed only by the owned continuation after its initial B receipt and
/// the current A/Preparing/launch relation have been checked under the same U.
/// This capability never lives in an owner record or a serialized value.
pub(in crate::session) struct FinalizedOwnedCarryCapability {
    pub(super) owner: Arc<ReplacementOwner>,
    pub(super) operation: Uuid,
    pub(super) preparing_nonce: Uuid,
    pub(super) previous: Uuid,
    pub(super) binding: PendingCreateBinding,
    pub(super) token: Uuid,
    pub(super) expected_version: u64,
    pub(super) telegram_bot_id: Option<String>,
    pub(super) communication: Option<crate::session::session::SessionCommunication>,
    pub(super) start_fresh_on_restore: bool,
}

impl FinalizedOwnedCarryCapability {
    pub(in crate::session) fn bound_operation(&self) -> bool {
        self.operation == self.owner.operation
            && self.preparing_nonce == self.operation
            && self.previous != self.binding.session_id()
    }
    pub(in crate::session) fn session_id(&self) -> Uuid {
        self.binding.session_id()
    }
    pub(in crate::session) fn token(&self) -> Uuid {
        self.token
    }
    pub(in crate::session) fn expected_version(&self) -> u64 {
        self.expected_version
    }
    pub(in crate::session) fn telegram_bot_id(&self) -> &Option<String> {
        &self.telegram_bot_id
    }
    pub(in crate::session) fn communication(
        &self,
    ) -> &Option<crate::session::session::SessionCommunication> {
        &self.communication
    }
    pub(in crate::session) fn start_fresh_on_restore(&self) -> bool {
        self.start_fresh_on_restore
    }
}

impl super::seal::Sealed for FinalizedOwnedCarryCapability {}

impl super::authority::FinalizedOwnedCarry for FinalizedOwnedCarryCapability {
    fn bound_operation(&self) -> bool {
        FinalizedOwnedCarryCapability::bound_operation(self)
    }
    fn session_id(&self) -> Uuid {
        FinalizedOwnedCarryCapability::session_id(self)
    }
    fn token(&self) -> Uuid {
        FinalizedOwnedCarryCapability::token(self)
    }
    fn expected_version(&self) -> u64 {
        FinalizedOwnedCarryCapability::expected_version(self)
    }
    fn telegram_bot_id(&self) -> &Option<String> {
        FinalizedOwnedCarryCapability::telegram_bot_id(self)
    }
    fn communication(&self) -> &Option<crate::session::session::SessionCommunication> {
        FinalizedOwnedCarryCapability::communication(self)
    }
    fn start_fresh_on_restore(&self) -> bool {
        FinalizedOwnedCarryCapability::start_fresh_on_restore(self)
    }
}
