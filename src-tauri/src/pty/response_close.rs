//! Response close state: runtime routes and admissions that decide which
//! publisher may close an agent response.
//! Runtime-only; it persists nothing and does not write to the PTY.

use crate::pty::backend_kind::SessionBackendKind;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::{Mutex, PoisonError, TryLockError};
use uuid::Uuid;

mod admission;
mod diagnostics;
pub(crate) mod helper_pattern;
mod returns;
mod routes;

const DIAG_TARGET: &str = "agentscommander_lib::response_close_diag";
pub(in crate::pty) const MAX_NOTIFIED_BLOCKERS: usize = 4096;

#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Linux proc evidence")
)]
#[derive(Clone)]
pub(crate) struct WorkQuery {
    pub(crate) token: Uuid,
    pub(crate) to: String,
    pub(crate) scope: Option<ServiceScope>,
}
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Linux proc evidence")
)]
#[derive(Clone)]
pub(crate) struct ServiceScope {
    pub(crate) project: String,
    pub(crate) team: String,
    pub(crate) agent: String,
    pub(crate) coding_agent: String,
    /// Enabled helper patterns of `coding_agent`, uncompiled.
    pub(crate) helper_patterns: Vec<String>,
}
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Linux proc evidence")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blocker {
    pub(crate) pid: u32,
    pub(crate) start: u64,
    pub(crate) label: &'static str,
}
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "Linux proc evidence")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DetachedWork {
    Clear,
    Busy { count: usize, first: Blocker },
    Unknown { reason: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkMark {
    pub(in crate::pty) session_id: Uuid,
    pub(in crate::pty) nonce: Uuid,
    pub(in crate::pty) work_epoch: u64,
    pub(in crate::pty) sequence: u64,
}

#[derive(Clone)]
pub(super) struct PendingReturnEntry {
    pub(in crate::pty) digest: String,
    pub(in crate::pty) sequence: u64,
    pub(in crate::pty) unpublished: usize,
    pub(in crate::pty) published: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReturnLeasePublish {
    WithContext,
    ContextFree,
    AlreadyPublished,
    Denied,
}

// Runtime-only authority. No persisted lease, filesystem, settings or transport callouts.
#[derive(Clone, Default)]
pub(crate) struct ResponseCloseState {
    pub(in crate::pty) inner: Arc<Mutex<ResponseCloseInner>>,
    #[cfg(test)]
    pub(in crate::pty) try_lock_would_block: Arc<AtomicBool>,
}

#[derive(Clone, Copy)]
pub(crate) enum ResponseClosePublisher {
    Manager = 1,
    Pty = 2,
    RawOutput = 4,
    Detector = 8,
    Menu = 16,
    Hold = 32,
}

const ALL_PUBLISHERS_MASK: u8 = ResponseClosePublisher::Manager as u8
    | ResponseClosePublisher::Pty as u8
    | ResponseClosePublisher::RawOutput as u8
    | ResponseClosePublisher::Detector as u8
    | ResponseClosePublisher::Menu as u8
    | ResponseClosePublisher::Hold as u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResponseCloseReadiness {
    Bootstrapping {
        publishers: u8,
        work_bootstrapped: bool,
    },
    Ready,
}

impl Default for ResponseCloseReadiness {
    fn default() -> Self {
        Self::Bootstrapping {
            publishers: 0,
            work_bootstrapped: false,
        }
    }
}

impl ResponseCloseReadiness {
    fn bind_publisher(&mut self, publisher: ResponseClosePublisher) {
        if let Self::Bootstrapping { publishers, .. } = self {
            *publishers |= publisher as u8;
        }
    }
    fn mark_work_bootstrapped(&mut self) {
        if let Self::Bootstrapping {
            work_bootstrapped, ..
        } = self
        {
            *work_bootstrapped = true;
        }
    }
    fn try_enable(&mut self) -> Result<(), ResponseCloseError> {
        match *self {
            Self::Ready => Ok(()),
            Self::Bootstrapping {
                publishers: ALL_PUBLISHERS_MASK,
                work_bootstrapped: true,
            } => {
                *self = Self::Ready;
                Ok(())
            }
            Self::Bootstrapping { .. } => Err(ResponseCloseError::Unavailable),
        }
    }
}

#[derive(Default)]
pub(super) struct ResponseCloseInner {
    diagnostic_poll_modulo: Option<u8>,
    readiness: ResponseCloseReadiness,
    pub(in crate::pty) enabled: bool,
    pub(in crate::pty) seconds: u32,
    pub(in crate::pty) settings_epoch: u64,
    pub(in crate::pty) failed: bool,
    pub(in crate::pty) routes: HashMap<Uuid, ResponseCloseRoute>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) work: HashMap<String, ResponseCloseWork>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) create_owners: HashMap<String, HashMap<Uuid, bool>>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) next_return_sequence: u64,
    pub(in crate::pty) unknown_spawns: usize,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) terminal_returns:
        HashMap<(ResponseRouteIdentity, ResponseRouteIdentity, String), String>,
}

