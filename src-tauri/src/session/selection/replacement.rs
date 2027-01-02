//! Data-only owner records for owned session replacements and lifecycle entries.
//!
//! Owns `ReplacementOwner` with its `ReplacementState` and `ReplacementProgress`, the
//! retained `OwnedReplacementWork` source data, per-slot `LifecycleEffectGuard`s and
//! `SourceExecutorGuard`, lifecycle leases and job requests, and the
//! `RetainedReplacements` root the coordinator keeps them in.
//! It stores no app, backend, task or future and runs no lifecycle work itself;
//! execution lives in the continuation and worker modules.

mod entry;
pub(super) use entry::EntryClaim;
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::session::manager::{CommitResult, PendingCreateBinding};
use crate::session::session::{SessionCommunication, SessionInfo};
use crate::session::warnings::SessionWarning;

use super::admission::COORDINATOR_ADMISSION_CAPACITY;
use super::payload::{TrustedCreateIntent, TrustedRestartIntent};
#[cfg(test)]
use super::SelectionPortTestTrace;

/// Non-Clone native sidecar, erased without retaining an executor or application handle.
pub(crate) struct LifecycleLease {
    #[cfg(test)]
    port_test_trace: Option<SelectionPortTestTrace>,
    payload: Box<dyn Any + Send + Sync>,
    release_receipt: Arc<AtomicU8>,
}

impl fmt::Debug for LifecycleLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LifecycleLease").finish_non_exhaustive()
    }
}

impl LifecycleLease {
    #[cfg(test)]
    pub(crate) fn port_test_attach_trace(&mut self, trace: SelectionPortTestTrace) {
        self.port_test_trace = Some(trace);
    }
    #[cfg(test)]
    pub(crate) fn port_test_trace(&self) -> Option<SelectionPortTestTrace> {
        self.port_test_trace.clone()
    }

    pub(crate) fn new(payload: Box<dyn Any + Send + Sync>, release_receipt: Arc<AtomicU8>) -> Self {
        Self {
            payload,
            release_receipt,
            #[cfg(test)]
            port_test_trace: None,
        }
    }

    pub(crate) fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.payload.downcast_ref()
    }

    pub(crate) fn downcast_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.payload.downcast_mut()
    }

    pub(crate) fn release(self) -> bool {
        let Self {
            payload,
            release_receipt,
            ..
        } = self;
        drop(payload);
        release_receipt.load(Ordering::Acquire) == 1
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RestartJobRequest {
    pub session_id: Uuid,
    pub agent_id: Option<String>,
    pub requested_profile: Option<String>,
    pub skip_auto_resume: Option<bool>,
    pub activate_after: bool,
    pub intent: TrustedRestartIntent,
    pub communication_override: Option<SessionCommunication>,
    /// §1295 5.1b — creation-gate enforcement for the restart replacement.
    /// Root-agent and archived-root cwds are exempt by the gate itself, so
    /// callers pass the build default; the mailbox wake-restart passes
    /// `Enforce` explicitly (§1295 6.6 / mailbox.rs:9796).
    pub enforcement: crate::config::sessions_persistence::CreationGateEnforcement,
}

#[derive(Debug, Clone)]
pub(crate) struct RootJobRequest {
    pub requested_agent_id: Option<String>,
    pub requested_profile: Option<String>,
    pub skip_auto_resume_for_new_session: bool,
    pub intent: TrustedCreateIntent,
    pub select_after: bool,
}

#[derive(Debug, Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "C20 retains complete owned recovery work; preserve both variants and separate deep \
        copies"
)]
pub(crate) enum OwnedReplacementWork {
    OrdinaryOwned {
        message_id: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        body: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        payload: serde_json::Value,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        recipient: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        request: serde_json::Value,
    },
    PtyDurableReference {
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        version: u32,
        injection_id: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        op_id: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        sender: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        target: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        source_plane: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        payload_sha256: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        payload_bytes: u64,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        issued_at: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        expires_at: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        queued_at: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        lease_owner: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        attempt: i64,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        authority_session_id: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        authority_client_id: Option<String>,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        authority_client_generation: Option<String>,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        sender_identity_fingerprint: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        target_identity_fingerprint: String,
        #[expect(
            dead_code,
            reason = "C20 requires complete inert retained source data; this field grants no \
                replay authority"
        )]
        requested_agent_id: Option<String>,
    },
}

