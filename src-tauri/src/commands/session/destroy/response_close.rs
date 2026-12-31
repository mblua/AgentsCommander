//! Response-close execution: the conditional close of an idle member session.
//! Commits the close against carrier and route proofs, runs the group kill, PTY kill and the
//! auxiliary stages (detach, Telegram, manager commit, persist, readers, window, events), then
//! settles it as dormant or reopened and reconciles pending owners.
//! Effect ownership lives in `session::selection::response_close`; this module drives it.
//! Legacy manual destroy stays in the parent `destroy` module.

use crate::app_state::DetachedSessionsState;
use crate::commands::session::create::reset_substantive_input;
use crate::config::settings::SettingsState;
use crate::pty::backend::SessionBackendKind;
use crate::pty::manager::PtyManager;
use crate::resource_monitor::registry::termination::CleanupFailure;
use crate::resource_monitor::ResourceMonitorState;
use crate::session::manager::acquire_carrier_mutation_permit;
use crate::session::manager::SessionManager;
use crate::session::selection::response_close::ResponseEffectOwner;
use crate::session::selection::response_close::StopLane;
use crate::session::selection::DestroyOutcome;
use crate::session::selection::SelectionSource;
use crate::session::selection::SelectionTransaction;
use crate::session::session::SessionCommunicationKind;
use crate::session::session::SessionStatus;
use crate::telegram::manager::TelegramBridgeState;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri::Manager;
use uuid::Uuid;

pub(crate) fn response_effect_owners<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Arc<crate::session::selection::response_close::ResponseEffectRegistry> {
    app.state::<crate::app_state::AppOwners>()
        .response_effects
        .clone()
}

pub(crate) async fn response_group_effect(
    owner: &Arc<ResponseEffectOwner>,
    monitor: &Arc<ResourceMonitorState>,
) -> Result<Option<()>, CleanupFailure> {
    let id = owner.registration().member.session_id;
    if !monitor.has_registered_group(id) {
        return Ok(Some(()));
    }
    owner.backend().publish_stop_witness(id, "session-destroy");
    let started = owner.start_group_diagnostic(|| {
        let monitor = monitor.clone();
        tokio::task::spawn_blocking(move || {
            monitor.kill_group_diagnostic(
                id,
                crate::resource_monitor::ResourceKillReason::SessionDestroy,
            )
        })
    });
    if started.is_none() {
        return Ok(None);
    }
    std::future::poll_fn(|cx| owner.poll_group_diagnostic(cx, id)).await
}

pub(crate) async fn execute_owned_response_close<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    ticket: crate::pty::manager::ResponseCloseTicket,
) -> Result<ResponseCloseDisposition, String> {
    let transaction = transaction.clone();
    crate::config::sessions_persistence::run_owned_persist_core(async move {
        execute_response_close_core(&transaction, ticket).await
    })
    .await
}

#[derive(Debug)]
pub(crate) enum ResponseCloseDisposition {
    Rejected,
    Dormant,
    Reopened,
    ReconcilePending,
}

pub(crate) enum DestroyCompletion {
    Legacy(DestroyOutcome),
    Response(ResponseCloseDisposition),
}

pub(crate) fn response_close_current_rows<'a>(
    current: &'a crate::session::manager::CarrierSnapshot,
    registration: &crate::session::selection::ResponseCloseRegistration,
) -> Option<(
    &'a crate::session::session::Session,
    &'a crate::session::session::Session,
)> {
    let find = |identity: &crate::pty::manager::ResponseRouteIdentity| {
        current.rows.iter().find(|row| {
            row.id == identity.session_id
                && row.token == identity.token
                && row.backend_kind == identity.backend
                && current.versions.get(&row.id) == Some(&identity.carrier_version)
                && !current.pending_ids.contains(&row.id)
                && !matches!(row.status, SessionStatus::Exited(_))
        })
    };
    let member = find(&registration.member)?;
    let coordinator = find(&registration.coordinator)?;
    if member.backend_kind != SessionBackendKind::LocalProcess
        || member.is_coordinator
        || member.is_root_agent
        || member.agent_kind.is_none()
        || !coordinator.is_coordinator
        || coordinator.is_root_agent
        || member
            .communication
            .as_ref()
            .is_some_and(|communication| communication.kind == SessionCommunicationKind::CoManaged)
    {
        return None;
    }
    Some((member, coordinator))
}

