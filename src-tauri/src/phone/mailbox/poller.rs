//! Mailbox poller core: the `MailboxPoller` struct with retry, claim and wake lane state.
//! Collects project refresh requests and delivers claimed wakes within `WAKE_DELIVERY_DEADLINE`.
//! Reserves response requests and defines owned peer wake types such as `OwnedPeerWakeStep`.
//! Evaluates the purge gate (`PurgeGatePeer`, `PurgeDecision`) and reads BOM-tolerant text.
//! Most delivery logic lives in sibling modules that extend `MailboxPoller`.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::handoff::release_wake_claim;
use super::notice::{
    canonical_project_refresh_path, project_refresh_priority, ProjectRefreshEventPayload,
    ProjectRefreshPollBatch, ResolvedWakeAgentCommand, RetryState, WakeDeliveryOrigin,
};
#[cfg(test)]
use super::pty_claim::MailboxTestHooks;
use super::pty_claim::{
    current_response_row, ResponseCandidateAttempt, ResponseRequestCandidate, ResponseWakeWork,
};
use super::refresh::ProjectRefreshRequest;
#[cfg(test)]
use super::tests::ClearObservationProbe;
use crate::filesystem::phone_mailbox as mailbox_disk;
use crate::phone::mailbox::host::MailboxHost;
use crate::phone::mailbox::pty_observation::WakeDeliveryState;
use crate::phone::mailbox::response_observation::ResponseCompletionState;
use crate::phone::types::OutboxMessage;
use crate::pty::backend::SessionBackendKind;
use crate::pty::manager::PtyManager;
use crate::session::session::Session;
use crate::session::session::SessionCommunicationKind;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use uuid::Uuid;

pub(crate) fn collect_project_refresh_requests(requests_dir: &Path) -> ProjectRefreshPollBatch {
    if !mailbox_disk::mailbox_path_is_dir(requests_dir) {
        return ProjectRefreshPollBatch::default();
    }

    let mut entries: Vec<PathBuf> = match mailbox_disk::mailbox_directory_paths(requests_dir) {
        Ok(rd) => rd.filter_map(Result::ok).collect(),
        Err(e) => {
            log::warn!("[project-refresh-requests] Failed to read {requests_dir:?}: {e}");
            return ProjectRefreshPollBatch::default();
        }
    };
    entries.sort();

    let mut batch = ProjectRefreshPollBatch::default();
    let mut selected_by_project: HashMap<String, (u8, ProjectRefreshEventPayload)> = HashMap::new();
    let mut project_order: Vec<String> = Vec::new();

    for path in entries {
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("json") {
            continue;
        }

        let content = match read_text_bom_tolerant(&path) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("[project-refresh-requests] Failed to read {path:?}: {e}");
                continue;
            }
        };

        let mut request: ProjectRefreshRequest = match serde_json::from_str(&content) {
            Ok(r) => r,
            Err(e) => {
                log::warn!("[project-refresh-requests] Failed to parse {path:?}: {e}");
                let _ = mailbox_disk::remove_mailbox_artifact(&path);
                continue;
            }
        };

        let canonical_project_path = canonical_project_refresh_path(&request.project_path);
        request.project_path = canonical_project_path.clone();
        batch.processed_paths.push(path);

        let priority = project_refresh_priority(&request.reason);
        let payload = ProjectRefreshEventPayload {
            id: request.id,
            project_path: request.project_path,
            changed_path: request.changed_path,
            changed_name: request.changed_name,
            reason: request.reason,
        };

        match selected_by_project.get(&canonical_project_path) {
            Some((existing_priority, _)) if *existing_priority <= priority => {}
            Some(_) => {
                selected_by_project.insert(canonical_project_path, (priority, payload));
            }
            None => {
                project_order.push(canonical_project_path.clone());
                selected_by_project.insert(canonical_project_path, (priority, payload));
            }
        }
    }

    for project_path in project_order {
        if let Some((_, payload)) = selected_by_project.remove(&project_path) {
            batch.payloads.push(payload);
        }
    }

    batch
}

/// #3263 - a claimed wake that never ends still holds its lane, worker slot and claim.
pub(crate) const WAKE_DELIVERY_DEADLINE: Duration = Duration::from_secs(300);
pub(crate) const ERR_WAKE_DELIVERY_TIMEOUT: &str = "wake delivery timed out";

