//! Mailbox response sources: preparing, admitting, completing and settling response requests
//! on `MailboxPoller` (`prepare_response_request`, `admit_response_source`,
//! `complete_response_delivery`, `settle_response_source`).
//! Owns candidate locking, carrier registration, work reservation and return observation helpers.
//! Return-route matching lives in the `route` submodule.

mod route;

use super::handoff::wake_claim_origin;
use super::notice::sender_name_for_session_cwd_with_root_flag;
use super::poller::{MailboxPoller, PreparedResponseRequest};
#[cfg(test)]
use super::pty_claim::MailboxTestHooks;
use super::pty_claim::{response_diag_debug_only, with_verified_response_pair, ResponseWakeWork};
use super::pty_claim::{ResponseCandidateAttempt, ResponseRequestCandidate};
use super::pty_observation::PtyAuthorityState;
use super::response_observation::{ResponseAdmissionState, ResponseCompletionState};
use crate::config::teams;
use crate::phone::types::OutboxMessage;
use crate::pty::backend::{probe_detached_work, SessionBackendKind};
use crate::pty::manager::ResponseRouteIdentity;
use crate::pty::response_close::{PendingReturnLease, ReturnLeasePublish};
use crate::session::session::Session;
use crate::session::session::SessionStatus;
use crate::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use uuid::Uuid;

const HOST_PTY_CORE_LIMIT: usize = 8;

#[cfg(test)]
static RESPONSE_SOURCE_REMOVALS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