type ResponseCloseRouteProofs = (
    crate::pty::manager::PtySnapshotRouteProof,
    crate::pty::manager::PtySnapshotRouteProof,
    crate::pty::manager::PtyAuthorityRouteProof,
    crate::pty::manager::PtyAuthorityRouteProof,
);

/// Snapshot and authority proofs for both sessions, in the original lookup order.
fn response_close_route_proofs(
    pty: &Arc<Mutex<PtyManager>>,
    member_id: Uuid,
    coordinator_id: Uuid,
) -> Option<ResponseCloseRouteProofs> {
    let member_route = PtyManager::snapshot_route_proof(pty, member_id).ok()?;
    let coordinator_route = PtyManager::snapshot_route_proof(pty, coordinator_id).ok()?;
    let member_authority = PtyManager::authority_route_proof(pty, member_id).ok()?;
    let coordinator_authority = PtyManager::authority_route_proof(pty, coordinator_id).ok()?;
    Some((
        member_route,
        coordinator_route,
        member_authority,
        coordinator_authority,
    ))
}

pub(crate) async fn commit_response_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    manager: &SessionManager,
    owner: &Arc<ResponseEffectOwner>,
) -> bool {
    let member = &owner.registration().member;
    let coordinator = &owner.registration().coordinator;
    let pty = app.state::<Arc<Mutex<PtyManager>>>().inner().clone();
    let Some(proofs) = response_close_route_proofs(&pty, member.session_id, coordinator.session_id)
    else {
        return false;
    };
    if proofs.0.backend_kind() != SessionBackendKind::LocalProcess
        || proofs.1.backend_kind() != coordinator.backend
    {
        return false;
    }
    let settings_state = app.state::<SettingsState>();
    let roots = settings_state.read().await.project_paths.clone();
    if crate::config::teams::verified_wg_coordinator_target(&coordinator.target, &roots).is_none() {
        return false;
    }
    let settings = settings_state.read().await;
    if settings.project_paths != roots {
        return false;
    }
    let tracker = app
        .state::<crate::pty::manager::ResponseCloseState>()
        .inner()
        .clone();
    let permit = acquire_carrier_mutation_permit().await;
    let (committed, observed_work, validated_busy) = manager
        .with_current_carrier_snapshot(&permit, |current| {
            commit_response_close_in_snapshot(owner, &tracker, &settings, &permit, current, &proofs)
        })
        .await;
    drop(permit);
    drop(settings);
    if !committed {
        if let Some((mark, work)) = observed_work {
            let _ = tracker.note_detached_work(mark, work, "commit_post");
        }
    }
    let _ = validated_busy;
    committed
}