pub(super) type WakeDeadline = (tokio::time::Instant, Duration);

impl MailboxPoller {
    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "The timeout override belongs to the test poller"
        )
    )]
    pub(super) fn wake_deadline(&self) -> WakeDeadline {
        #[cfg(test)]
        let duration = self
            .test_hooks
            .as_ref()
            .and_then(|hooks| *hooks.wake_delivery_deadline.lock().unwrap())
            .unwrap_or(WAKE_DELIVERY_DEADLINE);
        #[cfg(not(test))]
        let duration = WAKE_DELIVERY_DEADLINE;
        (tokio::time::Instant::now() + duration, duration)
    }
}

fn wake_end(msg: &OutboxMessage, duration: Duration, shutdown: bool) -> String {
    let error = if shutdown {
        "wake replacement cancelled: stage=shutdown".into()
    } else {
        format!(
            "{ERR_WAKE_DELIVERY_TIMEOUT}: stage=deadline after {}s",
            duration.as_secs()
        )
    };
    log_wake_ended_without_input(&msg.id, &msg.to, None, &error);
    error
}

pub(super) struct ReplacementWait<'a> {
    pub msg: &'a OutboxMessage,
    pub deadline: WakeDeadline,
    pub shutdown: Option<tokio_util::sync::CancellationToken>,
    pub delay: Duration,
    pub source: Option<(
        crate::session::create_contracts::OwnedReplacementCreateRequest,
        crate::path_identity::VerifiedPathIdentity,
    )>,
}

impl ReplacementWait<'_> {
    pub fn check(&self) -> Result<(), String> {
        let shutdown = self.shutdown.as_ref().is_some_and(|s| s.is_cancelled());
        if shutdown || tokio::time::Instant::now() >= self.deadline.0 {
            return Err(wake_end(self.msg, self.deadline.1, shutdown));
        }
        Ok(())
    }

    pub async fn run<T>(&self, future: impl std::future::Future<Output = T>) -> Result<T, String> {
        self.check()?;
        let cancelled = async {
            match &self.shutdown {
                Some(token) => token.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = cancelled => Err(wake_end(self.msg, self.deadline.1, true)),
            _ = tokio::time::sleep_until(self.deadline.0) =>
                Err(wake_end(self.msg, self.deadline.1, false)),
            value = future => Ok(value),
        }
    }

    pub async fn pause(&mut self, reason: &str) -> Result<(), String> {
        if self.delay == Duration::from_millis(500) {
            log::debug!(
                "[mailbox] replacement pause message={} reason={reason}",
                self.msg.id
            );
        }
        self.run(tokio::time::sleep(self.delay)).await?;
        self.check()?;
        self.delay = (self.delay * 2).min(Duration::from_secs(2));
        Ok(())
    }
}

/// #3263 - bounds the waiter only; a detached owned core keeps running.
async fn deliver_within_deadline<S: MailboxHost>(
    delivery: &MailboxPoller,
    app: &S,
    validated: &ValidatedWake,
) -> Result<OutboxMessage, String> {
    let deadline = delivery.wake_deadline();
    #[cfg(test)]
    if delivery
        .test_hooks
        .as_ref()
        .is_some_and(|h| h.replacement.lock().unwrap().slow_worker)
    {
        tokio::time::advance(Duration::from_millis(500)).await;
    }
    let delivered = delivery.deliver_validated_wake(app, validated, false, Some(deadline));
    match tokio::time::timeout_at(deadline.0, delivered).await {
        Ok(result) => result,
        Err(_elapsed) => Err(wake_end(&validated.message, deadline.1, false)),
    }
}

