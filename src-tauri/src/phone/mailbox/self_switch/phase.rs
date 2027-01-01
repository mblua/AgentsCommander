//! Self-switch phases: `persist_and_restart`, `restart_with_alias`, `inject_handoff` and
//! `begin_switch`, plus `resolve_restarted_session`, `abandon_reason` and `switch_outcome`.
//! Persistence, restart and injection are passed in as closures; handoff prompt injection
//! reuses `inject_handoff_prompt_with_archive` from `settle`.

use crate::phone::mailbox::handoff::{
    display_profile_for_log, ForgottenSummary, SelfHandoffFlavor,
};
use crate::phone::mailbox::self_handoff::failure::{SelfHandoffFailure, SelfHandoffOutcome};
use crate::phone::mailbox::settle::{inject_handoff_prompt_with_archive, SelfClearBoundary};
use std::path::{Path, PathBuf};
use uuid::Uuid;

fn resolve_restarted_session(
    restarted: Result<String, String>,
    flavor: &SelfHandoffFlavor,
    original_session_id: Uuid,
    current: &mut Option<Uuid>,
) -> Result<Uuid, String> {
    match restarted {
        Ok(id) => match Uuid::parse_str(&id) {
            Ok(uuid) => Ok(uuid),
            Err(e) => {
                log::warn!(
                    "[mailbox] {}: restarted session id '{}' could not be parsed: \
                    {}",
                    flavor.action,
                    id,
                    e
                );
                *current = None;
                Err(e.to_string())
            }
        },
        Err(e) => {
            log::warn!(
                "[mailbox] {}: restart failed for session {}: {}",
                flavor.action,
                original_session_id,
                e
            );
            Err(e)
        }
    }
}

pub(crate) async fn persist_and_restart<Persist, PersistFut, Restart, RestartFut>(
    targets: (&Path, &str, &str),
    flavor: &SelfHandoffFlavor,
    sessions: (Uuid, Uuid),
    current: &mut Option<Uuid>,
    persist: &mut Persist,
    restart: &mut Restart,
) -> Result<Uuid, String>
where
    Persist: FnMut(PathBuf, String, String) -> PersistFut,
    PersistFut: std::future::Future<Output = Result<(), String>>,
    Restart: FnMut(Uuid, String, String) -> RestartFut,
    RestartFut: std::future::Future<Output = Result<String, String>>,
{
    let (cwd, target_agent, target_profile) = targets;
    let (original_session_id, session_id) = sessions;
    if let Err(e) = persist(
        cwd.to_path_buf(),
        target_agent.to_string(),
        target_profile.to_string(),
    )
    .await
    {
        log::warn!(
            "[mailbox] {}: persist failed for session {}: {}",
            flavor.action,
            original_session_id,
            e
        );
        return Err(e);
    }
    let restarted = restart(
        session_id,
        target_agent.to_string(),
        target_profile.to_string(),
    )
    .await;
    resolve_restarted_session(restarted, flavor, original_session_id, current)
}

pub(crate) async fn inject_handoff<Inject, InjectFut, NoteBoundary, NoteFut>(
    session: (&Path, Uuid, std::time::Duration),
    flavor: &SelfHandoffFlavor,
    forgotten_summary: Option<&ForgottenSummary>,
    inject: &mut Inject,
    note_boundary: &mut NoteBoundary,
) -> bool
where
    Inject: FnMut(Uuid, String) -> InjectFut + Send + 'static,
    InjectFut: std::future::Future<Output = Result<(), String>> + Send,
    NoteBoundary: FnMut(Uuid, SelfClearBoundary) -> NoteFut,
    NoteFut: std::future::Future<Output = ()>,
{
    let (cwd, session_id, settle) = session;
    log::info!(
        "[mailbox] {}: session {} idle >={}s {}; injecting handoff prompt (phase \
                        2)",
        flavor.action,
        session_id,
        settle.as_secs(),
        flavor.phase2_verb
    );
    // Archive-first contract; see inject_handoff_prompt_with_archive.
    // NOTE: the switch phase 1 fires NO Cleared event; it is a
    // restart through restart_session_inner_with_activation (skip
    // Some(true)), which stamps record + mirror itself via C3. The
    // handoff lands on the CURRENT session_id (the post-switch id).
    let injected = inject_handoff_prompt_with_archive(
        cwd,
        session_id,
        flavor.action,
        flavor.build_prompt,
        forgotten_summary,
        inject,
    )
    .await;
    if injected {
        // Switch handoff prompt is post-boundary content.
        note_boundary(session_id, SelfClearBoundary::ContentInjected).await;
    }

    injected
}