fn commit_response_close_in_snapshot(
    owner: &ResponseEffectOwner,
    tracker: &crate::pty::manager::ResponseCloseState,
    settings: &crate::config::settings::AppSettings,
    permit: &crate::session::manager::CarrierMutationPermit,
    current: &crate::session::manager::CarrierSnapshot,
    proofs: &ResponseCloseRouteProofs,
) -> (
    bool,
    Option<(
        crate::pty::response_close::WorkMark,
        crate::pty::response_close::DetachedWork,
    )>,
    Option<crate::pty::response_close::DetachedWork>,
) {
    use crate::config::sessions_persistence::{
        with_confirmed_carrier, CarrierCheckpointTransition,
    };
    use crate::config::settings::try_with_agents_layer_publication_state;
    use crate::path_identity::{same_object, verify_directory};
    use crate::session::session::is_working;
    let (member_route, coordinator_route, member_authority, coordinator_authority) = proofs;
    let member = &owner.registration().member;
    let coordinator = &owner.registration().coordinator;
    let Some((member_row, coordinator_row)) =
        response_close_current_rows(current, owner.registration())
    else {
        return (false, None, None);
    };
    let member_cwd = Path::new(&member_row.working_directory);
    let coordinator_cwd = Path::new(&coordinator_row.working_directory);
    if !verify_directory(member_cwd)
        .is_ok_and(|actual| same_object(&actual, member_route.saved_cwd()))
        || !verify_directory(coordinator_cwd)
            .is_ok_and(|actual| same_object(&actual, coordinator_route.saved_cwd()))
    {
        return (false, None, None);
    }
    let now = std::time::Instant::now();
    tracker.apply_settings(
        settings.response_close_enabled,
        settings.response_close_idle_seconds,
        now,
    );
    tracker.publish_manager_facts(member.clone(), true, is_working(member_row), now);
    tracker.publish_manager_facts(coordinator.clone(), false, is_working(coordinator_row), now);
    let carrier = &owner.registration().carrier;
    let mut observed_work = None;
    let mut validated_busy = None;
    let committed = try_with_agents_layer_publication_state(&carrier.directory, |suppressed| {
        if suppressed {
            return None;
        }
        let _coordinator_guard = coordinator_authority
            .lock_verified(
                coordinator.backend,
                coordinator_route.saved_cwd(),
                coordinator_route.saved_replica(),
            )
            .ok()?;
        if tracker.generation(coordinator.session_id) != Some(coordinator.generation) {
            return None;
        }
        with_confirmed_carrier(
            permit,
            carrier,
            current,
            CarrierCheckpointTransition::BeginClosing,
            |_| {
                let mark = tracker.ticket_work_mark(owner.ticket())?;
                let work = crate::pty::backend::probe_detached_work_sync(
                    owner.backend().as_ref(),
                    member,
                    coordinator,
                    member_row,
                );
                let committed = member_authority
                    .try_commit_observed(
                        tracker,
                        owner.ticket(),
                        std::time::Instant::now(),
                        work,
                        mark,
                        &mut validated_busy,
                    )
                    .ok();
                if committed.is_none()
                    && !matches!(work, crate::pty::response_close::DetachedWork::Clear)
                {
                    observed_work = Some((mark, work));
                }
                committed
            },
        )
    })
    .ok()
    .flatten()
    .is_some();
    (committed, observed_work, validated_busy)
}

pub(crate) async fn execute_response_close_core<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    ticket: crate::pty::manager::ResponseCloseTicket,
) -> Result<ResponseCloseDisposition, String> {
    let binding = ticket.committed_binding();
    if binding.member.backend != SessionBackendKind::LocalProcess {
        return Ok(ResponseCloseDisposition::Rejected);
    }
    let Some(registration) =
        crate::session::selection::response_close_registration(binding.member.session_id)
    else {
        return Ok(ResponseCloseDisposition::Rejected);
    };
    if registration.member != binding.member {
        return Ok(ResponseCloseDisposition::Rejected);
    }
    let backend = {
        let pty = transaction.app().state::<Arc<Mutex<PtyManager>>>();
        let pty = pty.lock().map_err(|_| "pty_manager_poisoned".to_owned())?;
        pty.backend_for_kind(binding.member.backend)
    };
    let owner = Arc::new(ResponseEffectOwner::new(ticket, registration, backend));
    if !response_effect_owners(transaction.app())
        .insert_if_absent(binding.member.session_id, owner.clone())
        .map_err(|()| "response_effect_owner_poisoned".to_owned())?
    {
        return Ok(ResponseCloseDisposition::ReconcilePending);
    }
    let manager = transaction.manager().await;
    if !commit_response_close(transaction.app(), &manager, &owner).await {
        response_effect_owners(transaction.app())
            .remove(binding.member.session_id)
            .map_err(|()| "response_effect_owner_poisoned".to_owned())?;
        return Ok(ResponseCloseDisposition::Rejected);
    }
    let monitor = transaction
        .app()
        .state::<Arc<ResourceMonitorState>>()
        .inner()
        .clone();
    match response_group_effect(&owner, &monitor).await {
        Ok(Some(())) => {}
        Err(CleanupFailure::EvidenceVeto { operation_id, .. }) => {
            return Ok(
                settle_evidence_veto(transaction.app(), &manager, &owner, operation_id).await,
            );
        }
        _ => return Ok(ResponseCloseDisposition::ReconcilePending),
    }
    let Some(kill) = owner.start("kill") else {
        return Ok(ResponseCloseDisposition::ReconcilePending);
    };
    let kill_result = owner
        .backend()
        .kill_observed(binding.member.session_id)
        .map(|exit| {
            let _ = owner.record_native_exit(exit);
        })
        .map_err(|error| error.to_string());
    let kill_error = kill_result.as_ref().err().cloned();
    if owner.complete(kill, kill_result).is_none() {
        return Ok(ResponseCloseDisposition::ReconcilePending);
    }
    if owner.backend().has_session(binding.member.session_id) {
        let _ = owner.seal();
        return Ok(settle_response_close(transaction.app(), &manager, &owner)
            .await
            .unwrap_or(ResponseCloseDisposition::ReconcilePending));
    }
    if let Some(error) = kill_error {
        log::warn!(
            "[session] teardown reported an error after PTY loss session={} \
             source=ResponseClose: {}",
            binding.member.session_id,
            error
        );
    }
    run_response_close_auxiliary(transaction, &manager, &owner).await;
    let _ = owner.seal();
    Ok(settle_response_close(transaction.app(), &manager, &owner)
        .await
        .unwrap_or(ResponseCloseDisposition::ReconcilePending))
}

