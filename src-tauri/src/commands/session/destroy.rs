//! Session destroy: legacy destroy transaction, root retention and manual close helpers.
//! Routes destroy requests through `SelectionCoordinator`, retires each carrier, tears down
//! Telegram, resource group and PTY, then commits removals or retained-exited root rows and
//! picks a selection fallback. Also counts working members for coordinator close.
//! Owns no state; conditional response closes are in the `response_close` submodule.

use crate::app_state::DetachedSessionsState;
use crate::commands::session::create::{purge_session_side_state, reset_substantive_input};
#[cfg(test)]
use crate::commands::session::restart_reader_seam;
use crate::config::coordinator_clocks::{ClockEntry, CoordinatorClocksState};
use crate::config::settings::SettingsState;
use crate::pty::manager::PtyManager;
use crate::resource_monitor::registry::termination::CleanupFailure;
use crate::resource_monitor::ResourceMonitorState;
use crate::session::manager::acquire_carrier_mutation_permit;
use crate::session::manager::CommitDecision;
use crate::session::manager::LifecycleMutations;
use crate::session::manager::SessionManager;
use crate::session::selection::response_close::{DiscardHold, ResponseEffectOwner};
use crate::session::selection::CriticalAdmissionOutcome;
use crate::session::selection::SelectionCoordinator;
use crate::session::selection::SelectionTransaction;
use crate::session::session::SessionStatus;
use crate::telegram::manager::TelegramBridgeState;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri::Emitter;
use tauri::Manager;
use uuid::Uuid;
mod response_close;
#[cfg(test)]
pub(crate) use response_close::detach_response_close_telegram;
pub(crate) use response_close::execute_owned_response_close;
pub(crate) use response_close::reconcile_response_closes;
pub(crate) use response_close::DestroyCompletion;
use response_close::ResponseCloseDisposition;

pub(crate) async fn destroy_one_legacy_session<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    request: &DestroyRequest,
    before: &crate::session::manager::ManagerAggregateSnapshot,
    session_id: uuid::Uuid,
    outcome: &mut DestroyOutcome,
    mutations: &mut LifecycleMutations,
    retained_marked: &mut std::collections::HashSet<uuid::Uuid>,
) {
    let Some(existing) = before
        .sessions
        .iter()
        .find(|session| session.id == session_id)
        .cloned()
    else {
        outcome
            .failed
            .push((session_id, "Session not found".to_string()));
        return;
    };
    {
        let tracker = transaction
            .app()
            .state::<Arc<Mutex<PtyManager>>>()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .response_close_state();
        let permit = acquire_carrier_mutation_permit().await;
        tracker.invalidate_manager_row(session_id, std::time::Instant::now());
        if !crate::config::sessions_persistence::retire_carrier_for_discard(&permit, session_id) {
            let recovered = if matches!(
                request.source,
                DestructionSource::ManualClose | DestructionSource::ExplicitDiscard
            ) {
                recover_quiescent_closing(transaction.app(), &permit, session_id)
            } else {
                Err(DiscardHold::NotExplicitDiscard)
            };
            if let Err(hold) = recovered {
                log::warn!(
                    target: "agentscommander_lib::response_close_diag",
                    "stage=discard_recovery outcome=held reason={} session={session_id}",
                    hold.code()
                );
                log_discard_veto(transaction.app(), &permit, session_id);
                outcome
                    .failed
                    .push((session_id, "response_close_deferred".to_owned()));
                return;
            }
        }
        crate::session::selection::forget_response_close_registration(session_id);
    }
    if let Err(error) =
        teardown_legacy_destroy_runtime(transaction, session_id, &request.source).await
    {
        outcome.failed.push((session_id, error));
        return;
    }

    #[cfg(test)]
    restart_reader_seam::hit_after_old_release(&format!("destroy:{session_id}")).await;

    if !request.force_destroy_root
        && (existing.is_root_agent
            || crate::config::root_agent::root_agent_path_requires_protection(
                &existing.working_directory,
            ))
    {
        mutations.set_detached_intent(session_id, false);
        if !matches!(existing.status, SessionStatus::Exited(_)) {
            mutations.mark_exited(session_id, 0);
            retained_marked.insert(session_id);
        }
        outcome.retained_exited_ids.push(session_id);
    } else {
        mutations.remove(session_id);
        outcome.destroyed_ids.push(session_id);
    }
}