/// (#1399) The detached delivery tail: deliver, archive on success, and on
/// any failure rename the claim back before the outcome is sent, so by the
/// time the scanner drains it the origin path is valid again and the
/// retry/reject block sees a real file.
pub(crate) async fn deliver_claimed_wake<S: MailboxHost>(
    delivery: &MailboxPoller,
    app: &S,
    claim: &Path,
    origin: &Path,
    validated: &ValidatedWake,
) -> Result<(), String> {
    #[cfg(test)]
    if let Some(probe) = &delivery.clear_observation_probe {
        probe.enter(delivery).await;
    }
    let _candidate_disposal = validated
        .response
        .as_ref()
        .map(ResponseWakeWork::candidate_disposal);
    match deliver_within_deadline(delivery, app, validated).await {
        // `claim.parent()` is the outbox dir, so delivered/ is derived exactly
        // as it is today and the destination still comes from `msg.id`. The
        // delivered JSON carries the receipt annotation (#1635-2 D4).
        Ok(annotated) => match delivery.move_to_delivered(app, claim, &annotated).await {
            Ok(()) => Ok(()),
            Err(error) => {
                release_wake_claim(claim, origin);
                Err(error)
            }
        },
        Err(error) => {
            if delivery.is_terminal_clear_error(&validated.message, &error) {
                if let Err(publication) = delivery
                    .reject_message(claim, &validated.message, &error)
                    .await
                {
                    log::warn!("[mailbox] terminal clear reason {error}; rejection: {publication}");
                    release_wake_claim(claim, origin);
                }
                return Err(error);
            }
            release_wake_claim(claim, origin);
            Err(error)
        }
    }
}

impl MailboxPoller {
    pub(crate) fn begin_clear_observation(&self) {
        if let Some(reservation) = &self.clear_reservation {
            reservation.begin_observation();
        }
    }

    pub(crate) fn is_terminal_clear_error(&self, msg: &OutboxMessage, error: &str) -> bool {
        self.codex_clear_source.is_some()
            && msg.command.as_deref() == Some("clear")
            && (error.starts_with("codex_clear_failed:")
                || error.starts_with("codex_clear_execution_error:"))
    }

    pub(crate) fn active_terminal_snapshot_shutdown_owner(
    ) -> Option<crate::phone::terminal_snapshot::SnapshotScannerShutdownOwner> {
        crate::phone::terminal_snapshot::SnapshotScannerShutdownOwner::active()
    }
}

pub(crate) struct PreparedResponseRequest {
    pub(crate) member: crate::pty::manager::ResponseRouteIdentity,
    pub(crate) coordinator: crate::pty::manager::ResponseRouteIdentity,
    pub(crate) roots: Vec<String>,
}

pub(crate) fn reserve_response_request_at_write<
    S: WakeDeliveryState + ResponseCompletionState + ?Sized,
>(
    app: &S,
    current: &crate::session::manager::CarrierSnapshot,
    session: &Session,
    prepared: &PreparedResponseRequest,
    work: &ResponseWakeWork,
    attempt: &Arc<ResponseCandidateAttempt>,
) {
    if !attempt.armed.load(std::sync::atomic::Ordering::Acquire) {
        response_diag_local!(
            "prewrite_reserve",
            "attempt_disarmed",
            work.diagnostic_message_id
        );
        return;
    }
    if app
        .response_selection()
        .is_some_and(|coordinator| coordinator.restore_is_active())
    {
        response_diag_local!(
            "prewrite_reserve",
            "restore_active",
            work.diagnostic_message_id
        );
        return;
    }
    let settings = app.pty_settings().clone();
    let Ok(settings) = settings.try_read_owned() else {
        response_diag_local!(
            "prewrite_reserve",
            "settings_busy",
            work.diagnostic_message_id
        );
        return;
    };
    if settings.project_paths != prepared.roots {
        response_diag_local!(
            "prewrite_reserve",
            "roots_changed",
            work.diagnostic_message_id
        );
        return;
    }
    let Some((member, coordinator)) =
        response_request_participants(current, session, prepared, work)
    else {
        return;
    };
    let pty = app.pty_routes().clone();
    reserve_with_routes(
        &pty,
        &settings,
        prepared,
        work,
        attempt,
        (member, coordinator),
    );
}

