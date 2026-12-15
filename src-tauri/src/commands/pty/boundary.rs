//! Fresh-conversation boundary metadata for sessions.
//! Stamps or drops the start-fresh intent in two halves: the coordinator-clocks mirror first,
//! then the persisted session record, and combines both into a `BoundaryMetadataOutcome`.
//! It does not inject `/clear` or content; callers do that and then call these helpers.

use crate::config::coordinator_clocks::{self, CoordinatorClocksState};
use crate::config::sessions_persistence::{
    persist_legacy_boundary, LegacyMarkError, LegacyStorage,
};
use crate::pty::context_scrape::ContextSessionLiveness;
use crate::pty::inject::{resolve_logical_command_text, LogicalPtyCommand};
use crate::pty::input_activity::SubstantiveInputState;
use crate::pty::manager::{PtyAuthorityRouteProof, PtyManager};
use crate::session::manager::SessionManager;
use crate::session::session::{Session, SessionInfo, SessionStatus};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

/// Record an AC-driven fresh-conversation boundary for `session_id`:
/// write the coordinator-clocks mirror (`start_fresh_at`, persisted
/// immediately) and THEN stamp the durable record intent
/// (`start_fresh_on_restore = true`, persisted under the sessions save lock).
/// Mirror-first (section 19.3): the death-between-halves residue must fail
/// FRESH, never resurrect. The intent survives record destruction (idle
/// auto-close, manual close). Call only after a successful logical clear
/// injection (/clear or Pi /new; C1 remote action, C2 self-clear phase 1). The restart
/// path (C3) stamps the record itself and calls only the mirror half.
/// Root-agent sessions skip the record half (the root restore path ignores the
/// marker; mirrors the restart site's exclusion in
/// commands/session.rs); the mirror half self-gates on coordinators.
pub(crate) use crate::pty::inject::BoundaryMetadataOutcome;

pub(super) fn combine_boundary_metadata(
    first: BoundaryMetadataOutcome,
    second: BoundaryMetadataOutcome,
) -> BoundaryMetadataOutcome {
    use BoundaryMetadataOutcome as O;
    match (first, second) {
        (O::Failed, _) | (_, O::Failed) => O::Failed,
        (O::Applied, _) | (_, O::Applied) => O::Applied,
        (O::Unchanged, O::Unchanged) => O::Unchanged,
    }
}

pub(crate) async fn stamp_fresh_boundary_to_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
) -> BoundaryMetadataOutcome {
    // MIRROR-FIRST: if the app dies between the halves,
    // the residue (mirror=Some, record=false) forces fresh on every reopen
    // path and self-heals (E3 re-propagates; typed input or injected content
    // clears both). Record-first residue (record=true, mirror=None) would let
    // a later record destroy resurrect the pre-boundary conversation: the
    // exact bug this fixes.
    let mirror = write_start_fresh_mirror_outcome(app, session_id, true).await;
    if let Some(state) = app.try_state::<crate::pty::input_activity::SubstantiveInputState>() {
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reset(session_id);
    }
    let manager = {
        let mgr = app.state::<Arc<tokio::sync::RwLock<crate::session::manager::SessionManager>>>();
        let guard = mgr.read().await;
        guard.clone()
    };
    // Single-clone lookup; DUAL root predicate mirrors the restart path so the
    // two exclusions never disagree.
    let is_root = manager.get_session(session_id).await.is_some_and(|s| {
        s.is_root_agent || crate::config::root_agent::is_root_agent_path(&s.working_directory)
    });
    let record = if is_root {
        BoundaryMetadataOutcome::Unchanged
    } else {
        match crate::config::sessions_persistence::set_start_fresh_and_persist_result(
            &manager, session_id,
        )
        .await
        {
            Ok(true) => {
                log::info!(
                    "[session-state] {} fresh-boundary stamped (record, #756)",
                    &session_id.to_string()[..8]
                );
                BoundaryMetadataOutcome::Applied
            }
            Ok(false) => BoundaryMetadataOutcome::Unchanged,
            Err(_) => {
                log::error!(
                    "[session-state] fresh-boundary stamp persist \
                        failed session={session_id} code=boundary_metadata_failed"
                );
                BoundaryMetadataOutcome::Failed
            }
        }
    };
    combine_boundary_metadata(mirror, record)
}