fn closing_owner_for_discard<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: Uuid,
) -> Result<Arc<ResponseEffectOwner>, DiscardHold> {
    let owners = app
        .try_state::<crate::app_state::AppOwners>()
        .and_then(|state| state.response_effects.snapshot())
        .ok_or(DiscardHold::OwnerUnavailable)?;
    let tracker = app
        .try_state::<crate::pty::manager::ResponseCloseState>()
        .ok_or(DiscardHold::OwnerUnavailable)?;
    let owner = owners
        .into_iter()
        .find(|owner| owner.registration().member.session_id == id)
        .ok_or(DiscardHold::OwnerUnavailable)?;
    let registration = owner.registration();
    let binding = owner.ticket().committed_binding();
    let carrier = &registration.carrier;
    if binding.member == registration.member
        && carrier.session_id == id
        && carrier.token == binding.member.token
        && carrier.target == binding.member.target
        && registration.tracker.same_state(&tracker)
    {
        Ok(owner)
    } else {
        Err(DiscardHold::OwnerIdentityMismatch)
    }
}

/// Runs under the discard's carrier permit, so no settlement can race.
fn recover_quiescent_closing<R: tauri::Runtime>(
    app: &AppHandle<R>,
    permit: &crate::session::manager::CarrierMutationPermit,
    id: Uuid,
) -> Result<(), DiscardHold> {
    let owner = closing_owner_for_discard(app, id)?;
    owner.discard_quiescence()?;
    let registration = owner.registration();
    if !registration
        .tracker
        .discarded_close_is_current(owner.ticket())
    {
        return Err(DiscardHold::TrackerCloseMismatch);
    }
    if !crate::config::sessions_persistence::retire_closing_carrier_for_discard(
        permit,
        &registration.carrier,
    ) {
        return Err(DiscardHold::CarrierRetireRejected);
    }
    let binding = owner.ticket().committed_binding();
    if registration
        .tracker
        .retire_discarded_close(owner.ticket())
        .is_err()
    {
        log::warn!(
            target: "agentscommander_lib::response_close_diag",
            "stage=discard_recovery outcome=residual reason=tracker_retire_failed session={id}"
        );
    }
    if response_close::response_effect_owners(app)
        .remove(id)
        .is_err()
    {
        log::warn!(
            target: "agentscommander_lib::response_close_diag",
            "stage=discard_recovery outcome=residual reason=owner_remove_failed session={id}"
        );
    }
    log::warn!(
        target: "agentscommander_lib::response_close_diag",
        "stage=discard_recovery outcome=retired session={id} close_nonce={} generation={}",
        binding.close_nonce,
        binding.member.generation
    );
    Ok(())
}

fn diagnostic_value<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |value| value.to_string())
}