async fn settle_evidence_veto<R: tauri::Runtime>(
    app: &AppHandle<R>,
    manager: &SessionManager,
    owner: &Arc<ResponseEffectOwner>,
    operation_id: Uuid,
) -> ResponseCloseDisposition {
    let Some(kill) = owner.start("kill") else {
        return ResponseCloseDisposition::ReconcilePending;
    };
    if owner
        .complete(
            kill,
            Err(format!("not_called:evidence_veto/{operation_id}")),
        )
        .is_none()
        || owner.seal().is_none()
    {
        return ResponseCloseDisposition::ReconcilePending;
    }
    settle_response_close(app, manager, owner)
        .await
        .unwrap_or(ResponseCloseDisposition::ReconcilePending)
}

/// The telegram stage outcome plus the stop observation of its bridge tasks.
pub(crate) struct TelegramDetach {
    pub(crate) publication: Result<(), String>,
    pub(crate) stop: Result<Option<tokio::task::JoinHandle<bool>>, ()>,
}

#[cfg(test)]
pub(crate) async fn detach_response_close_telegram<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: Uuid,
) -> Result<(), String> {
    detach_response_close_telegram_observed(app, id)
        .await
        .publication
}

pub(crate) async fn detach_response_close_telegram_observed<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: Uuid,
) -> TelegramDetach {
    let Some(telegram) = app.try_state::<TelegramBridgeState>() else {
        return TelegramDetach {
            publication: Ok(()),
            stop: Err(()),
        };
    };
    let bridge_shutdown = {
        let mut telegram = telegram.lock().await;
        if telegram.has_bridge(id) {
            telegram
                .detach(id)
                .map(Some)
                .map_err(|error| error.to_string())
        } else {
            Ok(None)
        }
    };
    match bridge_shutdown {
        Ok(Some(shutdown)) => {
            // Retain the bot assignment on A as resume intent while the live
            // bridge shuts down; the next owned replacement carries it.
            let result = crate::web::event_broadcast::broadcast_all_r_result(
                app,
                "telegram_bridge_detached",
                &serde_json::json!({ "sessionId": id.to_string() }),
            );
            TelegramDetach {
                publication: result,
                stop: Ok(Some(shutdown.spawn_stop_observation())),
            }
        }
        Ok(None) => TelegramDetach {
            publication: Ok(()),
            stop: Ok(None),
        },
        Err(error) => TelegramDetach {
            publication: Err(error),
            stop: Err(()),
        },
    }
}