/// Drop the durable fresh intent after AC successfully injected message
/// CONTENT into `session_id` (standard mailbox body, follow-up after a remote
/// command, phase-2 handoff prompts, loop prompts). The injected body creates a
/// post-boundary transcript, so provider resume becomes safe and desirable
/// again; a lingering stamp would wipe a live autonomous conversation on the
/// next reopen. DELIBERATELY NARROW: must NOT reuse
/// `note_user_message_to_session`, whose injection-exclusion protects
/// silence/badge/auto-close semantics (see its doc comment above); this helper
/// touches ONLY the fresh intent (mirror first, then record; section 19.3).
/// Never call it for bare logical-action text (/clear, Pi /new, or /compact).
pub(crate) async fn note_post_boundary_content_to_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
) -> BoundaryMetadataOutcome {
    // MIRROR-FIRST: the drop residue (mirror=None,
    // record=true) only mis-freshes the record-alive restore until the next
    // heal; record-first residue (record=false, mirror=Some) would wrongly
    // force-fresh BOTH reopen paths.
    let mirror = write_start_fresh_mirror_outcome(app, session_id, false).await;
    let manager = {
        let mgr = app.state::<Arc<tokio::sync::RwLock<crate::session::manager::SessionManager>>>();
        let guard = mgr.read().await;
        guard.clone()
    };
    let record = match crate::config::sessions_persistence::clear_start_fresh_and_persist_result(
        &manager, session_id,
    )
    .await
    {
        Ok(true) => {
            log::info!(
                "[session-state] {} fresh intent dropped (post-boundary content, #756)",
                &session_id.to_string()[..8]
            );
            BoundaryMetadataOutcome::Applied
        }
        Ok(false) => BoundaryMetadataOutcome::Unchanged,
        Err(_) => {
            log::error!(
                "[session-state] post-boundary-content drop persist \
                    failed session={session_id} code=boundary_metadata_failed"
            );
            BoundaryMetadataOutcome::Failed
        }
    };
    combine_boundary_metadata(mirror, record)
}

/// Mirror half: write the coordinator-clocks `start_fresh_at` for the
/// session's cwd. Returns false without touching anything for non-coordinators
/// (`coordinator_cwd` -> None; root agents land here too) or when the value is
/// already in the target state. Persists the clocks file immediately on a real
/// transition: these boundaries are rare and must survive an app close inside
/// the 60s flush tick (same discipline as `close_coordinator`'s explicit save).
pub(crate) async fn write_start_fresh_mirror_for_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    on: bool,
) -> bool {
    write_start_fresh_mirror_outcome(app, session_id, on).await == BoundaryMetadataOutcome::Applied
}

async fn write_start_fresh_mirror_outcome<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    on: bool,
) -> BoundaryMetadataOutcome {
    let cwd = {
        let mgr = app.state::<Arc<tokio::sync::RwLock<crate::session::manager::SessionManager>>>();
        mgr.read().await.coordinator_cwd(session_id).await
    };
    let Some(cwd) = cwd else {
        return BoundaryMetadataOutcome::Unchanged;
    };
    let Some(clocks) = app.try_state::<crate::config::coordinator_clocks::CoordinatorClocksState>()
    else {
        return BoundaryMetadataOutcome::Unchanged;
    };
    // agent_fqn_from_path returns String (teams.rs:80), not Option.
    let fqn = crate::config::teams::agent_fqn_from_path(&cwd);
    let changed = {
        let mut guard = clocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if on {
            guard.mark_start_fresh(&fqn, chrono::Utc::now())
        } else {
            guard.clear_start_fresh(&fqn)
        }
    };
    if changed {
        log::info!(
            "[coordinator-clocks] start_fresh_at {} for '{}' (#756)",
            if on { "set" } else { "cleared" },
            fqn
        );
        let snapshot = {
            clocks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .snapshot()
        };
        if crate::config::coordinator_clocks::save_map(&snapshot).is_err() {
            log::warn!(
                "[coordinator-clocks] start_fresh_at save failed code=boundary_metadata_failed"
            );
            return BoundaryMetadataOutcome::Failed;
        }
        BoundaryMetadataOutcome::Applied
    } else {
        BoundaryMetadataOutcome::Unchanged
    }
}

fn matches_legacy_session(row: &Session, original: &SessionInfo, clear: &str) -> bool {
    !matches!(row.status, SessionStatus::Exited(_))
        && !matches!(original.status, SessionStatus::Exited(_))
        && row.id.to_string() == original.id
        && row.created_at.to_rfc3339() == original.created_at
        && row.token.to_string() == original.token
        && row.agent_id == original.agent_id
        && row.agent_kind == original.agent_kind
        && row.working_directory == original.working_directory
        && row.backend_kind == original.backend_kind
        && row.shell == original.shell
        && row.shell_args == original.shell_args
        && row.effective_shell_args == original.effective_shell_args
        && row.is_coordinator == original.is_coordinator
        && row.is_root_agent == original.is_root_agent
        && resolve_logical_command_text(&row.shell, LogicalPtyCommand::Clear) == Some(clear)
}

struct LegacyMirror {
    manager: Arc<Mutex<PtyManager>>,
    route: Arc<PtyAuthorityRouteProof>,
    clocks: Option<CoordinatorClocksState>,
    activity: Option<SubstantiveInputState>,
    fqn: Option<String>,
    #[cfg(test)]
    clock_path: Option<std::path::PathBuf>,
}