#[derive(Default)]
pub(super) struct ResponseCloseWork {
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) provisional: usize,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) dispatch: usize,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) pending: HashMap<String, String>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) terminal: HashMap<String, String>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct ResponseRouteIdentity {
    pub target: String,
    pub session_id: Uuid,
    pub token: Uuid,
    pub generation: u64,
    pub carrier_version: u64,
    pub backend: SessionBackendKind,
}

#[derive(Clone)]
pub(super) struct ResponseClosePolicy {
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) nonce: Uuid,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) member: ResponseRouteIdentity,
    pub(in crate::pty) coordinator: ResponseRouteIdentity,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) work_epoch: u64,
    pub(in crate::pty) settings_epoch: u64,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) request_key: String,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) request_digest: String,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) opened_at: std::time::Instant,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) submitted: bool,
    pub(in crate::pty) registered_at: Option<std::time::Instant>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) success_at: Option<std::time::Instant>,
    pub(in crate::pty) success_sequence: u64,
    pub(in crate::pty) work_veto_sequence: u64,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) returns: HashMap<String, PendingReturnEntry>,
    pub(in crate::pty) selected: Option<Uuid>,
}

pub(super) struct ResponseCloseRoute {
    pub(in crate::pty) diagnostic_select: Option<(u64, u64, u8)>,
    pub(in crate::pty) generation: u64,
    pub(in crate::pty) facts: Option<ResponseRouteIdentity>,
    pub(in crate::pty) eligible: bool,
    pub(in crate::pty) manager_token: Option<Uuid>,
    pub(in crate::pty) manager_version: u64,
    pub(in crate::pty) manager_working: Option<bool>,
    pub(in crate::pty) detector_working: Option<bool>,
    pub(in crate::pty) menu_blocked: Option<bool>,
    pub(in crate::pty) hold_until: Option<std::time::Instant>,
    pub(in crate::pty) hold_known: bool,
    pub(in crate::pty) hold_window: Option<std::time::Duration>,
    pub(in crate::pty) held: std::collections::HashSet<String>,
    pub(in crate::pty) writers: usize,
    pub(in crate::pty) work_epoch: u64,
    pub(in crate::pty) activity_version: u64,
    pub(in crate::pty) last_change: std::time::Instant,
    pub(in crate::pty) policy: Option<ResponseClosePolicy>,
    pub(in crate::pty) closing: Option<Uuid>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) closing_target: Option<String>,
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) committed_binding: Option<ResponseCloseCommittedBinding>,
    pub(in crate::pty) notified: HashSet<(u32, u64)>,
    pub(in crate::pty) notified_overflow: bool,
}