pub(crate) async fn run_response_close_auxiliary<R: tauri::Runtime>(
    transaction: &SelectionTransaction<R>,
    manager: &SessionManager,
    owner: &Arc<ResponseEffectOwner>,
) {
    let id = owner.registration().member.session_id;
    let Some(detach) = owner.start("detach") else {
        return;
    };
    let detached_result = transaction
        .app()
        .state::<DetachedSessionsState>()
        .lock()
        .map(|mut detached| {
            detached.remove(&id);
        })
        .map_err(|_| "detached_sessions_poisoned".to_owned());
    if owner.complete(detach, detached_result).is_none() {
        return;
    }

    let Some(bridge) = owner.start("telegram") else {
        return;
    };
    let detach = detach_response_close_telegram_observed(transaction.app(), id).await;
    if let Err(error) = &detach.publication {
        log::warn!(
            "[session] telegram detach publication failed session={id} \
             source=ResponseClose: {error}"
        );
    }
    let _ = owner.record_task_stop(StopLane::Telegram, detach.stop);
    if owner.complete(bridge, detach.publication).is_none() {
        return;
    }

    let Some(commit) = owner.start("manager") else {
        return;
    };
    let committed = match transaction.commit_response_close_retained(id).await {
        Ok(committed) => committed,
        Err(error) => {
            let _ = owner.complete(commit, Err(error));
            return;
        }
    };
    let _ = owner.complete(commit, Ok(()));
    let Some(persist) = owner.start("persist") else {
        return;
    };
    let persisted =
        crate::config::sessions_persistence::persist_current_state_result(manager).await;
    if let Err(error) = &persisted {
        log::warn!(
            "[selection] persistence failed source={} session={:?}: {}",
            SelectionSource::BackgroundCleanup,
            Some(id),
            error
        );
    }
    if owner.complete(persist, persisted).is_none() {
        return;
    }

    let Some(readers) = owner.start("readers") else {
        return;
    };
    let stop =
        crate::commands::telegram::release_all_reader_demands_observed(transaction.app(), id).await;
    let _ = owner.record_task_stop(StopLane::Readers, stop);
    if owner.complete(readers, Ok(())).is_none() {
        return;
    }

    let Some(window) = owner.start("window") else {
        return;
    };
    let label = format!("terminal-{}", id.to_string().replace('-', ""));
    let closed = transaction
        .app()
        .get_webview_window(&label)
        .map_or(Ok(()), |window| {
            window.destroy().map_err(|error| error.to_string())
        });
    if let Err(error) = &closed {
        log::warn!(
            "[session] detached window destroy failed session={id} source=ResponseClose: {error}"
        );
    }
    if owner.complete(window, closed).is_none() {
        return;
    }

    let Some(events) = owner.start("events") else {
        return;
    };
    transaction.publish_destroyed(id);
    reset_substantive_input(transaction.app(), id);
    for row in &committed.changed_rows {
        transaction.publish_created(row);
    }
    for id in &committed.cleared_raise_hand_ids {
        transaction.publish_communication_cleared(*id);
    }
    if let Some(selection) = &committed.selection {
        transaction.publish_selection(selection);
    }
    let _ = owner.complete(events, Ok(()));
}

#[derive(Clone, Copy)]
enum SettlementRejection {
    OwnerNotTerminal,
    RouteUnavailable,
    AuthorityUnavailable,
    NonlocalRoute,
    MemberRowUnavailable,
    CwdIdentityFailed,
    LifecycleUnavailable,
    GenerationMismatch,
    SettlementClassificationRejected,
    DetachedRegistryUnreadable,
    DetachedMember,
    ReplicaUnavailable,
    PublicationStateUnavailable,
    PublicationSuppressed,
    ConfirmedCarrierRejected,
    TrackerFinishRejected,
    PostfinishCleanup,
    #[cfg(test)]
    TestForcedSettlement,
}