/// Verifies the member and coordinator routes, holds the coordinator authority
/// lock and publishes the response-request candidate while that lock is held.
fn reserve_with_routes(
    pty: &Arc<Mutex<PtyManager>>,
    settings: &crate::config::settings::AppSettings,
    prepared: &PreparedResponseRequest,
    work: &ResponseWakeWork,
    attempt: &ResponseCandidateAttempt,
    (member, coordinator): (&Session, &Session),
) {
    let Some(member_route) = response_request_member_route(pty, member, work) else {
        return;
    };
    let Some(replica) = member_route.saved_replica() else {
        return;
    };
    let Ok(coordinator_route) = PtyManager::snapshot_route_proof(pty, coordinator.id) else {
        response_diag_local!(
            "prewrite_reserve",
            "coordinator_route_missing",
            work.diagnostic_message_id
        );
        return;
    };
    let Ok(authority) = PtyManager::authority_route_proof(pty, coordinator.id) else {
        response_diag_local!(
            "prewrite_reserve",
            "coordinator_authority_missing",
            work.diagnostic_message_id
        );
        return;
    };
    let Ok(_coordinator_guard) = authority.lock_verified(
        coordinator.backend_kind,
        coordinator_route.saved_cwd(),
        coordinator_route.saved_replica(),
    ) else {
        response_diag_local!(
            "prewrite_reserve",
            "authority_lock_rejected",
            work.diagnostic_message_id
        );
        return;
    };
    if coordinator_route.backend_kind() != coordinator.backend_kind
        || !crate::path_identity::verify_directory(std::path::Path::new(
            &coordinator.working_directory,
        ))
        .is_ok_and(|actual| {
            crate::path_identity::same_object(&actual, coordinator_route.saved_cwd())
        })
        || work.state.generation(member.id) != Some(prepared.member.generation)
        || work.state.generation(coordinator.id) != Some(prepared.coordinator.generation)
    {
        response_diag_local!(
            "prewrite_reserve",
            "coordinator_route_or_generation_mismatch",
            work.diagnostic_message_id
        );
        return;
    }
    publish_response_request_candidate(
        prepared,
        work,
        attempt,
        member,
        coordinator,
        replica,
        settings,
    );
}