pub(crate) fn log_discard_veto<R: tauri::Runtime>(
    app: &AppHandle<R>,
    permit: &crate::session::manager::CarrierMutationPermit,
    id: Uuid,
) {
    use crate::config::sessions_persistence::{observe_discard_veto, DiscardVetoReason};
    // This returns owned data and drops all lower locks before consulting owners.
    let observations: Vec<crate::config::sessions_persistence::DiscardVetoObservation> =
        observe_discard_veto(permit, id);
    let owners = app
        .try_state::<crate::app_state::AppOwners>()
        .and_then(|state| state.response_effects.snapshot());
    let tracker = app.try_state::<crate::pty::manager::ResponseCloseState>();
    for observed in observations {
        let mut owner_reason = "owner_unavailable";
        let mut close_nonce = None;
        let mut generation = None;
        let mut recorded_terminal = None;
        let mut quiescence = None;
        if observed.reason == DiscardVetoReason::ProtectionClosing {
            let owner = owners.as_ref().and_then(|owners| {
                owners.iter().find(|owner| {
                    Some(owner.registration().member.session_id) == observed.protected_session
                })
            });
            if let Some(owner) = owner {
                let registration = owner.registration();
                let binding = owner.ticket().committed_binding();
                let carrier = &registration.carrier;
                if binding.member == registration.member
                    && observed.protected_session == Some(carrier.session_id)
                    && observed.token == Some(binding.member.token)
                    && observed.token == Some(carrier.token)
                    && observed.target.as_ref() == Some(&binding.member.target)
                    && observed.target.as_ref() == Some(&carrier.target)
                    && observed.protection_nonce == Some(carrier.nonce)
                    && tracker
                        .as_ref()
                        .is_some_and(|t| registration.tracker.same_state(t))
                {
                    close_nonce = Some(binding.close_nonce);
                    generation = Some(binding.member.generation);
                    recorded_terminal = owner.diagnostic_terminal();
                    quiescence = Some(match owner.discard_quiescence() {
                        Ok(()) => "quiescent",
                        Err(hold) => hold.code(),
                    });
                    owner_reason = if recorded_terminal.is_some() {
                        "observed"
                    } else {
                        "owner_record_unreadable"
                    };
                } else {
                    owner_reason = "owner_identity_mismatch";
                }
            }
        }
        log::warn!(
            target: "agentscommander_lib::response_close_diag",
            "stage=discard_veto reason={} session={} protected_session={} target={} \
             phase={} protection_nonce={} epoch={} version={} owner_reason={} \
             close_nonce={} generation={} recorded_terminal={} quiescence={} \
             owner_nonce={} previous={} replacement={}",
            observed.reason.code(), observed.session,
            diagnostic_value(observed.protected_session),
            diagnostic_value(observed.target), diagnostic_value(observed.phase),
            diagnostic_value(observed.protection_nonce),
            diagnostic_value(observed.epoch), diagnostic_value(observed.version), owner_reason,
            diagnostic_value(close_nonce), diagnostic_value(generation),
            diagnostic_value(recorded_terminal), diagnostic_value(quiescence),
            diagnostic_value(observed.owner_nonce),
            diagnostic_value(observed.previous), diagnostic_value(observed.replacement)
        );
    }
}

pub(crate) fn emit_destroy_telegram_detached<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
) -> Result<(), String> {
    crate::web::event_broadcast::broadcast_all_r_result(
        app,
        "telegram_bridge_detached",
        &serde_json::json!({ "sessionId": session_id.to_string() }),
    )
}

pub(crate) async fn teardown_legacy_destroy_runtime<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    session_id: uuid::Uuid,
    source: &DestructionSource,
) -> Result<(), String> {
    {
        let detached = transaction.app().state::<DetachedSessionsState>();
        detached
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&session_id);
    }

    let bridge_shutdown = {
        let telegram = transaction.app().state::<TelegramBridgeState>();
        let mut telegram = telegram.lock().await;
        if telegram.has_bridge(session_id) {
            telegram.detach(session_id).ok()
        } else {
            None
        }
    };
    if let Some(shutdown) = bridge_shutdown {
        transaction
            .manager()
            .await
            .set_telegram_bot_id(session_id, None)
            .await;
        if let Err(error) = emit_destroy_telegram_detached(transaction.app(), session_id) {
            log::warn!(
                "[session] telegram detach publication failed session={session_id} \
                 source={source:?}: {error}"
            );
        }
        shutdown.spawn_wait_or_abort();
    }

    let resource_monitor = transaction
        .app()
        .state::<Arc<ResourceMonitorState>>()
        .inner()
        .clone();
    if resource_monitor.has_registered_group(session_id) {
        {
            let pty = transaction.app().state::<Arc<Mutex<PtyManager>>>();
            pty.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .publish_stop_witness(session_id, "session-destroy");
        }
        cleanup_destroy_group(resource_monitor, session_id, source).await?;
    }

    // The std-Mutex guard from this `let` initializer is dropped at the `;`
    // before `runtime_snapshot` re-locks the same pty Mutex below. Moving this
    // into an `if let`/`match` scrutinee or an inner blocking block would hold
    // the guard across that re-lock and re-introduce the re-entrant std-Mutex
    // deadlock fixed in resource_monitor (§1295).
    let kill_result = transaction
        .app()
        .state::<Arc<Mutex<PtyManager>>>()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .kill(session_id);
    let still_has_pty = transaction.runtime_snapshot(session_id).has_pty;
    if let Err(error) = kill_result {
        if still_has_pty {
            return Err(error.to_string());
        }
        log::warn!(
            "[session] teardown reported an error after PTY loss session={session_id} \
             source={source:?}: {error}"
        );
    }
    Ok(())
}