impl MailboxPoller {
    fn take_response_source(&self, path: &Path) -> Option<ResponseWakeWork> {
        let origin = wake_claim_origin(path).unwrap_or_else(|| path.to_path_buf());
        let work = self
            .response_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&origin);
        #[cfg(test)]
        if work.is_some() {
            RESPONSE_SOURCE_REMOVALS.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        work
    }
    #[cfg(test)]
    pub(crate) fn response_sources_empty_for_test(&self) -> bool {
        self.response_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
    #[cfg(test)]
    pub(crate) fn response_source_removals_for_test() -> usize {
        RESPONSE_SOURCE_REMOVALS.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn settle_response_source(&self, path: &Path, _success: bool) {
        if let Some(work) = self.take_response_source(path) {
            let now = std::time::Instant::now();
            work.state.settle_terminal(&work.target, &work.key, now);
            if let Some(context) = work.return_context {
                // No AppHandle/current manager and route boundary exists here.
                // A synchronous source settlement can only terminate a return.
                let _ = work.state.settle_return_terminal(&context, now);
            }
        }
    }

    pub(crate) async fn prepare_response_request<S: PtyAuthorityState + ?Sized>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        session_id: Uuid,
        comanaged: bool,
        response: Option<&ResponseWakeWork>,
    ) -> Option<PreparedResponseRequest> {
        let msg_id = Uuid::parse_str(&msg.id).ok();
        response_diag_local!("prepare", "entry", msg_id);
        let work =
            response_diag_option_local!(response, "prepare", "response_work_missing", msg_id)?;
        if comanaged
            || msg.command.is_some()
            || msg.action.is_some()
            || msg.get_output
            || msg.pty_input.is_some()
            || msg.from.rsplit_once('/').map(|(room, _)| room)
                != msg.to.rsplit_once('/').map(|(room, _)| room)
        {
            response_diag_local!("prepare", "excluded_message_class_or_room", msg_id);
            return None;
        }
        let raw_token =
            response_diag_option_local!(msg.token.as_deref(), "prepare", "token_missing", msg_id)?;
        let token = response_diag_option_local!(
            Uuid::parse_str(raw_token).ok(),
            "prepare",
            "token_invalid",
            msg_id
        )?;
        let roots = app.pty_settings().read().await.project_paths.clone();
        response_diag_option_local!(
            teams::verified_wg_coordinator_target(&msg.from, &roots),
            "prepare",
            "configured_coordinator_rejected",
            msg_id
        )?;
        let manager = app.pty_sessions().read().await.clone();
        let snapshot = manager.aggregate_snapshot().await;
        let member = response_diag_option_local!(
            snapshot.sessions.iter().find(|row| row.id == session_id),
            "prepare",
            "member_absent",
            msg_id
        )?;
        if sender_name_for_session_cwd_with_root_flag(
            &member.working_directory,
            member.is_root_agent,
        ) != msg.to
        {
            response_diag_local!("prepare", "member_target_mismatch", msg_id);
            return None;
        }
        let mut senders = snapshot
            .sessions
            .iter()
            .filter(|row| row.token == token && !matches!(row.status, SessionStatus::Exited(_)));
        let coordinator =
            response_diag_option_local!(senders.next(), "prepare", "sender_missing", msg_id)?;
        if senders.next().is_some()
            || sender_name_for_session_cwd_with_root_flag(
                &coordinator.working_directory,
                coordinator.is_root_agent,
            ) != msg.from
        {
            response_diag_local!("prepare", "sender_ambiguous_or_target_mismatch", msg_id);
            return None;
        }
        let coordinator_id = coordinator.id;
        manager
            .with_response_close_facts(|current| {
                prepare_current_response(
                    current,
                    msg,
                    work,
                    (session_id, member.token),
                    (coordinator_id, token),
                    roots,
                )
            })
            .await
    }

    async fn complete_response_request<S: ResponseCompletionState + ?Sized>(
        app: &S,
        work: &ResponseWakeWork,
    ) {
        let Some((attempt, candidate)) = response_request_candidate(work) else {
            return;
        };
        let Some(dir) = crate::config::config_dir() else {
            response_diag_local!(
                "complete_request",
                "config_dir_unavailable",
                work.diagnostic_message_id
            );
            return;
        };
        let roots = {
            let settings = app.pty_settings();
            let settings = settings.read().await;
            crate::config::sessions_persistence::session_retention_project_paths(&settings).ok()
        };
        let Some(roots) = roots else {
            response_diag_local!(
                "complete_request",
                "roots_unavailable",
                work.diagnostic_message_id
            );
            return;
        };
        let manager = app.pty_sessions().read().await.clone();
        let Some(published) =
            publish_response_carrier(app, work, &candidate, &manager, dir, roots).await
        else {
            return;
        };
        let settings = app.pty_settings();
        let settings = settings.read().await;
        let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        if app
            .response_selection()
            .is_some_and(crate::session::selection::SelectionCoordinator::restore_is_active)
        {
            response_diag_local!(
                "complete_request",
                "restore_active",
                work.diagnostic_message_id
            );
            return;
        }
        let pty = app.pty_routes().clone();
        manager
            .with_current_carrier_snapshot(&permit, |current| {
                let diagnostic_pair = with_verified_response_pair(
                    current,
                    &pty,
                    &work.state,
                    &candidate.member,
                    &candidate.coordinator,
                    |member, coordinator| {
                        let Some(_candidate_guard) = lock_response_candidate(work, &attempt) else {
                            return;
                        };
                        let now = std::time::Instant::now();
                        work.state.apply_settings(
                            settings.response_close_enabled,
                            settings.response_close_idle_seconds,
                            now,
                        );
                        publish_pair_facts(
                            &work.state,
                            &candidate.member,
                            &candidate.coordinator,
                            member,
                            coordinator,
                            now,
                        );
                        register_response_carrier(
                            work, &attempt, &candidate, &permit, &published, current, now,
                        );
                    },
                );
                let tag = if diagnostic_pair.is_some() {
                    "verified_pair_callback_reached"
                } else {
                    "verified_pair_rejected"
                };
                response_diag_local!("complete_request", tag, work.diagnostic_message_id);
            })
            .await;
    }

    pub(crate) async fn complete_response_delivery<S>(&self, app: &S, path: &Path)
    where
        S: ResponseCompletionState + Clone + Send + Sync + 'static,
    {
        let Some(work) = self.take_response_source(path) else {
            response_diag!("complete_delivery", "source_work_absent", None::<Uuid>);
            return;
        };
        let app = S::clone(app);
        crate::config::sessions_persistence::run_owned_persist_core(async move {
            Self::complete_response_request(&app, &work).await;
            let now = std::time::Instant::now();
            let id = work.diagnostic_message_id;
            work.state.settle_terminal(&work.target, &work.key, now);
            response_diag!(
                "complete_delivery",
                "ordinary_terminal_settlement_invoked",
                id
            );
            let Some(context) = work.return_context else {
                response_diag!("complete_delivery", "return_context_absent", id);
                return;
            };
            let Some((member, coordinator)) = work.return_routes else {
                let _ = work.state.settle_return_terminal(&context, now);
                response_diag!("complete_delivery", "return_routes_absent", id);
                return;
            };
            let manager = app.pty_sessions().read().await.clone();
            let pty = app.pty_routes().clone();
            let settings = app.pty_settings().read().await;
            work.state.apply_settings(
                settings.response_close_enabled,
                settings.response_close_idle_seconds,
                now,
            );
            let success = manager
                .with_response_close_facts(|current| {
                    let pair = with_verified_response_pair(
                        current,
                        &pty,
                        &work.state,
                        &member,
                        &coordinator,
                        |member_row, coordinator_row| {
                            let now = std::time::Instant::now();
                            publish_pair_facts(
                                &work.state,
                                &member,
                                &coordinator,
                                member_row,
                                coordinator_row,
                                now,
                            );
                            let proof = crate::pty::manager::ReturnDeliveryProof {
                                context: context.clone(),
                            };
                            response_diag_result!(
                                work.state.observe_return_success(proof, now),
                                "observe_return_success",
                                id
                            )
                            .is_ok()
                        },
                    );
                    let tag = if pair.is_some() {
                        "verified_pair_reached"
                    } else {
                        "verified_pair_rejected"
                    };
                    response_diag!("complete_delivery", tag, id);
                    pair.unwrap_or(false)
                })
                .await;
            if !success {
                let _ = work.state.settle_return_terminal(&context, now);
            }
        })
        .await;
    }

    pub(crate) async fn admit_response_source<S: ResponseAdmissionState + ?Sized>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        authenticated: bool,
        content: &str,
    ) -> Option<ResponseWakeWork> {
        let msg_id = Uuid::parse_str(&msg.id).ok();
        let entry_tag = if authenticated {
            "entry_authenticated_input_true"
        } else {
            "entry_authenticated_input_false"
        };
        response_diag_local!("admit_source", entry_tag, msg_id);
        let state = response_diag_option_local!(
            app.response_tracker(),
            "admit_source",
            "tracker_missing",
            msg_id
        )?
        .clone();
        let digest = crate::phone::types::sha256_hex(content.as_bytes());
        match reuse_response_source(
            &self
                .response_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            path,
            &state,
            &msg.to,
            &digest,
            msg_id,
        ) {
            ReuseSource::Missing => {}
            ReuseSource::Conflict => return None,
            ReuseSource::Reused(previous) => return Some(*previous),
        }
        let key = format!("fs:{}:{}", path.to_string_lossy(), msg.id);
        let mut work = reserve_response_work(&state, msg, key, digest)?;
        let auth_tag = if authenticated {
            "authenticated_input_true"
        } else {
            "authenticated_input_false"
        };
        response_diag_local!("admit_source", auth_tag, msg_id);
        let lease = if authenticated {
            admit_authenticated_return(app, msg, &state, &work).await
        } else {
            None
        };
        let mut sources = self
            .response_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match reuse_response_source(&sources, path, &state, &msg.to, &work.digest, msg_id) {
            ReuseSource::Missing => {}
            ReuseSource::Conflict => {
                drop(sources);
                drop(lease);
                return None;
            }
            ReuseSource::Reused(previous) => {
                drop(sources);
                drop(lease);
                return Some(*previous);
            }
        }
        if let Some((mut lease, member, coordinator)) = lease {
            match state.finish_return_lease(&mut lease) {
                ReturnLeasePublish::WithContext => {
                    work.return_context = Some(lease.context().clone());
                    work.return_routes = Some((member, coordinator));
                }
                ReturnLeasePublish::ContextFree => {}
                ReturnLeasePublish::AlreadyPublished | ReturnLeasePublish::Denied => return None,
            }
        }
        let ctx_tag = if work.return_context.is_some() {
            "return_context_present"
        } else {
            "return_context_absent"
        };
        response_diag_local!("admit_source", ctx_tag, work.diagnostic_message_id);
        sources.insert(path.to_path_buf(), work.clone());
        Some(work)
    }