impl SettlementRejection {
    fn code(self) -> &'static str {
        match self {
            Self::OwnerNotTerminal => "owner_not_terminal",
            Self::RouteUnavailable => "route_unavailable",
            Self::AuthorityUnavailable => "authority_unavailable",
            Self::NonlocalRoute => "nonlocal_route",
            Self::MemberRowUnavailable => "member_row_unavailable",
            Self::CwdIdentityFailed => "cwd_identity_failed",
            Self::LifecycleUnavailable => "lifecycle_unavailable",
            Self::GenerationMismatch => "generation_mismatch",
            Self::SettlementClassificationRejected => "settlement_classification_rejected",
            Self::DetachedRegistryUnreadable => "detached_registry_unreadable",
            Self::DetachedMember => "detached_member",
            Self::ReplicaUnavailable => "replica_unavailable",
            Self::PublicationStateUnavailable => "publication_state_unavailable",
            Self::PublicationSuppressed => "publication_suppressed",
            Self::ConfirmedCarrierRejected => "confirmed_carrier_rejected",
            Self::TrackerFinishRejected => "tracker_finish_rejected",
            Self::PostfinishCleanup => "postfinish_cleanup",
            #[cfg(test)]
            Self::TestForcedSettlement => "test_forced_settlement",
        }
    }
}

pub(crate) async fn settle_response_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    manager: &SessionManager,
    owner: &Arc<ResponseEffectOwner>,
) -> Option<ResponseCloseDisposition> {
    match settle_response_close_result(app, manager, owner).await {
        Ok(disposition) => Some(disposition),
        Err(reason) => {
            if !matches!(reason, SettlementRejection::PostfinishCleanup) {
                let binding = owner.ticket().committed_binding();
                log::warn!(
                    target: "agentscommander_lib::response_close_diag",
                    "stage=settlement reason={} session={} target={} \
                     protection_nonce={} close_nonce={} generation={}",
                    reason.code(), binding.member.session_id, binding.member.target,
                    owner.registration().carrier.nonce,
                    binding.close_nonce, binding.member.generation
                );
            }
            None
        }
    }
}

fn log_postfinish_cleanup(
    owner: &ResponseEffectOwner,
    disposition: &ResponseCloseDisposition,
    reason: &'static str,
) {
    let binding = owner.ticket().committed_binding();
    log::warn!(
        target: "agentscommander_lib::response_close_diag",
        "stage=postfinish_cleanup settled=true disposition={:?} reason={} session={} \
         close_nonce={} generation={}",
        disposition, reason, binding.member.session_id,
        binding.close_nonce, binding.member.generation
    );
}

fn response_close_member_row<'a>(
    current: &'a crate::session::manager::CarrierSnapshot,
    binding: &crate::pty::response_close::ResponseCloseCommittedBinding,
) -> Option<&'a crate::session::session::Session> {
    current.rows.iter().find(|row| {
        row.id == binding.member.session_id
            && row.token == binding.member.token
            && row.backend_kind == SessionBackendKind::LocalProcess
            && !current.pending_ids.contains(&row.id)
    })
}

/// Dormancy, detached-member and retired-replica checks of a settlement, recording
/// the rejection reached at each step exactly as the inline sequence did.
fn classify_response_close_settlement<R: tauri::Runtime>(
    app: &AppHandle<R>,
    current: &crate::session::manager::CarrierSnapshot,
    row: &crate::session::session::Session,
    owner: &ResponseEffectOwner,
    binding: &crate::pty::response_close::ResponseCloseCommittedBinding,
    route: &crate::pty::manager::PtySnapshotRouteProof,
    rejection: &mut SettlementRejection,
) -> Option<(
    bool,
    Option<crate::session::manager::CarrierPhysicalIdentity>,
)> {
    use crate::session::manager::CarrierPhysicalIdentity;
    *rejection = SettlementRejection::SettlementClassificationRejected;
    let dormant = response_close_dormancy(current, row, owner, binding)?;
    let detached = app.state::<DetachedSessionsState>();
    if dormant {
        *rejection = SettlementRejection::DetachedRegistryUnreadable;
        if detached.lock().ok()?.contains(&row.id) {
            *rejection = SettlementRejection::DetachedMember;
            return None;
        }
    }
    *rejection = SettlementRejection::ReplicaUnavailable;
    let retired_replica = if dormant {
        Some(CarrierPhysicalIdentity::from(
            route.saved_replica()?.clone(),
        ))
    } else {
        None
    };
    Some((dormant, retired_replica))
}