pub use crate::session::selection::DestructionSource;
pub(crate) use crate::session::selection::{DestroyOutcome, DestroyRequest};

pub async fn destroy_session_inner<R: tauri::Runtime>(
    app: &AppHandle<R>,
    uuid: Uuid,
) -> Result<(), String> {
    destroy_sessions_with_source(app, vec![uuid], DestructionSource::ManualClose, false)
        .await?
        .into_single_result(uuid)
}

async fn cleanup_destroy_group(
    monitor: Arc<ResourceMonitorState>,
    session_id: Uuid,
    source: &DestructionSource,
) -> Result<(), String> {
    match tokio::task::spawn_blocking(move || {
        monitor.kill_group_diagnostic(
            session_id,
            crate::resource_monitor::ResourceKillReason::SessionDestroy,
        )
    })
    .await
    {
        Ok(Ok(result)) => {
            if result.quarantined {
                log::warn!(
                    "[session] resource cleanup quarantined session={} source={:?}: {}",
                    session_id,
                    source,
                    result.message
                );
            }
        }
        Ok(Err(CleanupFailure::EvidenceVeto { result, .. })) => {
            return Err(result.message);
        }
        Ok(Err(CleanupFailure::Ordinary(error))) => log::warn!(
            "[session] resource cleanup failed session={} source={:?}: {}",
            session_id,
            source,
            error
        ),
        Err(error) => log::warn!(
            "[session] resource cleanup task failed session={} source={:?}: {}",
            session_id,
            source,
            error
        ),
    }
    Ok(())
}

pub(crate) async fn background_destroy_session_inner<R: tauri::Runtime>(
    app: &AppHandle<R>,
    uuid: Uuid,
) -> Result<(), String> {
    let coordinator = app
        .try_state::<SelectionCoordinator>()
        .ok_or_else(|| "selectionCoordinatorUnavailable".to_string())?;
    match coordinator.background_destroy(uuid).await? {
        CriticalAdmissionOutcome::Completed(outcome) => outcome.into_single_result(uuid),
        CriticalAdmissionOutcome::AlreadyPending => Ok(()),
    }
}

pub(crate) async fn destroy_sessions_with_source<R: tauri::Runtime>(
    app: &AppHandle<R>,
    ids: Vec<Uuid>,
    source: DestructionSource,
    force_destroy_root: bool,
) -> Result<DestroyOutcome, String> {
    let coordinator = app
        .try_state::<SelectionCoordinator>()
        .ok_or_else(|| "selectionCoordinatorUnavailable".to_string())?;
    coordinator
        .destroy(DestroyRequest {
            ids,
            source,
            force_destroy_root,
        })
        .await
}

pub(crate) async fn execute_response_close_transaction<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    ticket: crate::pty::manager::ResponseCloseTicket,
) -> Result<ResponseCloseDisposition, String> {
    let id = ticket.committed_binding().member.session_id;
    execute_destroy_transaction_common(
        transaction,
        DestroyRequest {
            ids: vec![id],
            source: DestructionSource::BackgroundCleanup,
            force_destroy_root: false,
        },
        Some(ticket),
    )
    .await
    .map(|completion| match completion {
        DestroyCompletion::Response(disposition) => disposition,
        DestroyCompletion::Legacy(_) => {
            unreachable!("conditional close selected the response core")
        }
    })
}