impl ResponseCloseRoute {
    pub(in crate::pty) fn diagnostic_policy_loss(&self, outcome: &'static str, site: u32) {
        if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
            if let Some(policy) = &self.policy {
                log::debug!(
                    target: DIAG_TARGET,
                    "response_close_diag id=unknown stage=policy_loss outcome={} site={} \
                     member={} coordinator={} route_generation={} tracker_mirror_version={} \
                     external_after_version=unknown work_epoch={} activity_version={}",
                    outcome,
                    site,
                    policy.member.session_id,
                    policy.coordinator.session_id,
                    self.generation,
                    self.manager_version,
                    self.work_epoch,
                    self.activity_version
                );
            }
        }
    }

    #[track_caller]
    pub(in crate::pty) fn touch(&mut self, now: std::time::Instant) -> bool {
        self.last_change = self.last_change.max(now);
        if let Some(policy) = &mut self.policy {
            policy.selected = None;
        }
        if let Some(next) = self.activity_version.checked_add(1) {
            self.activity_version = next;
            true
        } else {
            if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                self.diagnostic_policy_loss(
                    "activity_overflow",
                    std::panic::Location::caller().line(),
                );
            }
            self.policy = None;
            false
        }
    }
    #[track_caller]
    pub(in crate::pty) fn invalidate(&mut self, now: std::time::Instant) -> bool {
        let diagnostic_before = if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
            self.policy.as_ref().map(|policy| {
                (
                    policy.member.session_id,
                    policy.coordinator.session_id,
                    self.work_epoch,
                )
            })
        } else {
            None
        };
        if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
            self.diagnostic_policy_loss("invalidate", std::panic::Location::caller().line());
        }
        self.policy = None;
        if let Some(next) = self.work_epoch.checked_add(1) {
            self.work_epoch = next;
            if let Some((member, coordinator, before)) = diagnostic_before {
                log::debug!(
                    target: DIAG_TARGET,
                    "response_close_diag id=unknown outcome=observed stage=invalidate member={} \
                     coordinator={} before_work_epoch={} after_work_epoch={} \
                     external_after_version=unknown site={}",
                    member,
                    coordinator,
                    before,
                    self.work_epoch,
                    std::panic::Location::caller().line()
                );
            }
            self.touch(now)
        } else {
            false
        }
    }

    pub(in crate::pty) fn veto_commit_work(
        &mut self,
        session_id: Uuid,
        work: DetachedWork,
        validated_busy: &mut Option<DetachedWork>,
    ) -> bool {
        let Some(policy) = self.policy.as_mut() else {
            return true;
        };
        let (outcome, reason) = match work {
            DetachedWork::Busy { first, .. } => {
                *validated_busy = None;
                let key = (first.pid, first.start);
                if !self.notified.contains(&key) {
                    if self.notified.len() < MAX_NOTIFIED_BLOCKERS {
                        self.notified.insert(key);
                        *validated_busy = Some(work);
                    } else if !self.notified_overflow {
                        self.notified_overflow = true;
                        *validated_busy = Some(DetachedWork::Unknown {
                            reason: "notice_cap",
                        });
                    }
                }
                ("busy", None)
            }
            DetachedWork::Unknown { reason } => ("unknown", Some(reason)),
            DetachedWork::Clear => {
                self.notified.clear();
                self.notified_overflow = false;
                if policy.work_veto_sequence > 0
                    && policy.success_sequence <= policy.work_veto_sequence
                {
                    ("historical", None)
                } else {
                    return false;
                }
            }
        };
        policy.success_at = None;
        policy.selected = None;
        if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
            log::debug!(
                target: DIAG_TARGET,
                "response_close_diag id=unknown site={} stage=work_veto source=commit \
                 outcome={} reason={} member={} veto_seq={} success_seq={}",
                line!(),
                outcome,
                reason.unwrap_or("none"),
                session_id,
                policy.work_veto_sequence,
                policy.success_sequence
            );
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResponseCloseError {
    ClosingDeferred,
    Unknown,
    // Dormant until P05 integration; remove with real callers.
    Conflict,
    Unavailable,
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct WorkAdmission {
    pub(in crate::pty) state: ResponseCloseState,
    pub(in crate::pty) target: String,
    pub(in crate::pty) key: String,
    pub(in crate::pty) active: bool,
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct WorkDeliveryReservation {
    pub(in crate::pty) state: ResponseCloseState,
    pub(in crate::pty) target: String,
}

pub(crate) struct WriterAdmission {
    pub(in crate::pty) counted: bool,
    pub(in crate::pty) state: ResponseCloseState,
    pub(in crate::pty) session_id: Uuid,
    pub(in crate::pty) generation: u64,
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct CreateOwnerReservation {
    pub(in crate::pty) state: ResponseCloseState,
    pub(in crate::pty) target: String,
    pub(in crate::pty) nonce: Uuid,
    #[allow(dead_code, reason = "read only by tests until P05 (#3550)")]
    pub(in crate::pty) classification: CreateClassification,
}

/// P05 supplies current ALL-scopes classification under the publication permit.
/// A reservation records ownership; it does not prove protection or identity.
#[derive(Clone)]
// Dormant until P05 integration; remove with real callers.
pub(crate) enum CreateClassification {
    Foreign {
        #[allow(dead_code, reason = "dormant until P05 reads it (#3550)")]
        publication_epoch: u64,
    },
    Protected {
        identity: ResponseRouteIdentity,
        #[allow(dead_code, reason = "dormant until P05 reads it (#3550)")]
        publication_epoch: u64,
    },
    Preparing {
        owner_nonce: Uuid,
        identity: ResponseRouteIdentity,
        #[allow(dead_code, reason = "dormant until P05 reads it (#3550)")]
        publication_epoch: u64,
    },
    #[allow(dead_code, reason = "built only by tests (#3550)")]
    Unknown,
}

impl CreateOwnerReservation {
    #[cfg(test)]
    pub(crate) fn classification(&self) -> &CreateClassification {
        &self.classification
    }
}

// Dormant until P05 integration; remove with real callers.
pub(crate) enum CreateAdmission {
    Reserved(CreateOwnerReservation),
    ClosingDeferred,
    WaitingIdentity,
}

#[derive(Clone)]
// Dormant until P05 integration; remove with real callers.
pub(crate) struct ResponseDeliveryContext {
    pub(in crate::pty) session_id: Uuid,
    pub(in crate::pty) nonce: Uuid,
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct ResponseDeliveryProof {
    pub context: ResponseDeliveryContext,
    pub member: ResponseRouteIdentity,
    pub coordinator: ResponseRouteIdentity,
    pub published_carrier_version: u64,
}

#[derive(Clone)]
// Dormant until P05 integration; remove with real callers.
pub(crate) struct ReturnObservationContext {
    pub(in crate::pty) settings_epoch: u64,
    pub(in crate::pty) sequence: u64,
    pub(in crate::pty) session_id: Uuid,
    pub(in crate::pty) nonce: Uuid,
    pub(in crate::pty) key: String,
    pub(in crate::pty) digest: String,
    pub(in crate::pty) member: ResponseRouteIdentity,
    pub(in crate::pty) coordinator: ResponseRouteIdentity,
    pub(in crate::pty) work_epoch: u64,
}

impl ReturnObservationContext {
    pub(crate) fn work_mark(&self) -> WorkMark {
        WorkMark {
            session_id: self.session_id,
            nonce: self.nonce,
            work_epoch: self.work_epoch,
            sequence: self.sequence,
        }
    }
}

pub(crate) struct PendingReturnLease {
    pub(in crate::pty) state: ResponseCloseState,
    pub(in crate::pty) context: ReturnObservationContext,
    pub(in crate::pty) published: Arc<AtomicBool>,
    pub(in crate::pty) armed: bool,
}

impl PendingReturnLease {
    pub(crate) fn work_mark(&self) -> WorkMark {
        self.context.work_mark()
    }

    pub(crate) fn context(&self) -> &ReturnObservationContext {
        &self.context
    }
}

impl Drop for PendingReturnLease {
    fn drop(&mut self) {
        if !self.armed || self.published.load(Ordering::Acquire) {
            return;
        }
        let _ = self.state.with_inner(|inner| {
            if self.published.load(Ordering::Acquire) {
                return;
            }
            let terminal_key = (
                self.context.member.clone(),
                self.context.coordinator.clone(),
                self.context.key.clone(),
            );
            if inner.terminal_returns.contains_key(&terminal_key) {
                return;
            }
            let Some(route) = inner.routes.get_mut(&self.context.session_id) else {
                return;
            };
            if route.closing.is_some() || route.work_epoch != self.context.work_epoch {
                return;
            }
            let Some(policy) = route.policy.as_mut() else {
                return;
            };
            if policy.nonce != self.context.nonce
                || policy.work_epoch != self.context.work_epoch
                || policy.member != self.context.member
                || policy.coordinator != self.context.coordinator
            {
                return;
            }
            let remove = match policy.returns.get_mut(&self.context.key) {
                Some(entry)
                    if entry.digest == self.context.digest
                        && entry.sequence == self.context.sequence =>
                {
                    if entry.published.load(Ordering::Acquire) {
                        return;
                    }
                    entry.unpublished = entry.unpublished.saturating_sub(1);
                    policy.work_veto_sequence =
                        policy.work_veto_sequence.max(self.context.sequence);
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag id=unknown site={} stage=work_veto \
                             source=admission_drop outcome=unknown member={} mark_seq={} \
                             veto_seq={} success_seq={}",
                            line!(),
                            self.context.session_id,
                            self.context.sequence,
                            policy.work_veto_sequence,
                            policy.success_sequence
                        );
                    }
                    entry.unpublished == 0
                }
                _ => return,
            };
            if remove {
                policy.returns.remove(&self.context.key);
            }
        });
    }
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct ReturnDeliveryProof {
    pub context: ReturnObservationContext,
}

#[derive(Clone)]
// Dormant until P05 integration; remove with real callers.
pub(crate) struct ResponseCloseTicket {
    pub(in crate::pty) session_id: Uuid,
    pub(in crate::pty) generation: u64,
    pub(in crate::pty) nonce: Uuid,
    pub(in crate::pty) selection_nonce: Uuid,
    pub(in crate::pty) work_epoch: u64,
    pub(in crate::pty) activity_version: u64,
    pub(in crate::pty) carrier_version: u64,
    pub(in crate::pty) settings_epoch: u64,
    pub(in crate::pty) member: ResponseRouteIdentity,
}

/// Incarnation is the exact UUID/token/generation tuple; backend kind and the
/// checked generation identify the frozen backend route. Version stays at commit.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ResponseCloseCommittedBinding {
    pub member: ResponseRouteIdentity,
    pub close_nonce: Uuid,
}

impl ResponseCloseTicket {
    pub(in crate::pty) fn route_identity(&self) -> (Uuid, u64, SessionBackendKind) {
        (self.session_id, self.generation, self.member.backend)
    }

    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn committed_binding(&self) -> ResponseCloseCommittedBinding {
        ResponseCloseCommittedBinding {
            member: self.member.clone(),
            close_nonce: self.selection_nonce,
        }
    }
}

/// These are owned facts from P05's latest guarded manager/Confirmed checkpoint
/// validation. P03 never performs I/O or imports its publication/effect types.
// Dormant until P05 integration; remove with real callers.
pub(crate) struct ResponseCloseCurrentSettlement {
    pub current_carrier_version: u64,
    pub confirmed_carrier_version: u64,
    pub checkpoint_nonce: Uuid,
    pub current_checkpoint_nonce: Uuid,
    pub publication_epoch: u64,
    pub current_publication_epoch: u64,
}

// Dormant until P05 integration; remove with real callers.
pub(crate) enum ResponseCloseSettlementOutcome {
    Dormant {
        exact_backend_absent: bool,
        all_effects_completed: bool,
        retained_exited_confirmed: bool,
        selection_settled: bool,
    },
    ReopenAfterKillFailure {
        terminal_kill_failure: bool,
        all_effects_terminal: bool,
        original_backend_alive: bool,
        original_manager_identity_intact: bool,
    },
}

// Dormant until P05 integration; remove with real callers.
pub(crate) struct ResponseCloseSettlementEvidence {
    pub committed_binding: ResponseCloseCommittedBinding,
    pub current_settlement: ResponseCloseCurrentSettlement,
    pub outcome: ResponseCloseSettlementOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Dormant until P05 integration; remove with real callers.
pub(crate) struct StaleOrInvalidSettlement;

impl ResponseCloseInner {
    pub(in crate::pty) fn step_diagnostic_poll(&mut self) -> bool {
        let emit = self.diagnostic_poll_modulo.is_none_or(|m| m == 9);
        self.diagnostic_poll_modulo = Some((self.diagnostic_poll_modulo.unwrap_or(0) + 1) % 10);
        emit
    }
    pub(in crate::pty) const fn is_ready(&self) -> bool {
        matches!(self.readiness, ResponseCloseReadiness::Ready)
    }
    pub(in crate::pty) const fn publishers(&self) -> u8 {
        match self.readiness {
            ResponseCloseReadiness::Bootstrapping { publishers, .. } => publishers,
            ResponseCloseReadiness::Ready => ALL_PUBLISHERS_MASK,
        }
    }
    pub(in crate::pty) const fn is_work_bootstrapped(&self) -> bool {
        match self.readiness {
            ResponseCloseReadiness::Bootstrapping {
                work_bootstrapped, ..
            } => work_bootstrapped,
            ResponseCloseReadiness::Ready => true,
        }
    }
    pub(in crate::pty) fn target_is_closing(&self, target: &str) -> bool {
        self.routes
            .values()
            .any(|route| route.closing.is_some() && route.closing_target.as_deref() == Some(target))
    }
}

impl ResponseCloseState {
    pub(crate) fn bind_publisher(&self, publisher: ResponseClosePublisher) {
        let _ = self.with_inner(|inner| inner.readiness.bind_publisher(publisher));
    }
    pub(crate) fn publishers_bound(&self) -> bool {
        self.with_inner(|inner| inner.publishers() == ALL_PUBLISHERS_MASK)
            .unwrap_or(false)
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn mark_work_bootstrapped(&self) {
        let _ = self.with_inner(|inner| inner.readiness.mark_work_bootstrapped());
    }
    pub(crate) fn try_enable_readiness(&self) -> Result<(), ResponseCloseError> {
        self.with_inner(|inner| inner.readiness.try_enable())?
    }
    pub(crate) fn fail_closed(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
            log::debug!(
                target: DIAG_TARGET,
                "response_close_diag outcome=observed stage=failed_transition \
                 operation=fail_closed site={} old_failed=false id=unknown",
                line!()
            );
        }
        inner.failed = true;
        for route in inner.routes.values_mut() {
            route.diagnostic_policy_loss("fail_closed", line!());
            route.policy = None;
        }
    }
    // Publish primitive row facts under the manager guard, preserving the P03 API.
    #[allow(
        clippy::too_many_arguments,
        reason = "manager row publish records each id, token, version and flag value"
    )]
    pub(crate) fn publish_manager_row(
        &self,
        id: Uuid,
        token: Uuid,
        generation: u64,
        version: u64,
        eligible: bool,
        working: bool,
        now: std::time::Instant,
    ) {
        let _ = self.with_inner(|inner| {
            let Some(route) = inner
                .routes
                .get_mut(&id)
                .filter(|r| r.generation == generation)
            else {
                return;
            };
            if route.manager_token != Some(token)
                || route.manager_version != version
                || route.eligible != eligible
            {
                if !route.invalidate(now) {
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag outcome=observed stage=failed_transition \
                             operation=publish_manager_row site={} old_failed=false id={}",
                            line!(),
                            id
                        );
                    }
                    inner.failed = true;
                }
                route.facts = None;
            } else if route.manager_working != Some(working) && !route.touch(now) {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag outcome=observed stage=failed_transition \
                         operation=publish_manager_row site={} old_failed=false id={}",
                        line!(),
                        id
                    );
                }
                inner.failed = true;
            }
            route.manager_token = Some(token);
            route.manager_version = version;
            route.manager_working = Some(working);
            route.eligible = eligible;
        });
    }
    pub(in crate::pty) fn uuid_closing(&self, id: Uuid) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .routes
            .get(&id)
            .is_some_and(|route| route.closing.is_some())
    }
    pub(in crate::pty) fn begin_unresolved_spawn(&self) {
        let _ = self.with_inner(|inner| {
            let Some(next) = inner.unknown_spawns.checked_add(1) else {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag outcome=observed stage=failed_transition \
                         operation=begin_unresolved_spawn site={} old_failed=false id=unknown",
                        line!()
                    );
                }
                inner.failed = true;
                return;
            };
            inner.unknown_spawns = next;
            for route in inner.routes.values_mut() {
                if !route.touch(std::time::Instant::now()) {
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag outcome=observed stage=failed_transition \
                             operation=begin_unresolved_spawn site={} old_failed=false id=unknown",
                            line!()
                        );
                    }
                    inner.failed = true;
                }
            }
        });
    }
    pub(in crate::pty) fn end_unresolved_spawn(&self) {
        let _ = self.with_inner(|inner| {
            let Some(next) = inner.unknown_spawns.checked_sub(1) else {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag outcome=observed stage=failed_transition \
                         operation=end_unresolved_spawn site={} old_failed=false id=unknown",
                        line!()
                    );
                }
                inner.failed = true;
                return;
            };
            inner.unknown_spawns = next;
            for route in inner.routes.values_mut() {
                if !route.touch(std::time::Instant::now()) {
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag outcome=observed stage=failed_transition \
                             operation=end_unresolved_spawn site={} old_failed=false id=unknown",
                            line!()
                        );
                    }
                    inner.failed = true;
                }
            }
        });
    }
    pub(crate) fn wiring_identity(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }
    pub(crate) fn same_state(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
    pub(in crate::pty) fn with_inner<R>(
        &self,
        f: impl FnOnce(&mut ResponseCloseInner) -> R,
    ) -> Result<R, ResponseCloseError> {
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poison) => {
                let mut inner = poison.into_inner();
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag outcome=observed stage=failed_transition \
                         operation=with_inner site={} old_failed=false id=unknown",
                        line!()
                    );
                }
                inner.failed = true;
                return Err(ResponseCloseError::Unavailable);
            }
        };
        if inner.failed {
            return Err(ResponseCloseError::Unavailable);
        }
        Ok(f(&mut inner))
    }
    pub(in crate::pty) fn try_with_inner<R>(
        &self,
        f: impl FnOnce(&mut ResponseCloseInner) -> R,
    ) -> Result<R, ResponseCloseError> {
        let mut inner = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::WouldBlock) => {
                #[cfg(test)]
                self.try_lock_would_block.store(true, Ordering::Release);
                return Err(ResponseCloseError::Unavailable);
            }
            Err(TryLockError::Poisoned(poison)) => {
                let mut inner = poison.into_inner();
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag outcome=observed stage=failed_transition \
                         operation=try_with_inner site={} old_failed=false id=unknown",
                        line!()
                    );
                }
                inner.failed = true;
                return Err(ResponseCloseError::Unavailable);
            }
        };
        if inner.failed {
            return Err(ResponseCloseError::Unavailable);
        }
        Ok(f(&mut inner))
    }
    #[cfg(test)]
    pub(crate) fn hold_inner_lock_for_test(
        &self,
    ) -> (
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        let inner = Arc::clone(&self.inner);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _guard = inner.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = entered_tx.send(());
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(30));
        });
        (entered_rx, release_tx, handle)
    }
    #[cfg(test)]
    pub(crate) fn take_try_lock_would_block_for_test(&self) -> bool {
        self.try_lock_would_block.swap(false, Ordering::AcqRel)
    }
    pub(crate) fn is_healthy(&self) -> bool {
        self.with_inner(|_| ()).is_ok()
    }
}