#[derive(Clone)]
pub(crate) struct ResolvedReplacement {
    pub(crate) target: String,
    pub(crate) directory: std::path::PathBuf,
    pub(crate) previous: crate::session::session::Session,
    pub(crate) carrier: crate::config::sessions_persistence::PublishedCarrier,
    pub(crate) requested_agent_id: Option<String>,
    #[expect(
        dead_code,
        reason = "C20 requires complete inert retained source data; this field grants no replay \
            authority"
    )]
    pub(crate) requested_profile: Option<String>,
    pub(crate) shell: String,
    pub(crate) shell_args: Vec<String>,
    pub(crate) launch_recipe: serde_json::Value,
    pub(crate) cwd: String,
    pub(crate) backend: crate::pty::backend::SessionBackendKind,
    pub(crate) work: OwnedReplacementWork,
    pub(crate) cwd_identity: crate::session::manager::CarrierPhysicalIdentity,
    pub(crate) replica_identity: Option<crate::session::manager::CarrierPhysicalIdentity>,
}

impl fmt::Debug for ResolvedReplacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedReplacement")
            .field("target", &self.target)
            .field("previous", &self.previous.id)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(super) struct OwnedLaunchReceipt {
    pub(super) operation: Uuid,
    pub(super) preparing_nonce: Uuid,
    pub(super) binding: PendingCreateBinding,
    pub(super) token: Uuid,
    pub(super) generation: u64,
    pub(super) backend: crate::pty::backend::SessionBackendKind,
    pub(super) info: SessionInfo,
    pub(super) cwd_identity: crate::session::manager::CarrierPhysicalIdentity,
    pub(super) replica_identity: Option<crate::session::manager::CarrierPhysicalIdentity>,
}

pub(super) struct InitialFinalizationReceipt {
    pub(super) operation: Uuid,
    pub(super) preparing_nonce: Uuid,
    pub(super) binding: PendingCreateBinding,
    pub(super) token: Uuid,
    pub(super) carrier_version: u64,
    pub(super) launch_generation: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplacementCleanupAuthority {
    Executor(Uuid),
    Claimed(Uuid),
    Disarmed,
    Unknown,
}

pub(super) struct ReplacementProgress {
    pub(super) source_executor: SourceExecutorObservation,
    pub(super) current_previous: crate::session::session::Session,
    pub(super) launch_start_fresh: Option<bool>,
    pub(super) previous_carrier: crate::config::sessions_persistence::PublishedCarrier,
    pub(super) binding: PendingCreateBinding,
    pub(super) preparing_nonce: Uuid,
    pub(super) committed: Option<CommitResult>,
    pub(super) warnings: Vec<SessionWarning>,
    pub(super) activity_completed: bool,
    pub(super) initial_b: Option<InitialFinalizationReceipt>,
    pub(super) launch: Option<OwnedLaunchReceipt>,
    pub(super) current_checkpoint: Option<crate::config::sessions_persistence::PublishedCarrier>,
    /// Keeps B's publication protection alive (`PublishedCarrier` owns its lifetime)
    /// until `current_checkpoint` holds a confirmed carrier. Never drop it earlier.
    pub(super) pending_carrier: Option<crate::config::sessions_persistence::PublishedCarrier>,
    pub(super) retirement_result: Option<CommitResult>,
    pub(super) retirement_cleanup_completed: bool,
    pub(super) preparing_released: bool,
    pub(super) rollback_completed: bool,
    pub(super) create_reservation: Option<crate::pty::manager::CreateOwnerReservation>,
    pub(super) work_reservation: Option<crate::pty::manager::WorkDeliveryReservation>,
    pub(super) tracker: Option<crate::pty::manager::ResponseCloseState>,
    #[expect(
        dead_code,
        reason = "C20 requires complete inert retained source data; this field grants no replay \
            authority"
    )]
    pub(super) accepted_work: OwnedReplacementWork,
    pub(super) cleanup: ReplacementCleanupAuthority,
    pub(super) retired: bool,
    pub(super) work_transferred: bool,
    pub(super) reservations_released: bool,
    pub(super) source_stop: Option<OwnedSourceStop>,
    pub(super) context_prerequisite: Option<OwnedEffectState>,
}