async fn publish_legacy_destroy_outcome<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    source: &DestructionSource,
    outcome: &DestroyOutcome,
    committed: &crate::session::manager::CommitResult,
    retained_marked: &std::collections::HashSet<uuid::Uuid>,
) {
    for session_id in outcome
        .destroyed_ids
        .iter()
        .chain(outcome.retained_exited_ids.iter())
        .copied()
    {
        transaction.publish_destroyed(session_id);
        let label = format!("terminal-{}", session_id.to_string().replace('-', ""));
        if let Some(window) = transaction.app().get_webview_window(&label) {
            if let Err(error) = window.destroy() {
                log::warn!(
                    target: "agentscommander_lib::commands::session",
                    "[session] detached window destroy failed session={} source={:?}: {}",
                    session_id,
                    source,
                    error
                );
            }
        }
        reset_substantive_input(transaction.app(), session_id);
    }

    // #1171 - a SEPARATE loop over `destroyed_ids` only, rather than a membership test inside
    // the loop above. That loop iterates `destroyed_ids.chain(retained_exited_ids)`, so a
    // `contains` check would be O(n squared) and, worse, would express a business rule as a
    // condition inside a loop that does something else. A separate loop makes "destroyed only"
    // structural.
    //
    // Root-agent sessions retained as `Exited` are deliberately NOT purged: they stay in the
    // manager and their row is still in the list, so their post-mortem view still has a place
    // to be shown.
    for session_id in outcome.destroyed_ids.iter().copied() {
        purge_session_side_state(transaction.app(), session_id);
        // #2232 phase 4 section 5: destroy releases **both** demands, which
        // cancels the reader and closes the session's `CaptureRegistry` entry.
        crate::commands::telegram::release_all_reader_demands(transaction.app(), session_id).await;
    }

    for row in committed
        .changed_rows
        .iter()
        .filter(|row| Uuid::parse_str(&row.id).is_ok_and(|id| retained_marked.contains(&id)))
    {
        transaction.publish_created(row);
    }
    for session_id in &committed.cleared_raise_hand_ids {
        transaction.publish_communication_cleared(*session_id);
    }
    if let Some(selection) = committed.selection.as_ref() {
        transaction.publish_selection(selection);
    }
}

pub(crate) async fn execute_destroy_transaction<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    request: DestroyRequest,
) -> Result<DestroyOutcome, String> {
    match execute_destroy_transaction_common(transaction, request, None).await? {
        DestroyCompletion::Legacy(outcome) => Ok(outcome),
        DestroyCompletion::Response(_) => unreachable!("legacy destroy selected its original core"),
    }
}

fn planned_destroy_ids(ids: &[Uuid]) -> std::collections::HashSet<Uuid> {
    ids.iter().copied().collect()
}

/// First live fallback for a manual close, skipping planned, exited, detached and PTY-less
/// candidates with the same diagnostics as before.
async fn manual_close_fallback_decision<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    planned: &std::collections::HashSet<Uuid>,
) -> CommitDecision {
    let final_snapshot = transaction.aggregate_snapshot().await;
    let mut fallback = None;
    for candidate_id in &final_snapshot.order {
        let Some(candidate) = final_snapshot
            .sessions
            .iter()
            .find(|candidate| candidate.id == *candidate_id)
        else {
            continue;
        };
        if planned.contains(&candidate.id) {
            log::info!(
                "[selection] fallback candidate={} status={:?} hasPty=false \
                 detached=false excluded=true reason=plannedForDestruction",
                candidate.id,
                candidate.status
            );
            continue;
        }
        if matches!(candidate.status, SessionStatus::Exited(_)) {
            log::info!(
                "[selection] fallback candidate={} status={:?} hasPty=false \
                 detached=false excluded=false reason=exited",
                candidate.id,
                candidate.status
            );
            continue;
        }
        let runtime = transaction.runtime_snapshot(candidate.id);
        if runtime.detached {
            log::info!(
                "[selection] fallback candidate={} status={:?} hasPty={} detached=true \
                 excluded=false reason=detached",
                candidate.id,
                candidate.status,
                runtime.has_pty
            );
            continue;
        }
        if !runtime.has_pty {
            log::info!(
                "[selection] fallback candidate={} status={:?} hasPty=false \
                 detached=false excluded=false reason=missingPty",
                candidate.id,
                candidate.status
            );
            continue;
        }
        fallback = transaction.live_decision(candidate.id);
        if fallback.is_some() {
            break;
        }
    }
    fallback.unwrap_or(CommitDecision::Clear)
}

