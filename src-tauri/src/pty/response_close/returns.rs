//! Return and close path of `ResponseCloseState`: policy candidates, request registration,
//! admitting and settling returns, selecting a ticket and committing, finishing or retiring a
//! response close. Mutates route state under the shared inner lock. Route lifecycle and the
//! facts routes are built from live in `routes.rs`; reservations live in `admission.rs`.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::pty::response_close::DetachedWork;
use crate::pty::response_close::PendingReturnEntry;
use crate::pty::response_close::PendingReturnLease;
use crate::pty::response_close::ResponseCloseError;
use crate::pty::response_close::ResponseCloseInner;
use crate::pty::response_close::ResponseClosePolicy;
use crate::pty::response_close::ResponseCloseRoute;
use crate::pty::response_close::ResponseCloseSettlementEvidence;
use crate::pty::response_close::ResponseCloseSettlementOutcome;
use crate::pty::response_close::ResponseCloseState;
use crate::pty::response_close::ResponseCloseTicket;
use crate::pty::response_close::ResponseDeliveryContext;
use crate::pty::response_close::ResponseDeliveryProof;
use crate::pty::response_close::ResponseRouteIdentity;
use crate::pty::response_close::ReturnDeliveryProof;
use crate::pty::response_close::ReturnLeasePublish;
use crate::pty::response_close::ReturnObservationContext;
use crate::pty::response_close::StaleOrInvalidSettlement;
use crate::pty::response_close::WorkMark;
use crate::pty::response_close::DIAG_TARGET;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