impl LegacyMirror {
    fn decide(
        &self,
        id: Uuid,
        original: &SessionInfo,
        cleared: bool,
        apply: bool,
    ) -> Result<BoundaryMetadataOutcome, LegacyMarkError> {
        use BoundaryMetadataOutcome as Outcome;
        use LegacyMarkError::{IdentityLost, Unavailable};

        let now = chrono::Utc::now();
        let snapshot = {
            // Restart kills through this manager before removing the route. Keep it
            // until the mirror decision, but never probe a child under clocks.
            let manager = self.manager.try_lock().map_err(|_| Unavailable)?;
            let kind = original.backend_kind;
            match manager.backend_for_kind(kind).context_session_liveness(id) {
                ContextSessionLiveness::Live => {}
                ContextSessionLiveness::SessionOver => return Err(IdentityLost),
                ContextSessionLiveness::Unavailable => return Err(Unavailable),
            }
            let mut clocks = self
                .clocks
                .as_ref()
                .zip(self.fqn.as_deref())
                .map(|(state, fqn)| state.try_lock().map(|guard| (guard, fqn)))
                .transpose()
                .map_err(|_| Unavailable)?;
            let changed = self
                .route
                .try_legacy_boundary(id, kind, || {
                    let Some((guard, fqn)) = clocks.as_mut() else {
                        return false;
                    };
                    if !apply {
                        return false;
                    }
                    if cleared {
                        guard.mark_start_fresh(fqn, now)
                    } else {
                        guard.clear_start_fresh(fqn)
                    }
                })
                .map_err(|_| Unavailable)?
                .ok_or(IdentityLost)?;
            if !apply {
                if clocks
                    .as_ref()
                    .is_some_and(|(guard, fqn)| guard.start_fresh_at(fqn).is_some() != cleared)
                {
                    return Err(Unavailable);
                }
                return Ok(Outcome::Unchanged);
            }
            clocks
                .filter(|_| changed)
                .map(|(guard, _)| guard.snapshot())
        };

        let mirror = match snapshot {
            None => Outcome::Unchanged,
            Some(map) => {
                #[cfg(test)]
                let saved = match &self.clock_path {
                    Some(path) => coordinator_clocks::save_map_to(path, &map),
                    None => coordinator_clocks::save_map(&map),
                };
                #[cfg(not(test))]
                let saved = coordinator_clocks::save_map(&map);
                if saved.is_ok() {
                    Outcome::Applied
                } else {
                    Outcome::Failed
                }
            }
        };
        if cleared {
            if let Some(activity) = &self.activity {
                activity
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .reset(id);
            }
        }
        Ok(mirror)
    }
}

pub(crate) async fn mark_legacy_boundary<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: Uuid,
    original: SessionInfo,
    clear: &'static str,
    route: Arc<PtyAuthorityRouteProof>,
    cleared: bool,
) -> Result<BoundaryMetadataOutcome, LegacyMarkError> {
    use LegacyMarkError::Unavailable;

    #[cfg(test)]
    let fixture = app.try_state::<tests::Destination>();
    #[cfg(test)]
    let (storage, root_path) = match &fixture {
        Some(dest) => (
            dest.storage(),
            crate::config::root_agent::is_root_agent_path_at(
                &original.working_directory,
                &dest.dir,
            ),
        ),
        None => (
            LegacyStorage::load(),
            crate::config::root_agent::is_root_agent_path(&original.working_directory),
        ),
    };
    #[cfg(not(test))]
    let (storage, root_path) = (
        LegacyStorage::load(),
        crate::config::root_agent::is_root_agent_path(&original.working_directory),
    );
    let record = (!(cleared && (original.is_root_agent || root_path))).then_some(cleared);
    let sessions = app
        .try_state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .ok_or(Unavailable)?;
    let manager = sessions.read().await.clone();
    let mirror = LegacyMirror {
        manager: app
            .try_state::<Arc<Mutex<PtyManager>>>()
            .ok_or(Unavailable)?
            .inner()
            .clone(),
        route,
        clocks: app
            .try_state::<CoordinatorClocksState>()
            .map(|s| s.inner().clone()),
        activity: app
            .try_state::<SubstantiveInputState>()
            .map(|s| s.inner().clone()),
        fqn: original
            .is_coordinator
            .then(|| crate::config::teams::agent_fqn_from_path(&original.working_directory)),
        #[cfg(test)]
        clock_path: fixture.map(|dest| dest.clock_path.clone()),
    };
    let original = Arc::new(original);
    let expected = original.clone();
    let (mirror, record) = persist_legacy_boundary(
        manager,
        storage,
        id,
        record,
        move |row| matches_legacy_session(row, &expected, clear),
        move |apply| mirror.decide(id, &original, cleared, apply),
    )
    .await?;
    let record = match record {
        Ok(true) => BoundaryMetadataOutcome::Applied,
        Ok(false) => BoundaryMetadataOutcome::Unchanged,
        Err(()) => BoundaryMetadataOutcome::Failed,
    };
    Ok(combine_boundary_metadata(mirror, record))
}

#[cfg(test)]
mod tests;