pub(crate) async fn execute_destroy_transaction_common<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    request: DestroyRequest,
    response_ticket: Option<crate::pty::manager::ResponseCloseTicket>,
) -> Result<DestroyCompletion, String> {
    if let Some(ticket) = response_ticket {
        return execute_owned_response_close(transaction, ticket)
            .await
            .map(DestroyCompletion::Response);
    }
    let planned = planned_destroy_ids(&request.ids);
    let before = transaction.aggregate_snapshot().await;
    let selected_id = before.selection.id();
    let mut outcome = DestroyOutcome::default();
    let mut mutations = LifecycleMutations::default();
    let mut retained_marked = std::collections::HashSet::new();

    for session_id in request.ids.iter().copied() {
        destroy_one_legacy_session(
            transaction,
            &request,
            &before,
            session_id,
            &mut outcome,
            &mut mutations,
            &mut retained_marked,
        )
        .await;
    }

    let selected_was_torn_down = selected_id.is_some_and(|selected| outcome.succeeded(selected));
    let decision = if selected_was_torn_down {
        match request.source {
            DestructionSource::ManualClose => {
                manual_close_fallback_decision(transaction, &planned).await
            }
            DestructionSource::AutoClose
            | DestructionSource::SpawnRollback
            | DestructionSource::BackgroundCleanup
            | DestructionSource::ExplicitDiscard => CommitDecision::Clear,
        }
    } else {
        CommitDecision::Keep
    };

    let committed = transaction
        .commit(decision, request.source.cause(), mutations)
        .await?;
    if !outcome.destroyed_ids.is_empty() || !outcome.retained_exited_ids.is_empty() {
        transaction
            .persist(request.source.selection_source(), selected_id)
            .await;
    }

    publish_legacy_destroy_outcome(
        transaction,
        &request.source,
        &outcome,
        &committed,
        &retained_marked,
    )
    .await;

    Ok(DestroyCompletion::Legacy(outcome))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoordinatorCloseOutcome {
    /// true if the close was performed; false if confirmation is required first.
    pub closed: bool,
    /// number of live, working (not `waiting_for_input`) team members; only
    /// meaningful when `closed == false`.
    pub working_count: usize,
}

/// Count LIVE team members that are working (not `waiting_for_input`). Pure so
/// the working-gate rule is unit-testable without a live app, mirroring how
/// `auto_close.rs` extracts `team_is_closeable`. A member counts only when it is
/// both live (PTY-backed) and not waiting for input.
pub(crate) fn count_working_members(
    members: &[(bool /*live*/, bool /*waiting_for_input*/)],
) -> usize {
    members
        .iter()
        .filter(|(live, waiting)| *live && !*waiting)
        .count()
}

pub(crate) struct CoordinatorClosePlan {
    pub(crate) fqn: String,
    pub(crate) cascade: bool,
    pub(crate) live_ids: Vec<Uuid>,
}

pub(crate) enum PreparedCoordinatorClose {
    NeedsConfirmation(usize),
    Ready(CoordinatorClosePlan),
}

pub(crate) async fn coordinator_cascade_close_enabled<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<bool, String> {
    let settings = app
        .try_state::<SettingsState>()
        .ok_or_else(|| "Settings state is unavailable".to_string())?;
    let enabled = settings
        .current_read()
        .await
        .map_err(|error| error.to_string())?
        .coordinator_cascade_close_enabled;
    Ok(enabled)
}

pub(crate) async fn prepare_coordinator_close_plan<R: tauri::Runtime>(
    app: &AppHandle<R>,
    uuid: Uuid,
    cwd: &str,
    confirmed: bool,
) -> Result<PreparedCoordinatorClose, String> {
    prepare_coordinator_close_plan_for_target(app, Some(uuid), cwd, confirmed).await
}

pub(crate) async fn prepare_coordinator_close_plan_for_target<R: tauri::Runtime>(
    app: &AppHandle<R>,
    coordinator_id: Option<Uuid>,
    cwd: &str,
    confirmed: bool,
) -> Result<PreparedCoordinatorClose, String> {
    let session_mgr = app
        .try_state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .ok_or_else(|| "Session manager is unavailable".to_string())?;
    let pty_mgr = app
        .try_state::<Arc<Mutex<PtyManager>>>()
        .ok_or_else(|| "PTY manager is unavailable".to_string())?;
    let fqn = crate::config::teams::agent_fqn_from_path(cwd);
    let team_key = match fqn.rsplit_once('/') {
        Some((team, _agent)) => team.to_string(),
        None => String::new(),
    };

    let cascade = coordinator_cascade_close_enabled(app).await?;

    let live_ids: Vec<Uuid> = {
        let mgr = session_mgr.read().await;
        let members = mgr.agent_team_members().await;
        let pm = pty_mgr
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        members
            .into_iter()
            .filter(|(mid, tk)| {
                let team_matches = if cfg!(windows) {
                    tk.eq_ignore_ascii_case(&team_key)
                } else {
                    *tk == team_key
                };
                Some(*mid) != coordinator_id
                    && !team_key.is_empty()
                    && team_matches
                    && pm.has_session(*mid)
            })
            .map(|(mid, _)| mid)
            .collect()
    };

    if cascade && !confirmed {
        let mgr = session_mgr.read().await;
        let mut member_states: Vec<(bool, bool)> = Vec::with_capacity(live_ids.len());
        for mid in &live_ids {
            let waiting = mgr
                .get_session(*mid)
                .await
                .is_none_or(|s| s.waiting_for_input);
            member_states.push((true, waiting));
        }
        let working_count = count_working_members(&member_states);
        if working_count > 0 {
            return Ok(PreparedCoordinatorClose::NeedsConfirmation(working_count));
        }
    }

    Ok(PreparedCoordinatorClose::Ready(CoordinatorClosePlan {
        fqn,
        cascade,
        live_ids,
    }))
}

pub(crate) fn record_coordinator_manual_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    fqn: &str,
    cwd: &str,
) {
    let _ = record_coordinator_manual_close_with_save(
        app,
        fqn,
        cwd,
        false,
        crate::config::coordinator_clocks::save_map,
    );
}