impl ResponseCloseState {
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn reserve_policy_candidate(
        &self,
        member: ResponseRouteIdentity,
        coordinator: ResponseRouteIdentity,
        key: String,
        digest: String,
        now: std::time::Instant,
    ) -> Result<ResponseDeliveryContext, ResponseCloseError> {
        self.with_inner(|inner| {
            if !inner.ready || !inner.work_bootstrapped || !inner.enabled {
                return Err(ResponseCloseError::Unavailable);
            }
            if inner
                .work
                .get(&member.target)
                .is_some_and(|w| w.terminal.contains_key(&key))
            {
                return Err(ResponseCloseError::Conflict);
            }
            if !inner
                .work
                .get(&member.target)
                .is_some_and(|w| w.pending.get(&key) == Some(&digest))
            {
                return Err(ResponseCloseError::Unknown);
            }
            let route = inner
                .routes
                .get_mut(&member.session_id)
                .ok_or(ResponseCloseError::Unknown)?;
            if route.facts.as_ref() != Some(&member) || !route.eligible || route.closing.is_some() {
                return Err(ResponseCloseError::Unknown);
            }
            let nonce = Uuid::new_v4();
            route.diagnostic_policy_loss("candidate_replaced", line!());
            route.policy = Some(ResponseClosePolicy {
                nonce,
                member: member.clone(),
                coordinator,
                work_epoch: route.work_epoch,
                settings_epoch: inner.settings_epoch,
                request_key: key,
                request_digest: digest,
                opened_at: now,
                submitted: false,
                registered_at: None,
                success_at: None,
                success_sequence: 0,
                work_veto_sequence: 0,
                returns: HashMap::new(),
                selected: None,
            });
            Ok(ResponseDeliveryContext {
                session_id: member.session_id,
                nonce,
            })
        })?
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn mark_request_submitted(
        &self,
        context: &ResponseDeliveryContext,
        submitted: bool,
    ) {
        let _ = self.with_inner(|inner| {
            if let Some(route) = inner.routes.get_mut(&context.session_id) {
                if route
                    .policy
                    .as_ref()
                    .is_some_and(|p| p.nonce == context.nonce)
                {
                    if submitted {
                        #[allow(
                            clippy::unwrap_used,
                            reason = "the guard above checked `route.policy` is `Some` under the \
                                 same `inner` borrow"
                        )]
                        let policy = route.policy.as_mut().unwrap();
                        policy.submitted = true;
                    } else {
                        route.diagnostic_policy_loss("mark_request_submitted", line!());
                        route.policy = None;
                    }
                }
            }
        });
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn register_request(
        &self,
        proof: ResponseDeliveryProof,
        now: std::time::Instant,
    ) -> Result<(), ResponseCloseError> {
        self.with_inner(|inner| {
            if !inner.ready || !inner.enabled {
                return Err(ResponseCloseError::Unavailable);
            }
            let route = inner
                .routes
                .get_mut(&proof.context.session_id)
                .ok_or(ResponseCloseError::Unknown)?;
            let policy = route
                .policy
                .as_mut()
                .filter(|p| p.nonce == proof.context.nonce)
                .ok_or(ResponseCloseError::Unknown)?;
            let work = inner.work.entry(policy.member.target.clone()).or_default();
            let valid = policy.submitted
                && policy.member == proof.member
                && policy.coordinator == proof.coordinator
                && policy.settings_epoch == inner.settings_epoch
                && policy.work_epoch == route.work_epoch
                && proof.published_carrier_version == policy.member.carrier_version
                && route.writers == 0
                && work.provisional == 0
                && work.pending.keys().all(|key| key == &policy.request_key);
            if !valid {
                route.diagnostic_policy_loss("register_request", line!());
                route.policy = None;
                return Err(ResponseCloseError::Unknown);
            }
            work.pending.remove(&policy.request_key);
            work.terminal
                .insert(policy.request_key.clone(), policy.request_digest.clone());
            policy.registered_at = Some(now);
            route.last_change = route.last_change.max(now);
            Ok(())
        })?
    }
    fn admit_return_inner(
        &self,
        member: &ResponseRouteIdentity,
        coordinator: &ResponseRouteIdentity,
        key: String,
        digest: String,
        now: std::time::Instant,
        published_immediately: bool,
    ) -> Result<(ReturnObservationContext, Arc<AtomicBool>), ResponseCloseError> {
        self.with_inner(|inner| {
            if !inner.ready || !inner.enabled {
                return Err(ResponseCloseError::Unavailable);
            }
            let terminal_key = (member.clone(), coordinator.clone(), key.clone());
            if let Some(previous) = inner.terminal_returns.get(&terminal_key) {
                return Err(if previous == &digest {
                    ResponseCloseError::Unknown
                } else {
                    ResponseCloseError::Conflict
                });
            }
            if !inner
                .routes
                .get(&member.session_id)
                .is_some_and(|r| r.facts.as_ref() == Some(member))
                || !inner
                    .routes
                    .get(&coordinator.session_id)
                    .is_some_and(|r| r.facts.as_ref() == Some(coordinator))
            {
                return Err(ResponseCloseError::Unknown);
            }
            let route = inner
                .routes
                .get_mut(&member.session_id)
                .ok_or(ResponseCloseError::Unknown)?;
            let policy = route.policy.as_mut().ok_or(ResponseCloseError::Unknown)?;
            if policy.member != *member
                || policy.coordinator != *coordinator
                || now < policy.opened_at
                || policy.settings_epoch != inner.settings_epoch
            {
                return Err(ResponseCloseError::Unknown);
            }
            let (sequence, published) = if let Some(entry) = policy.returns.get_mut(&key) {
                if entry.digest != digest {
                    return Err(ResponseCloseError::Conflict);
                }
                if !published_immediately {
                    let Some(next) = entry.unpublished.checked_add(1) else {
                        inner.failed = true;
                        return Err(ResponseCloseError::Unavailable);
                    };
                    entry.unpublished = next;
                }
                (entry.sequence, Arc::clone(&entry.published))
            } else {
                let Some(sequence) = inner.next_return_sequence.checked_add(1) else {
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) && !inner.failed {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag outcome=observed stage=failed_transition \
                             operation=admit_return site={} old_failed=false id={}",
                            line!(),
                            member.session_id
                        );
                    }
                    inner.failed = true;
                    return Err(ResponseCloseError::Unavailable);
                };
                inner.next_return_sequence = sequence;
                let published = Arc::new(AtomicBool::new(published_immediately));
                policy.returns.insert(
                    key.clone(),
                    PendingReturnEntry {
                        digest: digest.clone(),
                        sequence,
                        unpublished: usize::from(!published_immediately),
                        published: Arc::clone(&published),
                    },
                );
                policy.selected = None;
                route.last_change = route.last_change.max(now);
                (sequence, published)
            };
            Ok((
                ReturnObservationContext {
                    session_id: member.session_id,
                    nonce: policy.nonce,
                    key,
                    digest,
                    member: member.clone(),
                    coordinator: coordinator.clone(),
                    work_epoch: route.work_epoch,
                    settings_epoch: inner.settings_epoch,
                    sequence,
                },
                published,
            ))
        })?
    }
    pub(crate) fn admit_return_guarded(
        &self,
        member: &ResponseRouteIdentity,
        coordinator: &ResponseRouteIdentity,
        key: String,
        digest: String,
        now: std::time::Instant,
    ) -> Result<PendingReturnLease, ResponseCloseError> {
        let (context, published) =
            self.admit_return_inner(member, coordinator, key, digest, now, false)?;
        Ok(PendingReturnLease {
            state: self.clone(),
            context,
            published,
            armed: true,
        })
    }
    pub(crate) fn finish_return_lease(&self, lease: &mut PendingReturnLease) -> ReturnLeasePublish {
        lease.armed = false;
        let Ok(outcome) = self.with_inner(|inner| {
            let terminal_key = (
                lease.context.member.clone(),
                lease.context.coordinator.clone(),
                lease.context.key.clone(),
            );
            if inner.terminal_returns.contains_key(&terminal_key)
                || inner
                    .work
                    .get(&lease.context.coordinator.target)
                    .is_some_and(|w| w.terminal.contains_key(&lease.context.key))
            {
                return ReturnLeasePublish::Denied;
            }
            if let Some(entry) = inner
                .routes
                .get_mut(&lease.context.session_id)
                .filter(|r| r.closing.is_none() && r.work_epoch == lease.context.work_epoch)
                .and_then(|r| r.policy.as_mut())
                .filter(|p| {
                    p.nonce == lease.context.nonce
                        && p.work_epoch == lease.context.work_epoch
                        && p.member == lease.context.member
                        && p.coordinator == lease.context.coordinator
                })
                .and_then(|p| p.returns.get_mut(&lease.context.key))
                .filter(|e| {
                    e.digest == lease.context.digest && e.sequence == lease.context.sequence
                })
            {
                entry.unpublished = entry.unpublished.saturating_sub(1);
                return if lease
                    .published
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    ReturnLeasePublish::WithContext
                } else {
                    ReturnLeasePublish::AlreadyPublished
                };
            }
            let still_pending = inner
                .work
                .get(&lease.context.coordinator.target)
                .is_some_and(|w| w.pending.contains_key(&lease.context.key));
            if !still_pending {
                return ReturnLeasePublish::Denied;
            }
            if lease
                .published
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                ReturnLeasePublish::ContextFree
            } else {
                ReturnLeasePublish::AlreadyPublished
            }
        }) else {
            return ReturnLeasePublish::Denied;
        };
        outcome
    }
    #[cfg(test)]
    pub(crate) fn admit_return(
        &self,
        member: &ResponseRouteIdentity,
        coordinator: &ResponseRouteIdentity,
        key: String,
        digest: String,
        now: std::time::Instant,
    ) -> Result<ReturnObservationContext, ResponseCloseError> {
        self.admit_return_inner(member, coordinator, key, digest, now, true)
            .map(|(context, _)| context)
    }
    #[cfg(test)]
    pub(crate) fn pending_return_count(&self, id: Uuid) -> usize {
        self.with_inner(|inner| {
            inner
                .routes
                .get(&id)
                .and_then(|r| r.policy.as_ref())
                .map_or(0, |p| p.returns.len())
        })
        .unwrap_or(0)
    }
    pub(crate) fn sample_work_mark(
        &self,
        member: &ResponseRouteIdentity,
        coordinator: &ResponseRouteIdentity,
    ) -> Option<WorkMark> {
        self.with_inner(|inner| {
            if !inner.ready || !inner.enabled {
                return None;
            }
            let route = inner.routes.get(&member.session_id)?;
            if route.closing.is_some() || route.generation != member.generation {
                return None;
            }
            let policy = route.policy.as_ref()?;
            if policy.member != *member
                || policy.coordinator != *coordinator
                || policy.work_epoch != route.work_epoch
                || (policy.returns.is_empty() && policy.success_at.is_none())
            {
                return None;
            }
            Some(WorkMark {
                session_id: member.session_id,
                nonce: policy.nonce,
                work_epoch: route.work_epoch,
                sequence: inner.next_return_sequence,
            })
        })
        .ok()
        .flatten()
    }
    pub(crate) fn ticket_work_mark(&self, ticket: &ResponseCloseTicket) -> Option<WorkMark> {
        self.try_with_inner(|inner| {
            let route = inner.routes.get(&ticket.session_id)?;
            if route.closing.is_some()
                || route.generation != ticket.generation
                || route.work_epoch != ticket.work_epoch
            {
                return None;
            }
            let policy = route.policy.as_ref()?;
            if policy.nonce != ticket.nonce
                || policy.work_epoch != ticket.work_epoch
                || policy.member != ticket.member
            {
                return None;
            }
            Some(WorkMark {
                session_id: ticket.session_id,
                nonce: ticket.nonce,
                work_epoch: ticket.work_epoch,
                sequence: inner.next_return_sequence,
            })
        })
        .ok()
        .flatten()
    }
    pub(crate) fn note_detached_work(
        &self,
        mark: WorkMark,
        work: DetachedWork,
        source: &'static str,
    ) -> bool {
        let outcome = match work {
            DetachedWork::Clear => return false,
            DetachedWork::Busy { .. } => "busy",
            DetachedWork::Unknown { .. } => "unknown",
        };
        self.with_inner(|inner| {
            let Some(route) = inner.routes.get_mut(&mark.session_id) else {
                return false;
            };
            if route.closing.is_some() || route.work_epoch != mark.work_epoch {
                return false;
            }
            let Some(policy) = route.policy.as_mut() else {
                return false;
            };
            if policy.nonce != mark.nonce || policy.work_epoch != mark.work_epoch {
                return false;
            }
            policy.work_veto_sequence = policy.work_veto_sequence.max(mark.sequence);
            let active = policy.work_veto_sequence > 0
                && policy.success_sequence <= policy.work_veto_sequence;
            if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                log::debug!(
                    target: DIAG_TARGET,
                    "response_close_diag id=unknown site={} stage=work_veto source={} \
                     outcome={} member={} mark_seq={} veto_seq={} success_seq={} active={}",
                    line!(),
                    source,
                    outcome,
                    mark.session_id,
                    mark.sequence,
                    policy.work_veto_sequence,
                    policy.success_sequence,
                    active
                );
            }
            active
        })
        .unwrap_or(false)
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn observe_return_success(
        &self,
        proof: ReturnDeliveryProof,
        now: std::time::Instant,
    ) -> Result<(), ResponseCloseError> {
        self.settle_return(&proof.context, true, now)
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn settle_return_terminal(
        &self,
        context: &ReturnObservationContext,
        now: std::time::Instant,
    ) -> Result<(), ResponseCloseError> {
        self.settle_return(context, false, now)
    }
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) fn settle_return(
        &self,
        context: &ReturnObservationContext,
        success: bool,
        now: std::time::Instant,
    ) -> Result<(), ResponseCloseError> {
        self.with_inner(|inner| {
            let terminal_key = (
                context.member.clone(),
                context.coordinator.clone(),
                context.key.clone(),
            );
            if let Some(digest) = inner.terminal_returns.get(&terminal_key) {
                return if digest == &context.digest {
                    Ok(())
                } else {
                    Err(ResponseCloseError::Conflict)
                };
            }
            // Terminal dedupe survives disarm or successor registration. A
            // stale context may settle its source but cannot arm that successor.
            inner
                .terminal_returns
                .insert(terminal_key, context.digest.clone());
            let route = inner
                .routes
                .get_mut(&context.session_id)
                .ok_or(ResponseCloseError::Unknown)?;
            let policy = route
                .policy
                .as_mut()
                .filter(|p| {
                    p.nonce == context.nonce
                        && p.member == context.member
                        && p.coordinator == context.coordinator
                        && p.work_epoch == context.work_epoch
                })
                .ok_or(ResponseCloseError::Unknown)?;
            let entry = policy
                .returns
                .get(&context.key)
                .ok_or(ResponseCloseError::Unknown)?;
            if entry.digest != context.digest || entry.sequence != context.sequence {
                return Err(ResponseCloseError::Conflict);
            }
            policy.returns.remove(&context.key);
            if success && context.settings_epoch == inner.settings_epoch {
                policy.success_at = Some(policy.success_at.map_or(now, |old| old.max(now)));
                policy.success_sequence = policy.success_sequence.max(context.sequence);
            }
            policy.selected = None;
            route.last_change = route.last_change.max(now);
            Ok(())
        })?
    }
    // Dormant until P05 integration; remove with real callers.
    pub(in crate::pty) fn safe(
        inner: &ResponseCloseInner,
        route: &ResponseCloseRoute,
        now: std::time::Instant,
    ) -> bool {
        let Some(policy) = &route.policy else {
            return false;
        };
        let Some(registered) = policy.registered_at else {
            return false;
        };
        let Some(success) = policy.success_at else {
            return false;
        };
        let work_safe = inner
            .work
            .get(&policy.member.target)
            .is_none_or(|w| w.provisional == 0 && w.dispatch == 0 && w.pending.is_empty());
        inner.unknown_spawns == 0
            && inner.ready
            && inner.work_bootstrapped
            && inner.enabled
            && (1..=3600).contains(&inner.seconds)
            && !inner.failed
            && route.closing.is_none()
            && route.eligible
            && route.facts.as_ref() == Some(&policy.member)
            && inner
                .routes
                .get(&policy.coordinator.session_id)
                .is_some_and(|r| r.facts.as_ref() == Some(&policy.coordinator))
            && route.manager_working == Some(false)
            && route.detector_working == Some(false)
            && route.menu_blocked == Some(false)
            && route.hold_known
            && route.hold_until.is_none_or(|end| now > end)
            && route.held.is_empty()
            && route.writers == 0
            && work_safe
            && !inner.create_owners.contains_key(&policy.member.target)
            && policy.returns.is_empty()
            && policy.settings_epoch == inner.settings_epoch
            && policy.work_epoch == route.work_epoch
            && now.saturating_duration_since(
                registered
                    .max(success)
                    .max(route.last_change)
                    .max(route.hold_until.unwrap_or(registered)),
            ) >= std::time::Duration::from_secs(u64::from(inner.seconds))
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn select_ticket(
        &self,
        id: Uuid,
        now: std::time::Instant,
    ) -> Result<ResponseCloseTicket, ResponseCloseError> {
        self.with_inner(|inner| {
            let route = inner.routes.get(&id).ok_or(ResponseCloseError::Unknown)?;
            let actual_safe = Self::safe(inner, route, now);
            if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                Self::diagnostic_select_observation(inner, id, now, actual_safe);
            }
            if !actual_safe {
                return Err(ResponseCloseError::Unknown);
            }
            #[allow(
                clippy::unwrap_used,
                reason = "`route` was found by `get(&id)` above under the same `inner` borrow"
            )]
            let route = inner.routes.get_mut(&id).unwrap();
            #[allow(
                clippy::unwrap_used,
                reason = "`Self::safe` returned true, which requires `route.policy` to be `Some`"
            )]
            let policy = route.policy.as_mut().unwrap();
            let selection_nonce = Uuid::new_v4();
            policy.selected = Some(selection_nonce);
            Ok(ResponseCloseTicket {
                session_id: id,
                generation: route.generation,
                nonce: policy.nonce,
                selection_nonce,
                work_epoch: route.work_epoch,
                activity_version: route.activity_version,
                carrier_version: policy.member.carrier_version,
                settings_epoch: inner.settings_epoch,
                member: policy.member.clone(),
            })
        })?
    }
    pub(in crate::pty) fn try_commit_observed(
        &self,
        ticket: &ResponseCloseTicket,
        now: std::time::Instant,
        work: DetachedWork,
        mark: WorkMark,
        validated_busy: &mut Option<DetachedWork>,
    ) -> Result<Uuid, ResponseCloseError> {
        *validated_busy = None;
        self.try_with_inner(|inner| {
            let route = inner
                .routes
                .get(&ticket.session_id)
                .ok_or(ResponseCloseError::Unknown)?;
            let diagnostic_actual_safe = Self::safe(inner, route, now);
            let identity_ok = route.generation == ticket.generation
                && route.work_epoch == ticket.work_epoch
                && route.activity_version == ticket.activity_version
                && inner.settings_epoch == ticket.settings_epoch
                && mark.session_id == ticket.session_id
                && mark.nonce == ticket.nonce
                && mark.work_epoch == ticket.work_epoch
                && route.policy.as_ref().is_some_and(|p| {
                    p.nonce == ticket.nonce
                        && p.selected == Some(ticket.selection_nonce)
                        && p.member.carrier_version == ticket.carrier_version
                        && p.member == ticket.member
                });
            if !diagnostic_actual_safe || !identity_ok {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag id=unknown site={} stage=commit \
                         outcome=safe_or_identity_epoch_group_rejected member={} actual_safe={} \
                         identity_epoch_group={}",
                        line!(),
                        ticket.session_id,
                        diagnostic_actual_safe,
                        if diagnostic_actual_safe { "false" } else { "not_evaluated" }
                    );
                }
                return Err(ResponseCloseError::Unknown);
            }
            #[allow(
                clippy::unwrap_used,
                reason = "the guard above returned early unless this route exists with a matching \
                     policy"
            )]
            let route = inner.routes.get_mut(&ticket.session_id).unwrap();
            #[allow(
                clippy::unwrap_used,
                reason = "the guard above matched `route.policy` under the same `inner` borrow"
            )]
            let policy = route.policy.as_mut().unwrap();
            if !matches!(work, DetachedWork::Clear) {
                policy.work_veto_sequence = policy.work_veto_sequence.max(mark.sequence);
            }
            if veto_commit_policy(policy, ticket.session_id, work, validated_busy) {
                return Err(ResponseCloseError::Unknown);
            }
            route.closing = Some(ticket.selection_nonce);
            route.closing_target = route
                .policy
                .as_ref()
                .map(|policy| policy.member.target.clone());
            route.committed_binding = Some(ticket.committed_binding());
            route.diagnostic_policy_loss("try_commit_response_close", line!());
            route.policy = None;
            if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                log::debug!(
                    target: DIAG_TARGET,
                    "response_close_diag id=unknown site={} stage=commit outcome=committed \
                     member={}",
                    line!(),
                    ticket.session_id
                );
            }
            Ok(ticket.selection_nonce)
        })?
    }
    #[cfg(test)]
    pub(in crate::pty) fn try_commit_response_close(
        &self,
        ticket: &ResponseCloseTicket,
        now: std::time::Instant,
    ) -> Result<Uuid, ResponseCloseError> {
        let mut ignored = None;
        let mark = WorkMark {
            session_id: ticket.session_id,
            nonce: ticket.nonce,
            work_epoch: ticket.work_epoch,
            sequence: 0,
        };
        self.try_commit_observed(ticket, now, DetachedWork::Clear, mark, &mut ignored)
    }
    // Dormant until P05 integration; remove with real callers.
    pub(crate) fn finish_response_close(
        &self,
        ticket: &ResponseCloseTicket,
        evidence: ResponseCloseSettlementEvidence,
    ) -> Result<(), StaleOrInvalidSettlement> {
        self.with_inner(|inner| {
            let route = inner.routes.get(&ticket.session_id).ok_or_else(|| {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag id=unknown site={} stage=finish \
                         outcome=route_missing member={}",
                        line!(),
                        ticket.session_id
                    );
                }
                StaleOrInvalidSettlement
            })?;
            if finish_settlement_group_rejected(route, ticket, &evidence) {
                if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                    log::debug!(
                        target: DIAG_TARGET,
                        "response_close_diag id=unknown site={} stage=finish \
                         outcome=binding_or_current_settlement_group_rejected member={}",
                        line!(),
                        ticket.session_id
                    );
                }
                return Err(StaleOrInvalidSettlement);
            }
            match evidence.outcome {
                ResponseCloseSettlementOutcome::Dormant {
                    exact_backend_absent: true,
                    all_effects_completed: true,
                    retained_exited_confirmed: true,
                    selection_settled: true,
                } => finish_dormant_settlement(inner, ticket)?,
                ResponseCloseSettlementOutcome::ReopenAfterKillFailure {
                    terminal_kill_failure: true,
                    all_effects_terminal: true,
                    original_backend_alive: true,
                    original_manager_identity_intact: true,
                } => {
                    #[allow(
                        clippy::unwrap_used,
                        reason = "the caller just looked up or checked this route under the same \
                             `inner` borrow, so it is present"
                    )]
                    let route = inner.routes.get_mut(&ticket.session_id).unwrap();
                    reopen_after_kill_failure(route, ticket.session_id);
                }
                _ => {
                    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                        log::debug!(
                            target: DIAG_TARGET,
                            "response_close_diag id=unknown site={} stage=finish \
                             outcome=settlement_outcome_group_rejected member={}",
                            line!(),
                            ticket.session_id
                        );
                    }
                    return Err(StaleOrInvalidSettlement);
                }
            }
            Ok(())
        })
        .map_err(|_| StaleOrInvalidSettlement)?
    }

    fn discarded_close_matches(route: &ResponseCloseRoute, ticket: &ResponseCloseTicket) -> bool {
        let b = ticket.committed_binding();
        route.committed_binding.as_ref() == Some(&b)
            && route.closing == Some(b.close_nonce)
            && route.closing_target.as_deref() == Some(b.member.target.as_str())
            && route.generation == b.member.generation
    }

    /// Read-only: the route still carries this ticket's exact committed close.
    pub(crate) fn discarded_close_is_current(&self, ticket: &ResponseCloseTicket) -> bool {
        self.with_inner(|inner| {
            inner
                .routes
                .get(&ticket.session_id)
                .is_some_and(|route| Self::discarded_close_matches(route, ticket))
        })
        .unwrap_or(false)
    }

    /// Retire this ticket's exact committed close after a quiescent discard.
    pub(crate) fn retire_discarded_close(
        &self,
        ticket: &ResponseCloseTicket,
    ) -> Result<(), StaleOrInvalidSettlement> {
        self.with_inner(|inner| {
            if !inner
                .routes
                .get(&ticket.session_id)
                .is_some_and(|route| Self::discarded_close_matches(route, ticket))
            {
                return Err(StaleOrInvalidSettlement);
            }
            if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
                log::debug!(
                    target: DIAG_TARGET,
                    "response_close_diag id=unknown site={} stage=discard_retire \
                     outcome=removed member={}",
                    line!(),
                    ticket.session_id
                );
            }
            inner.routes.remove(&ticket.session_id);
            Ok(())
        })
        .map_err(|_| StaleOrInvalidSettlement)?
    }
}