async fn settle_response_close_result<R: tauri::Runtime>(
    app: &AppHandle<R>,
    manager: &SessionManager,
    owner: &Arc<ResponseEffectOwner>,
) -> Result<ResponseCloseDisposition, SettlementRejection> {
    if !owner.terminal() {
        return Err(SettlementRejection::OwnerNotTerminal);
    }
    #[cfg(test)]
    if owner.forced_settlement_for_test() {
        return Err(SettlementRejection::TestForcedSettlement);
    }
    let binding = owner.ticket().committed_binding();
    let pty = app.state::<Arc<Mutex<PtyManager>>>().inner().clone();
    let route = PtyManager::snapshot_route_proof(&pty, binding.member.session_id)
        .map_err(|_| SettlementRejection::RouteUnavailable)?;
    let authority = PtyManager::authority_route_proof(&pty, binding.member.session_id)
        .map_err(|_| SettlementRejection::AuthorityUnavailable)?;
    if route.backend_kind() != SessionBackendKind::LocalProcess {
        return Err(SettlementRejection::NonlocalRoute);
    }
    let tracker = app
        .state::<crate::pty::manager::ResponseCloseState>()
        .inner()
        .clone();
    let permit = acquire_carrier_mutation_permit().await;
    use crate::config::sessions_persistence::{
        with_confirmed_carrier, CarrierCheckpointTransition,
    };
    use crate::config::settings::try_with_agents_layer_publication_state;
    use crate::path_identity::{same_object, verify_directory};
    let mut rejection = SettlementRejection::MemberRowUnavailable;
    let settled = manager
        .with_current_carrier_snapshot(&permit, |current| {
            let row = response_close_member_row(current, &binding)?;
            rejection = SettlementRejection::CwdIdentityFailed;
            if !verify_directory(Path::new(&row.working_directory))
                .is_ok_and(|actual| same_object(&actual, route.saved_cwd()))
            {
                return None;
            }
            rejection = SettlementRejection::LifecycleUnavailable;
            let _lifecycle = authority
                .lock_verified(
                    SessionBackendKind::LocalProcess,
                    route.saved_cwd(),
                    route.saved_replica(),
                )
                .ok()?;
            rejection = SettlementRejection::GenerationMismatch;
            if tracker.generation(row.id) != Some(binding.member.generation) {
                return None;
            }
            let (dormant, retired_replica) = classify_response_close_settlement(
                app,
                current,
                row,
                owner,
                &binding,
                &route,
                &mut rejection,
            )?;
            let carrier = &owner.registration().carrier;
            rejection = SettlementRejection::PublicationStateUnavailable;
            try_with_agents_layer_publication_state(&carrier.directory, |suppressed| {
                if suppressed {
                    rejection = SettlementRejection::PublicationSuppressed;
                    return None;
                }
                let transition = if dormant {
                    CarrierCheckpointTransition::FinishDormant {
                        generation: binding.member.generation,
                        committed_version: binding.member.carrier_version,
                        replica: retired_replica.as_ref()?,
                    }
                } else {
                    CarrierCheckpointTransition::FinishClosing
                };
                rejection = SettlementRejection::ConfirmedCarrierRejected;
                with_confirmed_carrier(&permit, carrier, current, transition, |stamp| {
                    rejection = SettlementRejection::TrackerFinishRejected;
                    finish_response_close_tracker(
                        &tracker,
                        owner,
                        &binding,
                        row,
                        dormant,
                        (stamp.version, stamp.nonce, stamp.epoch),
                    )
                })
            })
            .ok()
            .flatten()
        })
        .await;
    drop(permit);
    let disposition = settled.ok_or(rejection)?;
    cleanup_settled_response_close(app, &pty, owner, &disposition)?;
    Ok(disposition)
}

fn response_close_dormancy(
    current: &crate::session::manager::CarrierSnapshot,
    row: &crate::session::session::Session,
    owner: &ResponseEffectOwner,
    binding: &crate::pty::response_close::ResponseCloseCommittedBinding,
) -> Option<bool> {
    use crate::pty::context_scrape::ContextSessionLiveness;
    let absent = !owner.backend().has_session(row.id);
    let dormant = absent
        && matches!(row.status, SessionStatus::Exited(0))
        && !row.was_detached
        && current.selection.id() != Some(row.id);
    let live = !absent
        && owner.kill_failed()
        && !matches!(row.status, SessionStatus::Exited(_))
        && current.versions.get(&row.id).is_some_and(|version| {
            *version >= binding.member.carrier_version && *version < u64::MAX
        })
        && owner.backend().context_session_liveness(row.id) == ContextSessionLiveness::Live;
    (dormant || live).then_some(dormant)
}