fn response_request_member_route(
    pty: &Arc<Mutex<PtyManager>>,
    member: &Session,
    work: &ResponseWakeWork,
) -> Option<crate::pty::manager::PtySnapshotRouteProof> {
    let Ok(member_route) = PtyManager::snapshot_route_proof(pty, member.id) else {
        response_diag_local!(
            "prewrite_reserve",
            "member_route_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    let Some(replica) = member_route.saved_replica() else {
        response_diag_local!(
            "prewrite_reserve",
            "member_replica_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    if member_route.backend_kind() != SessionBackendKind::LocalProcess
        || !crate::path_identity::verify_directory(std::path::Path::new(&member.working_directory))
            .is_ok_and(|actual| {
                crate::path_identity::same_object(&actual, member_route.saved_cwd())
            })
        || !member_route.matches_requester_route(
            member.backend_kind,
            member_route.saved_cwd(),
            Some(replica),
        )
    {
        response_diag_local!(
            "prewrite_reserve",
            "member_route_mismatch",
            work.diagnostic_message_id
        );
        return None;
    }
    Some(member_route)
}

fn response_request_participants<'a>(
    current: &'a crate::session::manager::CarrierSnapshot,
    session: &Session,
    prepared: &PreparedResponseRequest,
    work: &ResponseWakeWork,
) -> Option<(&'a Session, &'a Session)> {
    let Some(member) = current_response_row(current, &prepared.member) else {
        response_diag_local!(
            "prewrite_reserve",
            "current_member_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    let Some(coordinator) = current_response_row(current, &prepared.coordinator) else {
        response_diag_local!(
            "prewrite_reserve",
            "current_coordinator_missing",
            work.diagnostic_message_id
        );
        return None;
    };
    if session.id != member.id
        || member.backend_kind != SessionBackendKind::LocalProcess
        || member.is_coordinator
        || member.is_root_agent
        || member.agent_kind.is_none()
        || member
            .communication
            .as_ref()
            .is_some_and(|communication| communication.kind == SessionCommunicationKind::CoManaged)
        || !coordinator.is_coordinator
        || coordinator.is_root_agent
    {
        response_diag_local!(
            "prewrite_reserve",
            "role_or_backend_or_communication",
            work.diagnostic_message_id
        );
        return None;
    }
    Some((member, coordinator))
}

// The caller retains the settings read lock and coordinator authority guard
// throughout publication and candidate reservation.
fn publish_response_request_candidate(
    prepared: &PreparedResponseRequest,
    work: &ResponseWakeWork,
    attempt: &ResponseCandidateAttempt,
    member: &Session,
    coordinator: &Session,
    replica: &crate::path_identity::VerifiedPathIdentity,
    settings: &crate::config::settings::AppSettings,
) {
    let now = std::time::Instant::now();
    work.state.apply_settings(
        settings.response_close_enabled,
        settings.response_close_idle_seconds,
        now,
    );
    work.state.publish_manager_facts(
        prepared.member.clone(),
        true,
        crate::session::session::is_working(member),
        now,
    );
    work.state.publish_manager_facts(
        prepared.coordinator.clone(),
        false,
        crate::session::session::is_working(coordinator),
        now,
    );
    let Ok(mut candidate) = attempt.candidate.lock() else {
        work.state.fail_closed();
        response_diag_local!(
            "prewrite_reserve",
            "candidate_lock_poisoned",
            work.diagnostic_message_id
        );
        return;
    };
    if !attempt.armed.load(std::sync::atomic::Ordering::Acquire) {
        response_diag_local!(
            "prewrite_reserve",
            "attempt_disarmed_after_lock",
            work.diagnostic_message_id
        );
        return;
    }
    let Ok(context) = response_diag_result_local!(
        work.state.reserve_policy_candidate(
            prepared.member.clone(),
            prepared.coordinator.clone(),
            work.key.clone(),
            work.digest.clone(),
            now,
        ),
        "reserve_policy",
        work.diagnostic_message_id
    ) else {
        response_diag_local!(
            "prewrite_reserve",
            "reserve_policy_error",
            work.diagnostic_message_id
        );
        return;
    };

    *candidate = Some(ResponseRequestCandidate {
        context,
        member: prepared.member.clone(),
        coordinator: prepared.coordinator.clone(),
        initial: crate::config::sessions_persistence::InitialCarrierIntent::new(
            prepared.member.target.clone(),
            member.id,
            member.token,
            prepared.member.carrier_version,
            replica.canonical_path.clone(),
        ),
    });
    response_diag_local!(
        "prewrite_reserve",
        "candidate_created",
        work.diagnostic_message_id
    );
}

pub(crate) struct ValidatedWake {
    pub(crate) message: OutboxMessage,
    pub(crate) response: Option<ResponseWakeWork>,
}

// Local stage payloads carry the existing facts and fallback ownership only.
// A handled rejection remains terminal even when its archival result is Ok.
pub(crate) type OutboxStage<T = ()> = Result<std::ops::ControlFlow<Result<(), String>, T>, String>;

pub(crate) type OutboxAuthenticationFacts = (bool, bool, bool, bool, bool);

pub(crate) type PeerWakeFallback = (
    bool,
    Option<Uuid>,
    Option<String>,
    Option<crate::session::session::SessionCommunication>,
);

pub(crate) type SpawnedPeerWake = (
    Uuid,
    Option<crate::config::agent_command::AgentSpawnCommand>,
    ResolvedWakeAgentCommand,
);

#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the owned delivered message and its existing receipt ownership"
)]
pub(crate) enum OwnedPeerWakeStep {
    Delivered(OutboxMessage),
    Relist,
    Retained(RetainedExit),
}

/// #3263 - an owned wake that ends without writing input; the error is counted and retried.
pub(crate) const ERR_WAKE_RETAINED: &str = "wake retained without input";

pub(crate) struct RetainedExit {
    pub(crate) stage: &'static str,
    pub(crate) session: Option<Uuid>,
}

impl RetainedExit {
    pub(crate) fn step(stage: &'static str, session: Option<Uuid>) -> OwnedPeerWakeStep {
        OwnedPeerWakeStep::Retained(Self { stage, session })
    }
}

pub(crate) fn log_wake_ended_without_input(
    message_id: &str,
    target: &str,
    session: Option<Uuid>,
    reason: &str,
) {
    let session = session.map_or_else(|| "unknown".to_string(), |id| id.to_string());
    log::warn!(
        "[mailbox] #3263 wake ended without input message={} target={} session={} reason={}",
        message_id,
        target,
        session,
        reason
    );
}

pub(crate) struct OwnedPeerWakeExecution {
    pub(crate) message: OutboxMessage,
    pub(crate) delivery: (WakeDeliveryOrigin, bool),
    pub(crate) response: Option<ResponseWakeWork>,
    pub(crate) flags_present: bool,
    pub(crate) request: crate::session::create_contracts::OwnedReplacementCreateRequest,
    pub(crate) resolved_command: ResolvedWakeAgentCommand,
    pub(crate) continuation: crate::session::selection::OwnedReplacementContinuation,
    pub(crate) gate: Arc<crate::api::message_store::PtyInputTargetGate>,
    pub(crate) exact: Option<crate::api::message_store::PtyInputTargetGuard>,
    pub(crate) stripe: Option<crate::api::message_store::PtyInputStripeGuard>,
}

pub(crate) struct OwnedPeerTarget {
    pub(crate) continuation: crate::session::selection::OwnedReplacementContinuation,
    pub(crate) gate: Arc<crate::api::message_store::PtyInputTargetGate>,
    pub(crate) exact: crate::api::message_store::PtyInputTargetGuard,
    pub(crate) stripe: crate::api::message_store::PtyInputStripeGuard,
    pub(crate) physical: crate::path_identity::VerifiedPathIdentity,
}

pub(crate) fn owned_replacement_launch_recipe(
    request: &crate::session::create_contracts::OwnedReplacementCreateRequest,
) -> serde_json::Value {
    let configured = request.resolved_spawn.as_ref().map(|spawn| {
        let seed = spawn.seed.as_ref().map(|seed| {
            serde_json::json!({
                "dest": seed.dest,
                "candidates": seed.candidates.iter().map(|candidate| serde_json::json!({
                    "tier": format!("{:?}", candidate.tier),
                    "os": candidate.os_specific, "path": candidate.path,
                })).collect::<Vec<_>>(),
                "replicaRoot": seed.context.replica_root,
                "rootKind": format!("{:?}", seed.context.root_kind),
                "acRoot": seed.context.ac_root, "matrixRoot": seed.context.matrix_root,
                "warning": seed.config_dir_warning,
            })
        });
        serde_json::json!({
            "shell": spawn.shell, "args": spawn.shell_args,
            "agentEnv": spawn.agent_env, "profileEnv": spawn.profile_env,
            "generatedEnv": spawn.generated_env, "childEnv": spawn.child_env,
            "removeEnv": spawn.env_remove_keys, "codexHome": spawn.effective_codex_home,
            "requestedProfile": spawn.profile_resolution.requested_profile,
            "effectiveProfile": spawn.profile_resolution.effective_profile,
            "fallbackChain": spawn.profile_resolution.fallback_chain,
            "fallbackApplied": spawn.profile_resolution.fallback_applied,
            "profileHash": spawn.profile_content_hash,
            "trustedId": spawn.trusted_agent_id, "trustedLabel": spawn.trusted_agent_label,
            "backend": format!("{:?}", SessionBackendKind::from(&spawn.backend)),
            "matchTier": spawn.match_tier, "originalProfile": spawn.original_profile_letter,
            "seed": seed,
        })
    });
    serde_json::json!({
        "shell": request.shell, "args": request.shell_args, "cwd": request.cwd,
        "name": request.name, "agentId": request.agent_id, "agentLabel": request.agent_label,
        "skipToolingSave": request.skip_tooling_save, "repos": request.git_repos,
        "hostShell": request.host_shell.as_ref().map(|host| (&host.program, &host.args)),
        "configured": configured,
    })
}

pub struct MailboxPoller {
    pub(crate) messages: Arc<crate::config::injected_messages::MessageWarnings>,
    pub(crate) host_pty_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) poll_interval: std::time::Duration,
    pub(crate) retry_tracker: HashMap<PathBuf, RetryState>,
    pub(crate) response_sources: Arc<Mutex<HashMap<PathBuf, ResponseWakeWork>>>,
    pub(crate) codex_clear_source: Option<PathBuf>,
    pub(crate) clear_reservation: Option<Arc<crate::phone::wake_lanes::WakeLaneReservation>>,
    pub(crate) snapshot_scanner: crate::phone::terminal_snapshot::SnapshotMailboxScanner,
    /// (#1399) Claim paths this process has handed off whose outcome has not yet
    /// been successfully settled by `drain_wake_outcomes`. Membership includes
    /// running workers, queued reports, and reports requeued after filesystem
    /// observation or mutation failed. Anything else on disk is unowned.
    pub(crate) live_claims: std::collections::HashSet<PathBuf>,
    /// (#1399) Per-target delivery lanes shared with every spawned worker.
    pub(crate) wake_lanes: Arc<crate::phone::wake_lanes::WakeLanes>,
    pub(crate) wake_workers: tokio::task::JoinSet<()>,
    /// Each owned claim emits at most one report. Admission caps active work at eight;
    /// post-T2 observers retain one claim per recipient until finite outcome drain.
    pub(crate) wake_outcomes_tx: tokio::sync::mpsc::UnboundedSender<(PathBuf, Result<(), String>)>,
    pub(crate) wake_outcomes_rx:
        tokio::sync::mpsc::UnboundedReceiver<(PathBuf, Result<(), String>)>,
    #[cfg(test)]
    pub(crate) test_hooks: Option<MailboxTestHooks>,
    #[cfg(test)]
    pub(crate) clear_observation_probe: Option<Arc<ClearObservationProbe>>,
}