fn veto_commit_policy(
    policy: &mut ResponseClosePolicy,
    session_id: Uuid,
    work: DetachedWork,
    validated_busy: &mut Option<DetachedWork>,
) -> bool {
    let (outcome, reason) = match work {
        DetachedWork::Busy { .. } => {
            *validated_busy = Some(work);
            ("busy", None)
        }
        DetachedWork::Unknown { reason } => ("unknown", Some(reason)),
        DetachedWork::Clear
            if policy.work_veto_sequence > 0
                && policy.success_sequence <= policy.work_veto_sequence =>
        {
            ("historical", None)
        }
        DetachedWork::Clear => return false,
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

fn finish_settlement_group_rejected(
    route: &ResponseCloseRoute,
    ticket: &ResponseCloseTicket,
    evidence: &ResponseCloseSettlementEvidence,
) -> bool {
    let binding = ticket.committed_binding();
    let current = &evidence.current_settlement;
    evidence.committed_binding != binding
        || route.committed_binding.as_ref() != Some(&binding)
        || route.closing != Some(binding.close_nonce)
        || route.closing_target.as_deref() != Some(binding.member.target.as_str())
        || route.generation != binding.member.generation
        || route.manager_token != Some(binding.member.token)
        || route.manager_version != current.current_carrier_version
        || current.current_carrier_version < binding.member.carrier_version
        || current.confirmed_carrier_version != current.current_carrier_version
        || current.checkpoint_nonce != current.current_checkpoint_nonce
        || current.publication_epoch != current.current_publication_epoch
}

fn finish_dormant_settlement(
    inner: &mut ResponseCloseInner,
    ticket: &ResponseCloseTicket,
) -> Result<(), StaleOrInvalidSettlement> {
    #[allow(
        clippy::unwrap_used,
        reason = "the only caller matched this ticket against its route under the same `inner` \
                  borrow"
    )]
    let route = inner.routes.get(&ticket.session_id).unwrap();
    if route.manager_working != Some(false) || route.eligible {
        if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
            log::debug!(
                target: DIAG_TARGET,
                "response_close_diag id=unknown site={} stage=finish \
                 outcome=dormant_row_group_rejected member={}",
                line!(),
                ticket.session_id
            );
        }
        return Err(StaleOrInvalidSettlement);
    }
    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
        if let Some(route) = inner.routes.get(&ticket.session_id) {
            route.diagnostic_policy_loss("close_finished_route_removed", line!());
        }
    }
    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
        log::debug!(
            target: DIAG_TARGET,
            "response_close_diag id=unknown site={} stage=finish outcome=dormant \
             member={}",
            line!(),
            ticket.session_id
        );
    }
    inner.routes.remove(&ticket.session_id);
    Ok(())
}

fn reopen_after_kill_failure(route: &mut ResponseCloseRoute, session_id: Uuid) {
    if log::log_enabled!(target: DIAG_TARGET, log::Level::Debug) {
        log::debug!(
            target: DIAG_TARGET,
            "response_close_diag id=unknown site={} stage=finish \
             outcome=reopened_after_kill_failure member={}",
            line!(),
            session_id
        );
    }
    route.closing = None;
    route.closing_target = None;
    route.committed_binding = None;
    route.diagnostic_policy_loss("finish_response_close", line!());
    route.policy = None;
}