fn cleanup_settled_response_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    pty: &Arc<Mutex<PtyManager>>,
    owner: &ResponseEffectOwner,
    disposition: &ResponseCloseDisposition,
) -> Result<(), SettlementRejection> {
    let binding = owner.ticket().committed_binding();
    response_effect_owners(app)
        .remove(binding.member.session_id)
        .map_err(|()| {
            log_postfinish_cleanup(owner, disposition, "owner_remove_unreadable");
            SettlementRejection::PostfinishCleanup
        })?;
    crate::session::selection::forget_response_close_registration(binding.member.session_id);

    if matches!(disposition, ResponseCloseDisposition::Dormant) {
        pty.lock()
            .map_err(|_| {
                log_postfinish_cleanup(owner, disposition, "pty_route_lock_unreadable");
                SettlementRejection::PostfinishCleanup
            })?
            .remove_route_if_kind(binding.member.session_id, binding.member.backend);
    }
    Ok(())
}

fn finish_response_close_tracker(
    tracker: &crate::pty::manager::ResponseCloseState,
    owner: &ResponseEffectOwner,
    binding: &crate::pty::response_close::ResponseCloseCommittedBinding,
    row: &crate::session::session::Session,
    dormant: bool,
    checkpoint: (u64, Uuid, u64),
) -> Option<ResponseCloseDisposition> {
    use crate::pty::manager::{
        ResponseCloseCurrentSettlement, ResponseCloseSettlementEvidence,
        ResponseCloseSettlementOutcome,
    };
    use crate::session::session::is_working;
    let (version, nonce, epoch) = checkpoint;
    let mut identity = binding.member.clone();
    identity.carrier_version = version;
    tracker.publish_manager_facts(
        identity,
        !dormant,
        is_working(row),
        std::time::Instant::now(),
    );
    let outcome = if dormant {
        ResponseCloseSettlementOutcome::Dormant {
            exact_backend_absent: true,
            all_effects_completed: true,
            retained_exited_confirmed: true,
            selection_settled: true,
        }
    } else {
        ResponseCloseSettlementOutcome::ReopenAfterKillFailure {
            terminal_kill_failure: true,
            all_effects_terminal: true,
            original_backend_alive: true,
            original_manager_identity_intact: true,
        }
    };
    let current_settlement = ResponseCloseCurrentSettlement {
        current_carrier_version: version,
        confirmed_carrier_version: version,
        checkpoint_nonce: nonce,
        current_checkpoint_nonce: nonce,
        publication_epoch: epoch,
        current_publication_epoch: epoch,
    };
    tracker
        .finish_response_close(
            owner.ticket(),
            ResponseCloseSettlementEvidence {
                committed_binding: binding.clone(),
                current_settlement,
                outcome,
            },
        )
        .ok()?;
    Some(if dormant {
        ResponseCloseDisposition::Dormant
    } else {
        ResponseCloseDisposition::Reopened
    })
}

pub(crate) async fn reconcile_response_closes<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(tracker) = app.try_state::<crate::pty::manager::ResponseCloseState>() else {
        return;
    };
    let owners = response_effect_owners(app).snapshot();
    let Some(owners) = owners.filter(|owners| !owners.is_empty()) else {
        return;
    };
    let manager = app
        .state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .read()
        .await
        .clone();
    for owner in owners {
        if !owner.registration().tracker.same_state(&tracker) || !owner.terminal() {
            continue;
        }
        // Reconcile only the latest carrier, without repeating an observed
        // kill, group operation, or cleanup after a save/readback failure.
        if crate::config::sessions_persistence::persist_current_state_result(&manager)
            .await
            .is_ok()
        {
            let _ = settle_response_close(app, &manager, &owner).await;
        }
    }
}