    pub fn new(messages: Arc<crate::config::injected_messages::MessageWarnings>) -> Self {
        let (wake_outcomes_tx, wake_outcomes_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            messages,
            host_pty_slots: Arc::new(tokio::sync::Semaphore::new(HOST_PTY_CORE_LIMIT)),
            poll_interval: std::time::Duration::from_secs(3),
            retry_tracker: HashMap::new(),
            response_sources: Arc::new(Mutex::new(HashMap::new())),
            codex_clear_source: None,
            clear_reservation: None,
            snapshot_scanner: crate::phone::terminal_snapshot::SnapshotMailboxScanner::default(),
            live_claims: std::collections::HashSet::new(),
            wake_lanes: Arc::new(crate::phone::wake_lanes::WakeLanes::default()),
            wake_workers: tokio::task::JoinSet::new(),
            wake_outcomes_tx,
            wake_outcomes_rx,
            #[cfg(test)]
            test_hooks: None,
            #[cfg(test)]
            clear_observation_probe: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn new_with_test_hooks(test_hooks: MailboxTestHooks) -> Self {
        let messages = Arc::new(crate::config::injected_messages::MessageWarnings::new());
        let (wake_outcomes_tx, wake_outcomes_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            messages,
            host_pty_slots: Arc::new(tokio::sync::Semaphore::new(HOST_PTY_CORE_LIMIT)),
            poll_interval: std::time::Duration::from_secs(3),
            retry_tracker: HashMap::new(),
            response_sources: Arc::new(Mutex::new(HashMap::new())),
            codex_clear_source: None,
            clear_reservation: None,
            snapshot_scanner: crate::phone::terminal_snapshot::SnapshotMailboxScanner::default(),
            live_claims: std::collections::HashSet::new(),
            wake_lanes: Arc::new(crate::phone::wake_lanes::WakeLanes::default()),
            wake_workers: tokio::task::JoinSet::new(),
            wake_outcomes_tx,
            wake_outcomes_rx,
            test_hooks: Some(test_hooks),
            clear_observation_probe: None,
        }
    }

    /// (G2) A poller for the delivery tail only. Field-by-field and
    /// NEVER via `Self::new()` or struct-update over it: `new()` constructs the
    /// registering `SnapshotMailboxScanner::default()`, which writes itself
    /// into the process-global shutdown-owner slot and would leave the
    /// long-lived poller's scanner tasks unsealed and undrained at shutdown
    /// (a separate issue tracks the pre-existing dispatcher case).
    pub(crate) fn delivery_only(
        messages: Arc<crate::config::injected_messages::MessageWarnings>,
    ) -> Self {
        let (wake_outcomes_tx, wake_outcomes_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            messages,
            host_pty_slots: Arc::new(tokio::sync::Semaphore::new(HOST_PTY_CORE_LIMIT)),
            poll_interval: std::time::Duration::from_secs(3),
            retry_tracker: HashMap::new(),
            response_sources: Arc::new(Mutex::new(HashMap::new())),
            codex_clear_source: None,
            clear_reservation: None,
            snapshot_scanner:
                crate::phone::terminal_snapshot::SnapshotMailboxScanner::delivery_only(),
            live_claims: std::collections::HashSet::new(),
            wake_lanes: Arc::new(crate::phone::wake_lanes::WakeLanes::default()),
            wake_workers: tokio::task::JoinSet::new(),
            wake_outcomes_tx,
            wake_outcomes_rx,
            #[cfg(test)]
            test_hooks: None,
            #[cfg(test)]
            clear_observation_probe: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn delivery_only_for_tests() -> Self {
        Self::delivery_only(Arc::new(
            crate::config::injected_messages::MessageWarnings::new(),
        ))
    }
}

fn lock_response_candidate<'a>(
    work: &ResponseWakeWork,
    attempt: &'a ResponseCandidateAttempt,
) -> Option<std::sync::MutexGuard<'a, Option<ResponseRequestCandidate>>> {
    let Ok(candidate_guard) = attempt.candidate.lock() else {
        work.state.fail_closed();
        response_diag_local!(
            "complete_request",
            "candidate_lock_poisoned",
            work.diagnostic_message_id
        );
        return None;
    };
    if !attempt.armed.load(std::sync::atomic::Ordering::Acquire) {
        response_diag_local!(
            "complete_request",
            "attempt_disarmed",
            work.diagnostic_message_id
        );
        return None;
    }
    Some(candidate_guard)
}

fn prepare_current_response(
    current: &crate::session::manager::CarrierSnapshot,
    msg: &OutboxMessage,
    work: &ResponseWakeWork,
    member_identity: (Uuid, Uuid),
    coordinator_identity: (Uuid, Uuid),
    roots: Vec<String>,
) -> Option<PreparedResponseRequest> {
    let member = response_diag_option_local!(
        current.rows.iter().find(|row| {
            row.id == member_identity.0
                && row.token == member_identity.1
                && !current.pending_ids.contains(&row.id)
        }),
        "prepare",
        "current_member_absent_or_pending",
        Uuid::parse_str(&msg.id).ok()
    )?;
    let coordinator = response_diag_option_local!(
        current.rows.iter().find(|row| {
            row.id == coordinator_identity.0
                && row.token == coordinator_identity.1
                && !current.pending_ids.contains(&row.id)
        }),
        "prepare",
        "current_coordinator_absent_or_pending",
        Uuid::parse_str(&msg.id).ok()
    )?;
    let route = |row: &Session, target: &str| {
        Some(ResponseRouteIdentity {
            target: target.to_owned(),
            session_id: row.id,
            token: row.token,
            generation: response_diag_option_local!(
                work.state.generation(row.id),
                "prepare",
                "route_generation_absent",
                Uuid::parse_str(&msg.id).ok()
            )?,
            carrier_version: *response_diag_option_local!(
                current.versions.get(&row.id),
                "prepare",
                "carrier_version_absent",
                Uuid::parse_str(&msg.id).ok()
            )?,
            backend: row.backend_kind,
        })
    };
    let prepared = PreparedResponseRequest {
        member: route(member, &msg.to)?,
        coordinator: route(coordinator, &msg.from)?,
        roots,
    };
    response_diag_local!("prepare", "prepared", Uuid::parse_str(&msg.id).ok());
    Some(prepared)
}

fn response_request_candidate(
    work: &ResponseWakeWork,
) -> Option<(Arc<ResponseCandidateAttempt>, ResponseRequestCandidate)> {
    let attempt = {
        match work.attempt.lock() {
            Ok(attempt) => attempt.clone(),
            Err(_) => {
                response_diag_local!(
                    "complete_request",
                    "attempt_lock_error",
                    work.diagnostic_message_id
                );
                None
            }
        }
    };
    let Some(attempt) = attempt else {
        response_diag_local!(
            "complete_request",
            "attempt_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    let candidate = {
        match attempt.candidate.lock() {
            Ok(candidate) => candidate.clone(),
            Err(_) => {
                response_diag_local!(
                    "complete_request",
                    "candidate_lock_error",
                    work.diagnostic_message_id
                );
                None
            }
        }
    };
    let Some(candidate) = candidate else {
        response_diag_local!(
            "complete_request",
            "candidate_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    Some((attempt, candidate))
}

fn register_response_carrier(
    work: &ResponseWakeWork,
    attempt: &ResponseCandidateAttempt,
    candidate: &ResponseRequestCandidate,
    permit: &crate::session::manager::CarrierMutationPermit,
    published: &crate::config::sessions_persistence::PublishedCarrier,
    current: &crate::session::manager::CarrierSnapshot,
    now: std::time::Instant,
) {
    let mut diagnostic_callback_reached = false;
    let registered = crate::config::sessions_persistence::register_published_carrier(
        permit,
        published,
        current,
        |_| {
            response_diag_debug_only(|| {
                diagnostic_callback_reached = true;
            });
            response_diag_local!(
                "complete_request",
                "register_published_carrier_callback_reached",
                work.diagnostic_message_id
            );
            response_diag_result_local!(
                work.state.register_request(
                    crate::pty::manager::ResponseDeliveryProof {
                        context: candidate.context.clone(),
                        member: candidate.member.clone(),
                        coordinator: candidate.coordinator.clone(),
                        published_carrier_version: published.version,
                    },
                    now,
                ),
                "register_request",
                work.diagnostic_message_id
            )
            .ok()
        },
    );
    response_diag_local!(
        "complete_request",
        if registered.is_some() {
            "published_registration_some"
        } else {
            "published_registration_none"
        },
        work.diagnostic_message_id
    );
    response_diag_local!(
        "complete_request",
        if diagnostic_callback_reached {
            "register_published_callback_reached"
        } else {
            "register_published_callback_not_reached"
        },
        work.diagnostic_message_id
    );
    if registered.is_some() {
        let remembered = crate::session::selection::remember_response_close_registration(
            crate::session::selection::ResponseCloseRegistration {
                diagnostic_last_poll_outcome: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                tracker: work.state.clone(),
                member: candidate.member.clone(),
                coordinator: candidate.coordinator.clone(),
                carrier: published.clone(),
            },
        );
        response_diag_local!(
            "complete_request",
            if remembered {
                "remember_true"
            } else {
                "remember_false"
            },
            work.diagnostic_message_id
        );
        if !remembered {
            work.state.fail_closed();
        }
        response_diag_local!("complete_request", "disarm", work.diagnostic_message_id);
        attempt
            .armed
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

fn reserve_response_work(
    state: &crate::pty::manager::ResponseCloseState,
    msg: &OutboxMessage,
    key: String,
    digest: String,
) -> Option<ResponseWakeWork> {
    let mut admission = match response_diag_result_local!(
        state.reserve_work(&msg.to, &key),
        "reserve_work",
        Uuid::parse_str(&msg.id).ok()
    ) {
        Ok(admission) => admission,
        Err(_) => {
            state.fail_closed();
            response_diag_local!(
                "admit_source",
                "reserve_work_error",
                Uuid::parse_str(&msg.id).ok()
            );
            return None;
        }
    };
    if response_diag_result_local!(
        admission.accept_durable(&digest),
        "accept_durable",
        Uuid::parse_str(&msg.id).ok()
    )
    .is_err()
    {
        state.fail_closed();
        response_diag_local!(
            "admit_source",
            "accept_durable_error",
            Uuid::parse_str(&msg.id).ok()
        );
        return None;
    }
    drop(admission);
    response_diag_local!(
        "admit_source",
        "response_work_created",
        Uuid::parse_str(&msg.id).ok()
    );
    let work = ResponseWakeWork {
        diagnostic_message_id: if log::log_enabled!(
            target: "agentscommander_lib::response_close_diag",
            log::Level::Debug
        ) {
            Uuid::parse_str(&msg.id).ok()
        } else {
            None
        },
        state: state.clone(),
        target: msg.to.clone(),
        key,
        digest,
        attempt: Arc::default(),
        return_context: None,
        return_routes: None,
        delivery_context: None,
    };
    Some(work)
}

type ObservedResponseReturn = (
    PendingReturnLease,
    Session,
    ResponseRouteIdentity,
    ResponseRouteIdentity,
);
type AdmittedReturnLease = (
    PendingReturnLease,
    ResponseRouteIdentity,
    ResponseRouteIdentity,
);

fn publish_pair_facts(
    state: &crate::pty::manager::ResponseCloseState,
    member: &ResponseRouteIdentity,
    coordinator: &ResponseRouteIdentity,
    member_row: &Session,
    coordinator_row: &Session,
    now: std::time::Instant,
) {
    state.publish_manager_facts(
        member.clone(),
        true,
        crate::session::session::is_working(member_row),
        now,
    );
    state.publish_manager_facts(
        coordinator.clone(),
        false,
        crate::session::session::is_working(coordinator_row),
        now,
    );
}

enum ReuseSource {
    Missing,
    Conflict,
    Reused(Box<ResponseWakeWork>),
}

fn reuse_response_source(
    sources: &HashMap<std::path::PathBuf, ResponseWakeWork>,
    path: &Path,
    state: &crate::pty::manager::ResponseCloseState,
    target: &str,
    digest: &str,
    msg_id: Option<Uuid>,
) -> ReuseSource {
    let Some(previous) = sources.get(path).cloned() else {
        return ReuseSource::Missing;
    };
    if previous.digest != digest || previous.target != target {
        state.fail_closed();
        response_diag_local!("admit_source", "replay_identity_conflict", msg_id);
        return ReuseSource::Conflict;
    }
    response_diag_local!("admit_source", "replay_reused", msg_id);
    ReuseSource::Reused(Box::new(previous))
}

async fn admit_authenticated_return<S: ResponseAdmissionState + ?Sized>(
    app: &S,
    msg: &OutboxMessage,
    state: &crate::pty::manager::ResponseCloseState,
    work: &ResponseWakeWork,
) -> Option<AdmittedReturnLease> {
    let settings = app.pty_settings().read().await;
    state.apply_settings(
        settings.response_close_enabled,
        settings.response_close_idle_seconds,
        std::time::Instant::now(),
    );
    let coordinator = teams::verified_wg_coordinator_target(&msg.to, &settings.project_paths);
    drop(settings);
    let same_room = msg.from.rsplit_once('/').map(|(room, _)| room)
        == msg.to.rsplit_once('/').map(|(room, _)| room);
    response_diag_debug_only(|| {
        let id = Uuid::parse_str(&msg.id).ok();
        if coordinator.is_none() {
            response_diag_local!("admit_source", "configured_coordinator_absent", id);
        }
        if !same_room {
            response_diag_local!("admit_source", "cross_room", id);
        }
    });
    if coordinator.is_none() || !same_room {
        return None;
    }
    let manager = app.pty_sessions().read().await.clone();
    let token = msg.token.as_deref().and_then(|t| Uuid::parse_str(t).ok());
    let (lease, row, member, coordinator) = manager
        .with_response_close_facts(|snap| {
            observe_response_return(app, msg, state, work, snap, token)
        })
        .await?;
    let backend = app
        .pty_routes()
        .lock()
        .ok()
        .map(|pty| pty.backend_for_kind(member.backend));
    let settings = app.pty_settings().read().await;
    let helpers = settings.response_close_helper_patterns(row.agent_id.as_deref());
    drop(settings);
    let observed =
        probe_detached_work(backend, member.clone(), coordinator.clone(), row, helpers).await;
    let _ = state.note_detached_work(lease.work_mark(), observed, "admission");
    Some((lease, member, coordinator))
}

fn observe_response_return<S: ResponseAdmissionState + ?Sized>(
    app: &S,
    msg: &OutboxMessage,
    state: &crate::pty::manager::ResponseCloseState,
    work: &ResponseWakeWork,
    snapshot: &crate::session::manager::CarrierSnapshot,
    token: Option<Uuid>,
) -> Option<ObservedResponseReturn> {
    let msg_id = Uuid::parse_str(&msg.id).ok();
    let (member, member_row) = route::response_return_route(snapshot, state, msg, &msg.from)?;
    let (coordinator, coordinator_row) =
        route::response_return_route(snapshot, state, msg, &msg.to)?;
    if member.backend != SessionBackendKind::LocalProcess
        || member_row.is_coordinator
        || member_row.is_root_agent
        || member_row.agent_kind.is_none()
        || token != Some(member.token)
        || !coordinator_row.is_coordinator
        || coordinator_row.is_root_agent
    {
        response_diag_local!("admit_source", "role_or_token_or_backend", msg_id);
        return None;
    }
    let pty = app.pty_routes().clone();
    let pair = with_verified_response_pair(
        snapshot,
        &pty,
        state,
        &member,
        &coordinator,
        |member_row, coordinator_row| {
            let now = std::time::Instant::now();
            publish_pair_facts(
                state,
                &member,
                &coordinator,
                member_row,
                coordinator_row,
                now,
            );
            let lease = response_diag_result_local!(
                state.admit_return_guarded(
                    &member,
                    &coordinator,
                    work.key.clone(),
                    work.digest.clone(),
                    now,
                ),
                "admit_return",
                msg_id
            )
            .ok()?;
            Some((lease, member_row.clone()))
        },
    );
    let tag = if pair.is_some() {
        "verified_pair_callback_reached"
    } else {
        "verified_pair_rejected"
    };
    response_diag_local!("admit_source", tag, msg_id);
    pair.flatten()
        .map(|(lease, row)| (lease, row, member, coordinator))
}

async fn publish_response_carrier<S: ResponseCompletionState + ?Sized>(
    app: &S,
    work: &ResponseWakeWork,
    candidate: &ResponseRequestCandidate,
    manager: &crate::session::manager::SessionManager,
    dir: std::path::PathBuf,
    roots: Vec<String>,
) -> Option<crate::config::sessions_persistence::PublishedCarrier> {
    let initial = if let Some(coordinator) = app.response_selection() {
        let Some(exclusion) = coordinator.restore_mint_exclusion() else {
            response_diag_local!(
                "complete_request",
                "restore_exclusion_missing",
                work.diagnostic_message_id
            );
            return None;
        };
        candidate.initial.clone().with_restore_exclusion(exclusion)
    } else {
        candidate.initial.clone()
    };
    let published =
        crate::config::sessions_persistence::persist_initial_carrier(manager, dir, roots, initial)
            .await;
    response_diag_debug_only(|| {
        let outcome = match &published {
            Err(_) => "persist_initial_carrier_error",
            Ok(None) => "persist_initial_carrier_none",
            Ok(Some(_)) => "persist_initial_carrier_confirmed",
        };
        response_diag_local!("complete_request", outcome, work.diagnostic_message_id);
    });
    let Ok(Some(published)) = published else {
        response_diag_local!(
            "complete_request",
            "published_not_confirmed",
            work.diagnostic_message_id
        );
        return None;
    };
    Some(published)
}

#[cfg(test)]
mod tests;