/// (#885) One peer's correlated gate input. Built from the three snapshots
/// (mirror `Vec<SessionInfo>`, `pty_live: HashSet<Uuid>`,
/// `Vec<PurgeReadiness>`) before `evaluate_gate` is called.
#[derive(Debug, Clone)]
pub(crate) struct PurgeGatePeer {
    pub fqn: String,
    pub all_session_ids: Vec<String>,
    pub live: Vec<PurgeGateSession>,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgeGateSession {
    pub session_id: Uuid,
    pub readiness: crate::pty::idle_detector::PurgeReadiness,
    pub mirror_idle: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgeDecision {
    pub passed: bool,
    pub peers: Vec<PurgePeerResult>,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgePeerResult {
    pub fqn: String,
    pub purgeable: bool,
    pub outcome: &'static str,
    pub idle_ms: Option<u128>,
    pub silence_ms: Option<u128>,
    pub watcher_idle: bool,
    pub mirror_idle: bool,
    pub resize_settled: bool,
    pub session_ids: Vec<String>,
}

/// (#885) Pure gate evaluator. Called by both the dry-run and the real path,
/// so a dry-run cannot lie (§3.3). A peer is purgeable iff it has no live
/// sessions (vacuously purgeable) or ALL of its live sessions pass the
/// four-leg test:
///   1. `activity_age >= effective_quiet` (printable silence)
///   2. `watcher_idle` (watcher agreement)
///   3. `mirror_idle` (`SessionManager` agreement)
///   4. `resize_settled` (F-1: activity readings are trustworthy)
pub(crate) fn evaluate_gate(peers: &[PurgeGatePeer], quiet: std::time::Duration) -> PurgeDecision {
    let mut passed = true;
    let mut results = Vec::with_capacity(peers.len());

    for peer in peers {
        let result = evaluate_peer(peer, quiet);
        if !result.purgeable {
            passed = false;
        }
        results.push(result);
    }

    PurgeDecision {
        passed,
        peers: results,
    }
}

fn evaluate_peer(peer: &PurgeGatePeer, quiet: std::time::Duration) -> PurgePeerResult {
    if peer.live.is_empty() {
        return PurgePeerResult {
            fqn: peer.fqn.clone(),
            purgeable: true,
            outcome: "skipped",
            idle_ms: None,
            silence_ms: None,
            watcher_idle: false,
            mirror_idle: true,
            resize_settled: true,
            session_ids: peer.all_session_ids.clone(),
        };
    }

    let mut peer_purgeable = true;
    let mut saw_untracked_failure = false;
    let mut saw_busy_failure = false;
    let mut saw_resize_only_failure = false;
    let mut idle_ms: Option<u128> = None;
    let mut silence_ms: Option<u128> = None;
    let mut watcher_idle = true;
    let mut mirror_idle = true;
    let mut resize_settled = true;

    for session in &peer.live {
        let r = &session.readiness;
        let effective_quiet = quiet.max(r.idle_threshold);
        let m_idle = session.mirror_idle;
        let r_settled = match r.last_resize_age {
            None => true,
            Some(a) => a >= r.resize_grace + effective_quiet,
        };
        let activity_ok = matches!(r.activity_age, Some(a) if a >= effective_quiet);
        let purgeable = activity_ok && r.watcher_idle && m_idle && r_settled;

        if !purgeable {
            peer_purgeable = false;
            if r.activity_age.is_none() {
                saw_untracked_failure = true;
            } else if !r_settled && activity_ok && r.watcher_idle && m_idle {
                saw_resize_only_failure = true;
            } else {
                saw_busy_failure = true;
            }
        }

        if let Some(a) = r.activity_age {
            idle_ms = Some(idle_ms.map_or(a.as_millis(), |m: u128| m.min(a.as_millis())));
        }
        if let Some(s) = r.silence_age {
            silence_ms = Some(silence_ms.map_or(s.as_millis(), |m: u128| m.min(s.as_millis())));
        }
        if !r.watcher_idle {
            watcher_idle = false;
        }
        if !m_idle {
            mirror_idle = false;
        }
        if !r_settled {
            resize_settled = false;
        }
    }

    let failures = (
        saw_untracked_failure,
        saw_busy_failure,
        saw_resize_only_failure,
    );
    let outcome = peer_outcome(peer_purgeable, failures);

    PurgePeerResult {
        fqn: peer.fqn.clone(),
        purgeable: peer_purgeable,
        outcome,
        idle_ms,
        silence_ms,
        watcher_idle,
        mirror_idle,
        resize_settled,
        session_ids: peer.all_session_ids.clone(),
    }
}

// (#885 E-5) Distinguish resize-unsettled from busy, but aggregate
// across all live sessions for the peer. `resize_unsettled` is only
// honest when resize is the sole failing leg for every failing live
// session. Unknown liveness is more important than either diagnostic.
fn peer_outcome(peer_purgeable: bool, failures: (bool, bool, bool)) -> &'static str {
    let (saw_untracked_failure, saw_busy_failure, saw_resize_only_failure) = failures;
    if peer_purgeable {
        "skipped"
    } else if saw_untracked_failure {
        "untracked"
    } else if saw_busy_failure {
        "busy"
    } else if saw_resize_only_failure {
        "resize_unsettled"
    } else {
        "busy"
    }
}

#[cfg(test)]
impl Default for MailboxPoller {
    fn default() -> Self {
        Self::new(Arc::new(
            crate::config::injected_messages::MessageWarnings::new(),
        ))
    }
}

/// Read a file as UTF-8 string, tolerant of UTF-8 / UTF-16 LE / UTF-16 BE BOMs.
/// Logs a warning when a BOM is detected so users see which tool is writing
/// odd encoding into outbox / session-requests (typically PowerShell on Windows).
pub(crate) fn read_text_bom_tolerant(path: &Path) -> Result<String, String> {
    let bytes = mailbox_disk::read_mailbox_message(path)
        .map_err(|e| format!("Failed to read file: {e}"))?;

    if bytes.starts_with(&[0xFF, 0xFE]) {
        log::warn!(
            "[bom] UTF-16 LE BOM detected in {path:?} — decoding to UTF-8 (writer should use UTF-8 \
            without BOM)"
        );
        let u16_data: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&u16_data))
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        log::warn!(
            "[bom] UTF-16 BE BOM detected in {path:?} — decoding to UTF-8 (writer should use UTF-8 \
            without BOM)"
        );
        let u16_data: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&u16_data))
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        log::warn!(
            "[bom] UTF-8 BOM detected in {path:?} — stripping (writer should use UTF-8 without BOM)"
        );
        String::from_utf8(bytes[3..].to_vec()).map_err(|e| format!("Invalid UTF-8 after BOM: {e}"))
    } else {
        String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8: {e}"))
    }
}

/// #2786 (C1) - the agent state file beside `config.json` in `target_root`,
/// read through the same guard as the PTY-input `config.json` read: a regular
/// non-symlink file, at most 1 MiB, no duplicate keys. Only a missing file is
/// absence; every other failure is an error the caller propagates.
pub(crate) fn read_guarded_agent_state(
    target_root: &Path,
) -> Result<Option<serde_json::Value>, crate::phone::types::PtyInputReasonCode> {
    use crate::phone::types::PtyInputReasonCode as C;
    let state_path = target_root.join(crate::config::instance_artifacts::CONFIG_STATE_TARGET_NAME);
    if matches!(
        mailbox_disk::mailbox_path_symlink_metadata(&state_path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    ) {
        return Ok(None);
    }
    let (state_bytes, _) = crate::path_identity::read_bounded_regular(&state_path, 1024 * 1024)
        .map_err(|_| C::UnsafePath)?;
    crate::path_identity::parse_json_no_duplicates(&state_bytes)
        .map(Some)
        .map_err(|_| C::UnsupportedProfile)
}