impl ReplacementProgress {
    pub(super) fn is_settled_for_transfer(&self) -> bool {
        self.work_transferred
            && self.preparing_released
            && self.reservations_released
            && self.retired
            && self.retirement_cleanup_completed
            && self.activity_completed
    }

    pub(super) fn is_commit_preparing_released(&self) -> bool {
        self.preparing_released && self.retired && self.retirement_cleanup_completed
    }

    #[cfg(test)]
    pub(super) fn is_preparing_released(&self) -> bool {
        self.preparing_released
    }

    #[cfg(test)]
    pub(super) fn is_rollback_completed(&self) -> bool {
        self.rollback_completed
    }

    #[cfg(test)]
    pub(super) fn is_work_transferred(&self) -> bool {
        self.work_transferred
    }

    #[cfg(test)]
    pub(super) fn set_preparing_released_for_fixture(&mut self) {
        self.preparing_released = true;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceExecutorObservation {
    NotStarted,
    Active,
    Stopped,
    Returned { failed: bool },
}

/// Lexical observation of the accepted producer, never of its outer waiter.
/// This handle is transient; the retained owner stores only the observation.
pub(crate) struct SourceExecutorGuard {
    pub(super) bound: Option<(Arc<ReplacementOwner>, Uuid)>,
    pub(super) returned: bool,
}

impl SourceExecutorGuard {
    pub(crate) fn unbound() -> Self {
        Self {
            bound: None,
            returned: false,
        }
    }

    pub(crate) fn returned(&mut self, failed: bool) {
        let Some((owner, nonce)) = &self.bound else {
            return;
        };
        let Ok(mut state) = owner.state.lock() else {
            return;
        };
        if state.executor_nonce != *nonce {
            return;
        }
        let Some(progress) = state.replacement.as_mut() else {
            return;
        };
        if progress.source_executor == SourceExecutorObservation::Active {
            progress.source_executor = SourceExecutorObservation::Returned { failed };
            self.returned = true;
        }
    }
}

impl Drop for SourceExecutorGuard {
    fn drop(&mut self) {
        if self.returned {
            return;
        }
        let Some((owner, nonce)) = &self.bound else {
            return;
        };
        if let Ok(mut state) = owner.state.lock() {
            if state.executor_nonce == *nonce {
                if let Some(progress) = state.replacement.as_mut() {
                    if progress.source_executor == SourceExecutorObservation::Active {
                        progress.source_executor = SourceExecutorObservation::Stopped;
                    }
                }
            }
        }
    }
}

pub(super) enum PendingCleanupEvidence<'a> {
    WakeRetainedBeforeSpawn(&'a str),
    ActualSetupFailure(&'a str),
    ObservedSourceStoppedOrReturnedFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnedSourceStop {
    Terminal,
    AuthorityChanged,
    StoreTransient,
    Expired,
    LeaseLost,
}

pub(crate) type OwnedSourceValidation = Arc<
    dyn Fn() -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<(), OwnedSourceStop>> + Send>,
        > + Send
        + Sync,
>;

pub(crate) struct PreparedOwnedReplacement {
    pub(super) owner: Arc<ReplacementOwner>,
    pub(super) executor_nonce: Uuid,
}

impl PreparedOwnedReplacement {
    pub(crate) fn matches_launch(
        &self,
        shell: &str,
        args: &[String],
        cwd: &str,
        agent: &Option<String>,
        recipe: &serde_json::Value,
    ) -> bool {
        matches!(&self.owner.descriptor, OwnedReplacementDescriptor::Replacement(descriptor)
            if descriptor.shell == shell && descriptor.shell_args == args
                && descriptor.cwd == cwd && descriptor.requested_agent_id == *agent
                && descriptor.launch_recipe == *recipe
                && descriptor.backend == crate::pty::backend::SessionBackendKind::LocalProcess)
    }
}

#[derive(Debug, Clone)]
pub(super) enum OwnedReplacementDescriptor {
    Replacement(Box<ResolvedReplacement>),
    EntryRestart(RestartJobRequest),
    EntryRoot(RootJobRequest),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum ReplacementStage {
    Admitted = 1,
    PendingCreate,
    FinalizedCarry,
    FinalizedPreRename,
    FinalizedPendingReadback,
    FinalizedRetire,
    FinalizedRecheckpoint,
    FinalizedPublish,
    Completed,
    RolledBack,
    EntryWaiting,
    Queued,
    Executing,
    Returned,
    Ambiguous,
    EntryTerminal,
}

impl ReplacementStage {
    /// The two verified ends of a replacement; entry owners never reach them.
    pub(super) fn is_replacement_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::RolledBack)
    }
}

#[derive(Clone, Copy)]
pub(super) enum EntryTerminalDisposition {
    Success,
    Failure,
    RolledBack,
}

pub(super) struct EntryReleaseReceipt {
    pub(super) operation: Uuid,
    pub(super) executor_nonce: Uuid,
    pub(super) envelope_never_sent: bool,
    pub(super) worker_returned_and_sidecar_released: bool,
    pub(super) reached_effects: [Option<Uuid>; 11],
    pub(super) prerequisite_attempt: Option<Uuid>,
    pub(super) binding: Option<(PendingCreateBinding, EntryCreateStage)>,
    pub(super) reader_demand: Option<EntryReaderDemandReceipt>,
}

pub(super) struct EntryTerminal {
    pub(super) disposition: EntryTerminalDisposition,
    pub(super) actual_result: Result<SessionInfo, String>,
    pub(super) release_receipt: EntryReleaseReceipt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LifecycleEffectSlot {
    RootDirectory,
    ContextPreparation,
    ConfigSeed,
    BackendSpawn,
    Carry,
    CarrierRename,
    Readback,
    Retirement,
    PendingRollback,
    Publication,
    WorkTransfer,
}

#[derive(Clone)]
pub(super) enum OwnedEffectState {
    NotStarted,
    Running(Uuid),
    Completed {
        attempt: Uuid,
        outcome: Result<Option<String>, String>,
    },
    Ambiguous(Uuid),
}

pub(crate) struct LifecycleEffectGuard {
    pub(super) owner: Arc<ReplacementOwner>,
    pub(super) slot: LifecycleEffectSlot,
    pub(super) attempt: Uuid,
    pub(super) completed: bool,
}

impl LifecycleEffectGuard {
    /// The caller observed that this particular effect was not reached.
    pub(super) fn skip(mut self) {
        if let Ok(mut state) = self.owner.state.lock() {
            let effect = &mut state.effects[self.slot as usize];
            if matches!(effect, OwnedEffectState::Running(attempt) if *attempt == self.attempt) {
                *effect = OwnedEffectState::NotStarted;
                self.completed = true;
            }
        }
    }
    pub(crate) fn complete(mut self, outcome: Result<Option<String>, String>) {
        if let Ok(mut state) = self.owner.state.lock() {
            let effect = &mut state.effects[self.slot as usize];
            if matches!(effect, OwnedEffectState::Running(attempt) if *attempt == self.attempt) {
                *effect = OwnedEffectState::Completed {
                    attempt: self.attempt,
                    outcome,
                };
                self.completed = true;
            }
        }
    }
}

impl Drop for LifecycleEffectGuard {
    fn drop(&mut self) {
        if !self.completed {
            if let Ok(mut state) = self.owner.state.lock() {
                if matches!(state.effects[self.slot as usize],
                    OwnedEffectState::Running(attempt) if attempt == self.attempt)
                {
                    state.effects[self.slot as usize] = OwnedEffectState::Ambiguous(self.attempt);
                    if let Some(progress) = state.replacement.as_mut() {
                        progress.cleanup = ReplacementCleanupAuthority::Unknown;
                    }
                    self.owner
                        .transition(&mut state, ReplacementStage::Ambiguous);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryCreateStage {
    Reserved,
    Pending,
    Finalized,
    CleanupClaimed(Uuid),
    RolledBack,
    Unknown,
}

pub(super) struct EntryCreateBinding {
    pub(super) binding: PendingCreateBinding,
    pub(super) stage: EntryCreateStage,
    pub(super) preparation_receipt: Option<OwnedEffectState>,
    pub(super) reader_demand: Option<EntryReaderDemandReceipt>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryReaderDemandReceipt {
    LegacyTaskAccepted,
    Returned,
}

pub(super) struct ReplacementState {
    pub(super) replacement: Option<ReplacementProgress>,
    pub(super) effects: [OwnedEffectState; 11],
    pub(super) entry_terminal: Option<EntryTerminal>,
    pub(super) stage: ReplacementStage,
    pub(super) executor_nonce: Uuid,
    pub(super) completion: Option<Result<SessionInfo, String>>,
    pub(super) publication_observed: bool,
    pub(super) envelope_released: bool,
    pub(super) claim: EntryClaim,
    pub(super) pre_teardown_failure: bool,
    pub(super) reuse_live_result: Option<Result<SessionInfo, String>>,
    pub(super) body_result: Option<Result<SessionInfo, String>>,
    pub(super) entry_create: Option<EntryCreateBinding>,
    pub(super) retained_reason: Option<String>,
}

impl ReplacementState {
    pub(super) fn effects_are_terminal(&self) -> bool {
        self.effects.iter().all(|effect| {
            matches!(
                effect,
                OwnedEffectState::NotStarted | OwnedEffectState::Completed { .. }
            )
        })
    }

    #[cfg(test)]
    pub(super) fn replacement_terminal_is_verified(&self) -> bool {
        self.replacement_proof().is_ok()
    }

    pub(super) fn replacement_proof(&self) -> Result<(), &'static str> {
        self.publication_proof()?;
        if !self.effects_are_terminal() {
            return Err("effect-nonterminal");
        }
        let p = self.replacement.as_ref().ok_or("progress-missing")?;
        if !self.stage.is_replacement_terminal() {
            return Err("terminal-unverified");
        }
        if !p.work_transferred {
            return Err("work-not-transferred");
        }
        if !p.reservations_released {
            return Err("reservations-held");
        }
        if !p.preparing_released {
            return Err("preparing-held");
        }
        if p.create_reservation.is_some() {
            return Err("create-reservation-held");
        }
        if p.work_reservation.is_some() {
            return Err("work-reservation-held");
        }
        if !matches!(
            p.context_prerequisite,
            None | Some(OwnedEffectState::Completed { .. })
        ) {
            return Err("context-prerequisite");
        }
        match self.stage {
            ReplacementStage::Completed if !p.retired => Err("not-retired"),
            ReplacementStage::Completed if !p.retirement_cleanup_completed => {
                Err("retirement-cleanup")
            }
            ReplacementStage::RolledBack if !p.rollback_completed => Err("rollback-incomplete"),
            ReplacementStage::RolledBack if p.committed.is_some() => Err("committed-present"),
            ReplacementStage::RolledBack if !matches!(self.completion, Some(Err(_))) => {
                Err("rollback-error-missing")
            }
            ReplacementStage::Completed | ReplacementStage::RolledBack => Ok(()),
            _ => Err("replacement-stage"),
        }
    }

    fn publication_proof(&self) -> Result<(), &'static str> {
        if !self.publication_observed {
            return Err("publication-unobserved");
        }
        if !self.envelope_released {
            return Err("envelope-held");
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn entry_terminal_is_verified(&self, operation: Uuid) -> bool {
        self.entry_proof(operation).is_ok()
    }

    pub(super) fn entry_proof(&self, operation: Uuid) -> Result<(), &'static str> {
        if self.stage != ReplacementStage::EntryTerminal {
            return Err("entry-stage");
        }
        self.publication_proof()?;
        if !self.claim.is_released() {
            return Err("claim-held");
        }
        let terminal = self
            .entry_terminal
            .as_ref()
            .ok_or("entry-terminal-missing")?;
        if !matches!(
            (&terminal.disposition, &terminal.actual_result),
            (EntryTerminalDisposition::Success, Ok(_))
                | (
                    EntryTerminalDisposition::Failure | EntryTerminalDisposition::RolledBack,
                    Err(_)
                )
        ) {
            return Err("disposition-result");
        }
        let r = &terminal.release_receipt;
        if r.operation != operation {
            return Err("operation-mismatch");
        }
        if self.prerequisite_attempt().ok() != Some(r.prerequisite_attempt) {
            return Err("attempt-mismatch");
        }
        let create = self.entry_create.as_ref();
        if create.map(|c| (c.binding, c.stage)) != r.binding {
            return Err("binding-mismatch");
        }
        if create.and_then(|c| c.reader_demand) != r.reader_demand {
            return Err("demand-mismatch");
        }
        if r.executor_nonce != self.executor_nonce {
            return Err("nonce-mismatch");
        }
        if !r.envelope_never_sent && !r.worker_returned_and_sidecar_released {
            return Err("delivery-sidecar");
        }
        for (index, effect) in self.effects.iter().enumerate() {
            let expected = match effect {
                OwnedEffectState::NotStarted => None,
                OwnedEffectState::Completed { attempt, .. } => Some(*attempt),
                _ => return Err("effect-nonterminal"),
            };
            if r.reached_effects[index] != expected {
                return Err("effect-receipt");
            }
        }
        Ok(())
    }

    pub(super) fn prerequisite_attempt(&self) -> Result<Option<Uuid>, ()> {
        match self
            .entry_create
            .as_ref()
            .and_then(|create| create.preparation_receipt.as_ref())
        {
            None => Ok(None),
            Some(OwnedEffectState::Completed { attempt, .. }) => Ok(Some(*attempt)),
            _ => Err(()),
        }
    }
    /// Actual body return plus terminal binding/effects; an Err by itself is
    /// never a pending rollback or finalized-row cleanup certificate.
    pub(super) fn entry_body_terminal(&self, actual: &Result<SessionInfo, String>) -> bool {
        let result_matches = match (self.body_result.as_ref(), actual) {
            (Some(Ok(recorded)), Ok(actual)) => serde_json::to_value(recorded)
                .ok()
                .zip(serde_json::to_value(actual).ok())
                .is_some_and(|(a, b)| a == b),
            (Some(Err(recorded)), Err(actual)) => recorded == actual,
            _ => false,
        };
        if !result_matches {
            return false;
        }
        let published = matches!(
            &self.effects[LifecycleEffectSlot::Publication as usize],
            OwnedEffectState::Completed { .. }
        );
        match (
            actual,
            self.entry_create.as_ref().map(|create| create.stage),
        ) {
            (Ok(info), Some(EntryCreateStage::Finalized)) => {
                published
                    && self.entry_create.as_ref().is_some_and(|create| {
                        create.reader_demand.is_some()
                            && info.id == create.binding.session_id().to_string()
                    })
            }
            (Err(_), Some(EntryCreateStage::RolledBack | EntryCreateStage::Reserved)) => true,
            (Err(_), Some(EntryCreateStage::Finalized)) => published,
            (Err(_), None) => {
                self.pre_teardown_failure
                    || published
                    || matches!(&self.effects[LifecycleEffectSlot::Retirement as usize],
                        OwnedEffectState::Completed { outcome: Err(error), .. }
                            if error.starts_with("old_lost=false:"))
                    || matches!(&self.effects[LifecycleEffectSlot::Retirement as usize],
                        OwnedEffectState::Completed { outcome: Ok(Some(outcome)), .. }
                            if outcome == "old_lost=false")
            }
            _ => false,
        }
    }
}

pub(super) struct ReplacementOwner {
    pub(super) started_at: std::time::Instant,
    pub(super) root_destination: std::sync::OnceLock<Uuid>,
    pub(super) binding_session: std::sync::OnceLock<Uuid>,
    pub(super) transition_pair: std::sync::atomic::AtomicU16,
    pub(super) changed: Notify,
    pub(super) operation: Uuid,
    pub(super) descriptor: OwnedReplacementDescriptor,
    pub(super) state: Mutex<ReplacementState>,
}

impl fmt::Debug for ReplacementOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplacementOwner")
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}

/// Non-Clone transient executor sidecar. No executor/guard/app backreference is
/// stored in the coordinator's data-only root.
#[derive(Debug)]
pub(super) struct OwnedLifecycleEntry {
    pub(super) owner: Arc<ReplacementOwner>,
    pub(super) executor_nonce: Uuid,
    pub(super) authority: Option<LifecycleLease>,
}

impl OwnedLifecycleEntry {
    pub(super) fn observe_authority_interruption(&self) {
        if let Ok(mut state) = self.owner.state.lock() {
            if state.executor_nonce == self.executor_nonce {
                self.owner
                    .transition(&mut state, ReplacementStage::Ambiguous);
                state.retained_reason = Some("lifecycle authority changed before teardown".into());
            }
        }
    }

    pub(super) fn observe_return(&self, result: &Result<SessionInfo, String>) {
        if let Ok(mut state) = self.owner.state.lock() {
            if state.executor_nonce == self.executor_nonce
                && state.stage == ReplacementStage::Executing
            {
                self.owner
                    .transition(&mut state, ReplacementStage::Returned);
                state.body_result = Some(result.clone());
                state.completion = Some(result.clone());
            }
        }
    }
}

impl Drop for OwnedLifecycleEntry {
    fn drop(&mut self) {
        // Release real target guards and tracker claim BEFORE observing release.
        let released = self.authority.take().map(LifecycleLease::release);
        if let Ok(mut state) = self.owner.state.lock() {
            if state.executor_nonce == self.executor_nonce
                && state.stage == ReplacementStage::Returned
            {
                if let Some(released) = released {
                    state.claim.record_sidecar_release(released);
                }
            }
            if state.executor_nonce == self.executor_nonce
                && matches!(
                    state.stage,
                    ReplacementStage::Queued | ReplacementStage::Executing
                )
            {
                self.owner
                    .transition(&mut state, ReplacementStage::Ambiguous);
                state.retained_reason =
                    Some("lifecycle executor ended without observed settlement".into());
            }
        }
    }
}

// The existing coordinator owns the single retained-root state. Replacement
// entries join this same state; restore metadata is never a separate registry.
pub(super) struct RetainedReplacements {
    pub(super) restore_active: Arc<AtomicBool>,
    pub(super) restore_nonce: Option<Uuid>,
    pub(super) sealed: bool,
    pub(super) unavailable: bool,
    pub(super) entries: HashMap<Uuid, Arc<ReplacementOwner>>,
}

impl RetainedReplacements {
    pub(super) fn new() -> Self {
        Self::reserve(COORDINATOR_ADMISSION_CAPACITY)
    }

    pub(super) fn reserve(demand: usize) -> Self {
        let mut entries = HashMap::new();
        let unavailable = entries.try_reserve(demand).is_err();
        Self {
            restore_active: Arc::new(AtomicBool::new(true)),
            restore_nonce: None,
            sealed: false,
            unavailable,
            entries,
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum FixtureRootReservation {
    Normal65,
    RejectCapacity,
}

#[cfg(test)]
mod tests;