pub(crate) async fn begin_switch(
    session_id: Uuid,
    settle: std::time::Duration,
    flavor: &SelfHandoffFlavor,
    target_agent: &str,
    target_profile: &str,
) -> Result<impl Send + use<>, String> {
    log::info!(
        "[mailbox] {}: session {} idle >={}s; {} with coding agent '{}' profile \
                        '{}' (phase 1)",
        flavor.action,
        session_id,
        settle.as_secs(),
        flavor.phase1_verb,
        target_agent,
        display_profile_for_log(target_profile)
    );

    crate::session::selection::acquire_selection_operation_turn()
        .await
        .map_err(|error| {
            log::warn!(
                "[mailbox] {}: selection operation turn unavailable for session \
                                {}: {}",
                flavor.action,
                session_id,
                error
            );
            error.to_string()
        })
}

pub(super) async fn restart_with_alias<Persist, PersistFut, Restart, RestartFut>(
    targets: (&Path, &str, &str, std::time::Duration),
    flavor: &SelfHandoffFlavor,
    sessions: (Uuid, Uuid),
    reservation: (
        &crate::session::maintenance::PendingSelfClear,
        &crate::session::maintenance::Lease,
    ),
    current: &mut Option<Uuid>,
    persist: &mut Persist,
    restart: &mut Restart,
) -> Result<
    (
        impl Send + use<Persist, PersistFut, Restart, RestartFut>,
        Uuid,
    ),
    String,
>
where
    Persist: FnMut(PathBuf, String, String) -> PersistFut,
    PersistFut: std::future::Future<Output = Result<(), String>>,
    Restart: FnMut(Uuid, String, String) -> RestartFut,
    RestartFut: std::future::Future<Output = Result<String, String>>,
{
    let (cwd, target_agent, target_profile, settle) = targets;
    let (original_session_id, session_id) = sessions;
    let (pending, lease) = reservation;
    let turn = begin_switch(session_id, settle, flavor, target_agent, target_profile).await?;
    let new_id = persist_and_restart(
        (cwd, target_agent, target_profile),
        flavor,
        (original_session_id, session_id),
        current,
        persist,
        restart,
    )
    .await?;
    if let Err(error) = pending.alias(lease, new_id) {
        log::warn!(
            "[mailbox] {}: new session {} alias refused: {:?}",
            flavor.action,
            new_id,
            error
        );
    }
    Ok((turn, new_id))
}

pub(super) fn abandon_reason(
    flavor: &SelfHandoffFlavor,
    original_session_id: Uuid,
    session_id: Uuid,
    reason: &str,
) -> Option<String> {
    log::warn!(
        "[mailbox] {} ABANDONED for original session {} current session {}: {} \
        (agent may re-issue)",
        flavor.action,
        original_session_id,
        session_id,
        reason
    );
    Some(reason.to_string())
}

pub(super) fn switch_outcome(
    reason: Option<String>,
    flavor: &SelfHandoffFlavor,
    identity: (Uuid, Uuid, Option<Uuid>),
    cwd: PathBuf,
    continuation: bool,
    forgotten: bool,
) -> SelfHandoffOutcome {
    let (attempt, original, current) = identity;
    match reason {
        None => SelfHandoffOutcome::Completed,
        Some(reason) => SelfHandoffOutcome::Failed(SelfHandoffFailure {
            action: flavor.action,
            attempt,
            original,
            current,
            root: cwd,
            continuation,
            reason,
            forgotten,
        }),
    }
}