pub(crate) fn record_coordinator_manual_close_with_save<R, F>(
    app: &AppHandle<R>,
    fqn: &str,
    cwd: &str,
    also_mark_start_fresh: bool,
    save_clocks: F,
) -> Option<String>
where
    R: tauri::Runtime,
    F: FnOnce(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    let clocks = app.try_state::<CoordinatorClocksState>()?;
    let now = chrono::Utc::now();
    let (newly_manual, snapshot) = {
        let mut guard = clocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if also_mark_start_fresh {
            guard.mark_start_fresh(fqn, now);
        }
        let newly_manual = guard.mark_manually_closed(fqn, now);
        let snapshot = guard.snapshot();
        (newly_manual, snapshot)
    };
    if newly_manual {
        let _ = app.emit(
            "coordinator_manual_close_changed",
            serde_json::json!({
                "replicaPath": cwd,
                "manuallyClosedAt": now.to_rfc3339(),
            }),
        );
        let _ = app.emit(
            "coordinator_auto_close_changed",
            serde_json::json!({ "replicaPath": cwd, "autoClosedAt": null }),
        );
    }
    if let Err(e) = save_clocks(&snapshot) {
        log::warn!("[manual-close] clocks save failed: {e}");
        return Some(format!("Failed to save coordinator clocks: {e}"));
    }
    None
}

pub(crate) async fn execute_manual_coordinator_destroy<R: tauri::Runtime>(
    app: &AppHandle<R>,
    coordinator_id: Uuid,
    member_ids: Vec<Uuid>,
    cascade: bool,
) -> Result<DestroyOutcome, String> {
    let mut planned_ids = if cascade { member_ids } else { Vec::new() };
    planned_ids.push(coordinator_id);
    let outcome =
        destroy_sessions_with_source(app, planned_ids, DestructionSource::ManualClose, false)
            .await?;
    for (failed_id, error) in &outcome.failed {
        if *failed_id != coordinator_id {
            log::warn!(
                "[manual-close] member destroy {} failed: {}",
                &failed_id.to_string()[..8],
                error
            );
        }
    }
    outcome.clone().into_single_result(coordinator_id)?;
    Ok(outcome)
}

pub(crate) async fn execute_manual_members_destroy<R: tauri::Runtime>(
    app: &AppHandle<R>,
    member_ids: Vec<Uuid>,
) -> Result<DestroyOutcome, String> {
    if member_ids.is_empty() {
        return Ok(DestroyOutcome::default());
    }
    let outcome =
        destroy_sessions_with_source(app, member_ids, DestructionSource::ManualClose, false)
            .await?;
    for (failed_id, error) in &outcome.failed {
        log::warn!(
            "[manual-close] member destroy {} failed: {}",
            &failed_id.to_string()[..8],
            error
        );
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests;
