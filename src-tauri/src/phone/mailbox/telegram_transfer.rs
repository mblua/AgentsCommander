//! Host-agnostic mailbox handler for `telegram-transfer` and `telegram-detach`.
//!
//! Enforces live session-token authentication, strict anti-path-traversal
//! target parsing, canonical `replica_dir` anti-hijack matching, archived-project
//! exclusion, complete awake-session filtering with zero implicit wake, the
//! non-Root vs Root permission matrix, and `responses/<rid>.json` delivery.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use uuid::Uuid;

use crate::config::ac_root::find_ac_root_ancestor;
use crate::config::entity_prefix::strip_entity_prefix;
use crate::config::root_agent::{is_root_agent_path, is_root_agent_target, ROOT_AGENT_SENDER};
use crate::config::sessions_persistence::normalize_project_roots;
use crate::config::teams::{resolve_room_orchestrator_target, resolve_room_replica_target};
use crate::config::temp_rooms::{is_temp_room_address, temp_room_address_for_path};
use crate::filesystem::phone_mailbox::{
    canonical_mailbox_path, ensure_mailbox_archive_directory, write_mailbox_response,
};
use crate::path_utils::normalize_windows_verbatim_path_buf;
use crate::phone::mailbox::browser::caller_session;
use crate::phone::mailbox::handoff::is_viable_root_recipient;
use crate::phone::mailbox::host::{MailboxHost, TelegramTransferHost};
use crate::phone::mailbox::notice::{
    retain_unarchived_session_dirs, sender_name_for_session_cwd_with_root_flag,
};
use crate::phone::mailbox::poller::MailboxPoller;
use crate::phone::types::{outbox_message_file, OutboxMessage};
use crate::pty_input::is_forbidden_pty_scalar;
use crate::session::session::{SessionInfo, SessionStatus};
use crate::telegram::transfer_contract::{
    resolve_configured_bot, validate_transfer_note, BridgeSummary, ConfiguredBotSummary,
    DetachRequestBody, DetachSpec, TransferRequestBody, TransferSpec, TELEGRAM_DETACH_ACTION,
    TELEGRAM_TRANSFER_ACTION,
};

const MAX_TARGET_LEN: usize = 1_024;
const ERR_NO_BRIDGE: &str = "Caller session has no Telegram bot attached";
const ERR_SAME_SESSION: &str = "Cannot transfer a Telegram bot to the same session";
const ERR_NON_ROOT_TARGET: &str = "Permission denied: non-Root sessions may only transfer a \
    Telegram bot to another awake agent in the same room or to agentscommander://root-agent";
const ERR_ROOT_TARGET: &str = "Permission denied: the Root Agent may only assign or transfer a \
    Telegram bot to a room orchestrator, a Temporary Room, or itself";

/// True when `action` names a Telegram transfer or detach mailbox operation.
pub(crate) fn is_telegram_transfer_action(action: Option<&str>) -> bool {
    matches!(
        action,
        Some(TELEGRAM_TRANSFER_ACTION | TELEGRAM_DETACH_ACTION)
    )
}

/// Canonical syntax forms accepted by `--to` and `--from`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParsedTarget {
    RootAgent,
    TempRoom(String),
    RoomOrchestrator {
        project: String,
        room: String,
    },
    RoomReplica {
        project: String,
        room: String,
        agent: String,
    },
}

/// On-disk resolved transfer or detach target with canonical replica path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedTarget {
    RootAgent,
    TempRoom(String),
    RoomReplica {
        project: String,
        room: String,
        agent: String,
        fqn: String,
        replica_dir: PathBuf,
        is_orchestrator: bool,
    },
}

impl ResolvedTarget {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::RootAgent => ROOT_AGENT_SENDER.to_string(),
            Self::TempRoom(addr) => addr.clone(),
            Self::RoomReplica { fqn, .. } => fqn.clone(),
        }
    }
}

/// Authenticated live session identity for transfer/detach authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallerIdentity {
    pub(crate) id: Uuid,
    pub(crate) working_directory: String,
    pub(crate) label: String,
    pub(crate) is_root: bool,
    pub(crate) outbox_project: Option<String>,
}

/// Snapshot of a single bridge holder fetched via `SessionManager::get_session`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HolderSnapshot {
    pub(crate) working_directory: String,
    pub(crate) is_root_agent: bool,
    pub(crate) status: SessionStatus,
    pub(crate) has_pty: bool,
}

/// Read-only authorization snapshot shared across transfer and detach checks.
pub(crate) struct TransferAuthState<'a> {
    pub(crate) bots: &'a [ConfiguredBotSummary],
    pub(crate) bridges: &'a [BridgeSummary],
    pub(crate) sessions: &'a [SessionInfo],
    pub(crate) live_pty_ids: &'a HashSet<Uuid>,
}

/// Uniform segment validator rejecting traversal, separators, wildcards,
/// control characters, and forbidden PTY scalars.
pub(crate) fn is_safe_target_segment(seg: &str) -> bool {
    !seg.is_empty()
        && !matches!(seg, "." | "..")
        && !seg.chars().any(|ch| {
            ch.is_control()
                || is_forbidden_pty_scalar(ch)
                || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

fn is_valid_room_segment(room: &str) -> bool {
    let Some(rest) = is_safe_target_segment(room)
        .then(|| strip_entity_prefix(room))
        .flatten()
    else {
        return false;
    };
    rest.split_once('-').is_some_and(|(digits, team)| {
        !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && is_safe_target_segment(team)
    })
}

/// Parse a canonical Telegram transfer/detach target address fail-closed.
pub(crate) fn parse_transfer_target(raw: &str) -> Result<ParsedTarget, String> {
    if raw.is_empty()
        || raw.len() > MAX_TARGET_LEN
        || raw
            .chars()
            .any(|c| c.is_control() || is_forbidden_pty_scalar(c))
    {
        return Err(format!("Invalid Telegram transfer target {raw:?}"));
    }
    if is_root_agent_target(raw) {
        return Ok(ParsedTarget::RootAgent);
    }
    if is_temp_room_address(raw) {
        return Ok(ParsedTarget::TempRoom(raw.to_string()));
    }
    let Some((project, local)) = (raw.matches(':').count() == 1)
        .then(|| raw.split_once(':'))
        .flatten()
    else {
        return Err(format!("Invalid Telegram transfer target '{raw}'"));
    };
    if !is_safe_target_segment(project) {
        return Err(format!("Invalid project segment in target '{raw}'"));
    }
    match local.matches('/').count() {
        0 if is_valid_room_segment(local) => Ok(ParsedTarget::RoomOrchestrator {
            project: project.to_string(),
            room: local.to_string(),
        }),
        1 => {
            let Some((room, agent)) = local.split_once('/') else {
                return Err(format!("Invalid Telegram transfer target '{raw}'"));
            };
            if !is_valid_room_segment(room)
                || !is_safe_target_segment(agent)
                || agent.starts_with("__agent_")
                || agent.starts_with("_agent_")
            {
                return Err(format!("Invalid room or agent segment in target '{raw}'"));
            }
            Ok(ParsedTarget::RoomReplica {
                project: project.to_string(),
                room: room.to_string(),
                agent: agent.to_string(),
            })
        }
        _ => Err(format!("Invalid Telegram transfer target '{raw}'")),
    }
}

fn canonical_normalized_path(path: &Path) -> Option<PathBuf> {
    canonical_mailbox_path(path)
        .ok()
        .map(|canon| normalize_windows_verbatim_path_buf(&canon))
}

fn project_dir_for_replica(path: &Path) -> Option<PathBuf> {
    find_ac_root_ancestor(path).and_then(|ac| ac.parent().map(Path::to_path_buf))
}

fn effective_project_paths(
    project_paths: &[String],
    caller_is_root: bool,
    outbox_project: Option<&str>,
) -> Vec<String> {
    let mut paths = project_paths.to_vec();
    let Some(own) = (!caller_is_root).then_some(outbox_project).flatten() else {
        return paths;
    };
    let canon_own = canonical_normalized_path(Path::new(own));
    let present = paths.iter().any(|p| match &canon_own {
        Some(target) => canonical_normalized_path(Path::new(p)).as_ref() == Some(target),
        None => p == own,
    });
    if !present {
        paths.push(own.to_string());
    }
    paths
}

/// Resolve a parsed target against registered project paths and optionally
/// reject replicas inside `normalized_archived_roots`.
pub(crate) fn resolve_transfer_target(
    parsed: &ParsedTarget,
    project_paths: &[String],
    normalized_archived_roots: &[String],
    reject_archived: bool,
) -> Result<ResolvedTarget, String> {
    let (project, room, agent, fqn, replica_dir, is_orchestrator) = match parsed {
        ParsedTarget::RootAgent => return Ok(ResolvedTarget::RootAgent),
        ParsedTarget::TempRoom(addr) => return Ok(ResolvedTarget::TempRoom(addr.clone())),
        ParsedTarget::RoomOrchestrator { project, room } => {
            let (fqn, replica_dir) =
                resolve_room_orchestrator_target(project, room, project_paths)?;
            let agent = fqn
                .rsplit_once('/')
                .map(|(_, name)| name.to_string())
                .ok_or_else(|| format!("Malformed resolved orchestrator FQN '{fqn}'"))?;
            (project.clone(), room.clone(), agent, fqn, replica_dir, true)
        }
        ParsedTarget::RoomReplica {
            project,
            room,
            agent,
        } => {
            let (fqn, replica_dir, is_orch) =
                resolve_room_replica_target(project, room, agent, project_paths)?;
            (
                project.clone(),
                room.clone(),
                agent.clone(),
                fqn,
                replica_dir,
                is_orch,
            )
        }
    };
    if reject_archived && !normalized_archived_roots.is_empty() {
        let probe = vec![(Uuid::nil(), replica_dir.to_string_lossy().into_owned())];
        if retain_unarchived_session_dirs(probe, normalized_archived_roots).is_empty() {
            return Err(format!("Target '{fqn}' belongs to an archived project"));
        }
    }
    Ok(ResolvedTarget::RoomReplica {
        project,
        room,
        agent,
        fqn,
        replica_dir,
        is_orchestrator,
    })
}

fn collect_matching_sessions<'a>(
    target: &ResolvedTarget,
    sessions: &'a [SessionInfo],
    normalized_archived: Option<&[String]>,
) -> Result<Vec<(Uuid, &'a SessionInfo)>, String> {
    let replica_canon = match target {
        ResolvedTarget::RoomReplica {
            fqn, replica_dir, ..
        } => Some(canonical_normalized_path(replica_dir).ok_or_else(|| {
            format!("Target replica directory for '{fqn}' could not be canonicalized")
        })?),
        ResolvedTarget::RootAgent | ResolvedTarget::TempRoom(_) => None,
    };
    let unarchived_ids: Option<HashSet<Uuid>> = match (target, normalized_archived) {
        (ResolvedTarget::RoomReplica { .. }, Some(archived)) if !archived.is_empty() => {
            let pairs = sessions
                .iter()
                .filter_map(|s| {
                    Uuid::parse_str(&s.id)
                        .ok()
                        .map(|id| (id, s.working_directory.clone()))
                })
                .collect();
            Some(
                retain_unarchived_session_dirs(pairs, archived)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect(),
            )
        }
        _ => None,
    };
    let mut matched = Vec::new();
    for session in sessions {
        let Ok(uuid) = Uuid::parse_str(&session.id) else {
            continue;
        };
        if unarchived_ids
            .as_ref()
            .is_some_and(|allowed| !allowed.contains(&uuid))
        {
            continue;
        }
        let is_match = match target {
            ResolvedTarget::RootAgent => {
                session.is_root_agent || is_root_agent_path(&session.working_directory)
            }
            ResolvedTarget::TempRoom(addr) => {
                temp_room_address_for_path(&session.working_directory).as_deref()
                    == Some(addr.as_str())
            }
            ResolvedTarget::RoomReplica { .. } => replica_canon.as_deref().is_some_and(|canon| {
                canonical_normalized_path(Path::new(&session.working_directory))
                    .is_some_and(|sc| sc == canon || sc.starts_with(canon))
            }),
        };
        if is_match {
            matched.push((uuid, session));
        }
    }
    Ok(matched)
}

/// Select the best awake session for `target` without ever spawning or
/// respawning a session. Filters every matching record before choosing so an
/// `Exited` record can never shadow a live-PTY session.
pub(crate) fn find_awake_target_session(
    target: &ResolvedTarget,
    sessions: &[SessionInfo],
    live_pty_ids: &HashSet<Uuid>,
    normalized_archived_roots: &[String],
) -> Result<Uuid, String> {
    let mut candidates: Vec<(u8, Uuid)> =
        collect_matching_sessions(target, sessions, Some(normalized_archived_roots))?
            .into_iter()
            .filter(|(id, s)| is_viable_root_recipient(&s.status, live_pty_ids.contains(id)))
            .map(|(id, s)| {
                let rank = match s.status {
                    SessionStatus::Active | SessionStatus::Running => 0,
                    SessionStatus::Idle => 1,
                    SessionStatus::Exited(_) => 2,
                };
                (rank, id)
            })
            .collect();
    candidates.sort_by_key(|(rank, _)| *rank);
    candidates.first().map(|(_, uuid)| *uuid).ok_or_else(|| {
        format!(
            "Target '{}' is not awake (no live session with active PTY); \
             implicit wake is disabled",
            target.label()
        )
    })
}

fn session_label_for_uuid(sessions: &[SessionInfo], id: Uuid) -> String {
    let id_str = id.to_string();
    sessions
        .iter()
        .find(|s| s.id == id_str)
        .map_or(id_str, |s| {
            let is_root = s.is_root_agent || is_root_agent_path(&s.working_directory);
            sender_name_for_session_cwd_with_root_flag(&s.working_directory, is_root)
        })
}

fn verify_caller_bridge<'a>(
    caller_id: Uuid,
    state: &TransferAuthState<'a>,
    bot_id: Option<&str>,
    bot_label: Option<&str>,
) -> Result<&'a BridgeSummary, String> {
    let caller_bridge = state
        .bridges
        .iter()
        .find(|b| b.session_id == caller_id)
        .ok_or_else(|| ERR_NO_BRIDGE.to_string())?;
    if bot_id.is_some() || bot_label.is_some() {
        let selected = resolve_configured_bot(state.bots, bot_id, bot_label)?;
        if selected.id != caller_bridge.bot_id {
            return Err(format!(
                "Caller session holds Telegram bot '{}' ({}), not '{}' ({})",
                caller_bridge.bot_label, caller_bridge.bot_id, selected.label, selected.id
            ));
        }
    }
    Ok(caller_bridge)
}

fn verify_non_root_room_scope(
    caller: &CallerIdentity,
    project: &str,
    room: &str,
) -> Result<String, String> {
    let Ok(ParsedTarget::RoomReplica {
        project: c_proj,
        room: c_room,
        agent: c_agent,
    }) = parse_transfer_target(&caller.label)
    else {
        return Err(
            "Permission denied: only room replica sessions may transfer a Telegram bot \
             to a room teammate"
                .to_string(),
        );
    };
    if project != c_proj || room != c_room {
        return Err(ERR_NON_ROOT_TARGET.to_string());
    }
    Ok(c_agent)
}

fn verify_non_root_resolved_target(
    caller: &CallerIdentity,
    target: &ResolvedTarget,
) -> Result<(), String> {
    match target {
        ResolvedTarget::RootAgent => Ok(()),
        ResolvedTarget::TempRoom(_) => Err(ERR_NON_ROOT_TARGET.to_string()),
        ResolvedTarget::RoomReplica {
            project,
            room,
            agent,
            replica_dir,
            ..
        } => {
            if agent == &verify_non_root_room_scope(caller, project, room)? {
                return Err(ERR_SAME_SESSION.to_string());
            }
            let caller_proj = caller
                .outbox_project
                .as_deref()
                .map(PathBuf::from)
                .or_else(|| project_dir_for_replica(Path::new(&caller.working_directory)))
                .and_then(|dir| canonical_normalized_path(&dir))
                .ok_or_else(|| "Cannot verify caller project directory for transfer".to_string())?;
            let target_proj = project_dir_for_replica(replica_dir)
                .and_then(|dir| canonical_normalized_path(&dir))
                .ok_or_else(|| "Cannot verify target project directory for transfer".to_string())?;
            if caller_proj != target_proj {
                return Err(
                    "Permission denied: target replica does not belong to caller's project"
                        .to_string(),
                );
            }
            Ok(())
        }
    }
}

fn select_root_transfer_bot(
    caller: &CallerIdentity,
    state: &TransferAuthState<'_>,
    req: &TransferRequestBody,
) -> Result<(String, Option<Uuid>), String> {
    let selected = if req.bot_id.is_some() || req.bot_label.is_some() {
        resolve_configured_bot(state.bots, req.bot_id.as_deref(), req.bot_label.as_deref())?
    } else if let Some(own) = state.bridges.iter().find(|b| b.session_id == caller.id) {
        return Ok((own.bot_id.clone(), Some(caller.id)));
    } else {
        resolve_configured_bot(state.bots, None, None)?
    };
    match state.bridges.iter().find(|b| b.bot_id == selected.id) {
        None => Ok((selected.id.clone(), None)),
        Some(h) if h.session_id == caller.id => Ok((selected.id.clone(), Some(caller.id))),
        Some(h) => {
            let holder = session_label_for_uuid(state.sessions, h.session_id);
            Err(format!(
                "Telegram bot '{}' ({}) is currently attached to {holder}; \
                 revoke it first with --detach --from {holder} or --detach --bot-id {}",
                selected.label, selected.id, selected.id
            ))
        }
    }
}

/// Authorize a transfer/assign request and produce its `TransferSpec`.
pub(crate) fn authorize_transfer(
    caller: &CallerIdentity,
    target: &ResolvedTarget,
    target_session_id: Uuid,
    state: &TransferAuthState<'_>,
    req: &TransferRequestBody,
) -> Result<TransferSpec, String> {
    let note = validate_transfer_note(req.note.as_deref())?;
    if !caller.is_root {
        let bridge = verify_caller_bridge(
            caller.id,
            state,
            req.bot_id.as_deref(),
            req.bot_label.as_deref(),
        )?;
        verify_non_root_resolved_target(caller, target)?;
        if target_session_id == caller.id {
            return Err(ERR_SAME_SESSION.to_string());
        }
        return Ok(TransferSpec {
            bot_id: bridge.bot_id.clone(),
            source_session_id: Some(caller.id),
            source_label: Some(caller.label.clone()),
            target_session_id,
            target_label: target.label(),
            notify_session_id: Some(target_session_id),
            note,
        });
    }
    if matches!(
        target,
        ResolvedTarget::RoomReplica {
            is_orchestrator: false,
            ..
        }
    ) {
        return Err(ERR_ROOT_TARGET.to_string());
    }
    let (bot_id, source_session_id) = select_root_transfer_bot(caller, state, req)?;
    if source_session_id == Some(target_session_id) {
        return Err(format!(
            "Telegram bot ({bot_id}) is already attached to this session"
        ));
    }
    Ok(TransferSpec {
        bot_id,
        source_session_id,
        source_label: source_session_id.map(|_| caller.label.clone()),
        target_session_id,
        target_label: target.label(),
        notify_session_id: (target_session_id != caller.id).then_some(target_session_id),
        note,
    })
}

fn holder_label_and_notify(
    caller_id: Uuid,
    holder_id: Uuid,
    holder: Option<&HolderSnapshot>,
) -> (String, Option<Uuid>) {
    let label = holder.map_or_else(
        || holder_id.to_string(),
        |snap| {
            let is_root = snap.is_root_agent || is_root_agent_path(&snap.working_directory);
            sender_name_for_session_cwd_with_root_flag(&snap.working_directory, is_root)
        },
    );
    let notify = (holder_id != caller_id
        && holder.is_some_and(|snap| is_viable_root_recipient(&snap.status, snap.has_pty)))
    .then_some(holder_id);
    (label, notify)
}

fn authorize_root_detach_from(
    caller: &CallerIdentity,
    resolved_from: &ResolvedTarget,
    state: &TransferAuthState<'_>,
    req: &DetachRequestBody,
    note: Option<String>,
) -> Result<DetachSpec, String> {
    let wanted_bot = if req.bot_id.is_some() || req.bot_label.is_some() {
        Some(
            resolve_configured_bot(state.bots, req.bot_id.as_deref(), req.bot_label.as_deref())?
                .id
                .as_str(),
        )
    } else {
        None
    };
    let mut hits = Vec::new();
    for (uuid, session) in collect_matching_sessions(resolved_from, state.sessions, None)? {
        for bridge in state.bridges {
            if bridge.session_id == uuid && wanted_bot.is_none_or(|w| bridge.bot_id == w) {
                hits.push((uuid, session, bridge));
            }
        }
    }
    match hits.as_slice() {
        [] => Err(format!(
            "No active Telegram bot bridge found on target '{}'",
            resolved_from.label()
        )),
        [(holder_id, holder, bridge)] => {
            let snap = HolderSnapshot {
                working_directory: holder.working_directory.clone(),
                is_root_agent: holder.is_root_agent,
                status: holder.status.clone(),
                has_pty: state.live_pty_ids.contains(holder_id),
            };
            let (source_label, notify_session_id) =
                holder_label_and_notify(caller.id, *holder_id, Some(&snap));
            Ok(DetachSpec {
                bot_id: bridge.bot_id.clone(),
                source_session_id: *holder_id,
                source_label,
                actor_is_root: true,
                notify_session_id,
                note,
            })
        }
        many => {
            let list = many
                .iter()
                .map(|(_, _, b)| format!("{} (id={})", b.bot_label, b.bot_id))
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "Multiple active Telegram bridges match '{}'; specify --bot-id or --bot-label. \
                 Active bridges: {list}",
                resolved_from.label()
            ))
        }
    }
}

fn authorize_root_detach_by_bot(
    caller: &CallerIdentity,
    state: &TransferAuthState<'_>,
    holder_lookup: &dyn Fn(Uuid) -> Option<HolderSnapshot>,
    req: &DetachRequestBody,
    note: Option<String>,
) -> Result<DetachSpec, String> {
    let bot = resolve_configured_bot(state.bots, req.bot_id.as_deref(), req.bot_label.as_deref())?;
    let bridge = state
        .bridges
        .iter()
        .find(|e| e.bot_id == bot.id)
        .ok_or_else(|| {
            format!(
                "Telegram bot '{}' ({}) is not currently attached to any session",
                bot.label, bot.id
            )
        })?;
    let holder_opt = holder_lookup(bridge.session_id);
    let (source_label, notify_session_id) =
        holder_label_and_notify(caller.id, bridge.session_id, holder_opt.as_ref());
    Ok(DetachSpec {
        bot_id: bot.id.clone(),
        source_session_id: bridge.session_id,
        source_label,
        actor_is_root: true,
        notify_session_id,
        note,
    })
}

/// Authorize a detach/revoke request and produce its `DetachSpec`.
pub(crate) fn authorize_detach(
    caller: &CallerIdentity,
    resolved_from: Option<&ResolvedTarget>,
    state: &TransferAuthState<'_>,
    holder_lookup: &dyn Fn(Uuid) -> Option<HolderSnapshot>,
    req: &DetachRequestBody,
) -> Result<DetachSpec, String> {
    let note = validate_transfer_note(req.note.as_deref())?;
    if !caller.is_root {
        if req.from.is_some() {
            return Err(
                "Permission denied: only the Root Agent may detach a Telegram bot from another \
                 session"
                    .to_string(),
            );
        }
        let bridge = verify_caller_bridge(
            caller.id,
            state,
            req.bot_id.as_deref(),
            req.bot_label.as_deref(),
        )?;
        return Ok(DetachSpec {
            bot_id: bridge.bot_id.clone(),
            source_session_id: caller.id,
            source_label: caller.label.clone(),
            actor_is_root: false,
            notify_session_id: None,
            note,
        });
    }
    if let Some(target) = resolved_from {
        return authorize_root_detach_from(caller, target, state, req, note);
    }
    if req.bot_id.is_some() || req.bot_label.is_some() {
        return authorize_root_detach_by_bot(caller, state, holder_lookup, req, note);
    }
    if let Some(root_bridge) = state.bridges.iter().find(|b| b.session_id == caller.id) {
        return Ok(DetachSpec {
            bot_id: root_bridge.bot_id.clone(),
            source_session_id: caller.id,
            source_label: caller.label.clone(),
            actor_is_root: true,
            notify_session_id: None,
            note,
        });
    }
    let active = state
        .bridges
        .iter()
        .map(|b| {
            let holder = session_label_for_uuid(state.sessions, b.session_id);
            format!("{} (id={}, holder={holder})", b.bot_label, b.bot_id)
        })
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "Root Agent has no Telegram bot attached; specify --from or --bot-id/--bot-label. \
         Active bridges: {active}"
    ))
}

fn validate_live_caller(
    action: &str,
    saw_session_token: bool,
    caller_info: Option<SessionInfo>,
    outbox_project: Option<&str>,
) -> Result<CallerIdentity, String> {
    let Some(info) = saw_session_token.then_some(caller_info).flatten() else {
        return Err(format!(
            "{action} requires a live session token; restart or respawn the session"
        ));
    };
    if matches!(info.status, SessionStatus::Exited(_)) {
        return Err(format!(
            "{action} requires a live non-exited caller session"
        ));
    }
    let id = Uuid::parse_str(&info.id)
        .map_err(|err| format!("{action}: invalid caller session id: {err}"))?;
    let is_root = info.is_root_agent || is_root_agent_path(&info.working_directory);
    let label = sender_name_for_session_cwd_with_root_flag(&info.working_directory, is_root);
    Ok(CallerIdentity {
        id,
        working_directory: info.working_directory,
        label,
        is_root,
        outbox_project: outbox_project.map(str::to_string),
    })
}

async fn snapshot_sessions_and_live_ptys<S: MailboxHost>(
    app: &S,
) -> (Vec<SessionInfo>, HashSet<Uuid>) {
    let sessions = app.pty_sessions().read().await.list_sessions().await;
    let live_pty_ids = {
        let pty = app
            .pty_routes()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        sessions
            .iter()
            .filter_map(|s| Uuid::parse_str(&s.id).ok())
            .filter(|id| pty.has_session(*id))
            .collect()
    };
    (sessions, live_pty_ids)
}

async fn lookup_by_bot_holder<S: MailboxHost>(
    app: &S,
    bots: &[ConfiguredBotSummary],
    bridges: &[BridgeSummary],
    req: &DetachRequestBody,
) -> Option<(Uuid, Option<HolderSnapshot>)> {
    let bot = resolve_configured_bot(bots, req.bot_id.as_deref(), req.bot_label.as_deref()).ok()?;
    let holder_id = bridges.iter().find(|e| e.bot_id == bot.id)?.session_id;
    let session = app.pty_sessions().read().await.get_session(holder_id).await;
    let has_pty = app
        .pty_routes()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .has_session(holder_id);
    let snap = session.map(|s| HolderSnapshot {
        working_directory: s.working_directory,
        is_root_agent: s.is_root_agent,
        status: s.status,
        has_pty,
    });
    Some((holder_id, snap))
}

impl MailboxPoller {
    async fn write_transfer_response<S: MailboxHost>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        caller_working_directory: &str,
        response: &serde_json::Value,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        if let (Some(rid), Ok(json)) = (&msg.request_id, serde_json::to_string_pretty(response)) {
            let caller_responses = PathBuf::from(caller_working_directory)
                .join(crate::config::agent_local_dir_name())
                .join("responses");
            let mut dirs = vec![caller_responses];
            if !is_app_outbox {
                if let Some(outbox_resp) = path
                    .parent()
                    .and_then(Path::parent)
                    .map(|ac| ac.join("responses"))
                {
                    let same = outbox_resp == dirs[0]
                        || outbox_resp
                            .parent()
                            .and_then(canonical_normalized_path)
                            .zip(dirs[0].parent().and_then(canonical_normalized_path))
                            .is_some_and(|(a, b)| a == b);
                    if !same {
                        dirs.push(outbox_resp);
                    }
                }
            }
            for dir in dirs {
                let _ = ensure_mailbox_archive_directory(&dir);
                let _ = write_mailbox_response(&outbox_message_file(&dir, rid), json.as_bytes());
            }
        }
        self.move_to_delivered(app, path, msg).await
    }

    async fn run_transfer_action<S: TelegramTransferHost>(
        &self,
        app: &S,
        caller: &CallerIdentity,
        body: &str,
    ) -> Result<serde_json::Value, String> {
        let req: TransferRequestBody = serde_json::from_str(body)
            .map_err(|err| format!("{TELEGRAM_TRANSFER_ACTION}: invalid request: {err}"))?;
        let _ = validate_transfer_note(req.note.as_deref())?;
        let parsed = parse_transfer_target(&req.to)?;
        let bots = app.configured_telegram_bots().await?;
        let bridges = app.list_telegram_bridges().await?;
        if !caller.is_root {
            if !bridges.iter().any(|b| b.session_id == caller.id) {
                return Err(ERR_NO_BRIDGE.to_string());
            }
            match &parsed {
                ParsedTarget::RootAgent => {}
                ParsedTarget::TempRoom(_) => return Err(ERR_NON_ROOT_TARGET.to_string()),
                ParsedTarget::RoomOrchestrator { project, room }
                | ParsedTarget::RoomReplica { project, room, .. } => {
                    let _ = verify_non_root_room_scope(caller, project, room)?;
                }
            }
        }
        let (project_paths, archived_paths) = {
            let s = app.pty_settings().read().await;
            (s.project_paths.clone(), s.archived_project_paths.clone())
        };
        let effective = effective_project_paths(
            &project_paths,
            caller.is_root,
            caller.outbox_project.as_deref(),
        );
        let normalized_archived = normalize_project_roots(&archived_paths);
        let resolved = resolve_transfer_target(&parsed, &effective, &normalized_archived, true)?;
        if caller.is_root
            && matches!(
                resolved,
                ResolvedTarget::RoomReplica {
                    is_orchestrator: false,
                    ..
                }
            )
        {
            return Err(ERR_ROOT_TARGET.to_string());
        }
        let (sessions, live_pty_ids) = snapshot_sessions_and_live_ptys(app).await;
        let target_id =
            find_awake_target_session(&resolved, &sessions, &live_pty_ids, &normalized_archived)?;
        let state = TransferAuthState {
            bots: &bots,
            bridges: &bridges,
            sessions: &sessions,
            live_pty_ids: &live_pty_ids,
        };
        let spec = authorize_transfer(caller, &resolved, target_id, &state, &req)?;
        let outcome = app.execute_telegram_transfer(spec).await?;
        serde_json::to_value(&outcome).map_err(|err| {
            format!("{TELEGRAM_TRANSFER_ACTION}: failed to serialize response: {err}")
        })
    }

    async fn run_detach_action<S: TelegramTransferHost>(
        &self,
        app: &S,
        caller: &CallerIdentity,
        body: &str,
    ) -> Result<serde_json::Value, String> {
        let req: DetachRequestBody = serde_json::from_str(body)
            .map_err(|err| format!("{TELEGRAM_DETACH_ACTION}: invalid request: {err}"))?;
        let _ = validate_transfer_note(req.note.as_deref())?;
        let bots = app.configured_telegram_bots().await?;
        let bridges = app.list_telegram_bridges().await?;
        let resolved_from = match (caller.is_root, req.from.as_deref()) {
            (true, Some(raw_from)) => {
                let parsed = parse_transfer_target(raw_from)?;
                let project_paths = app.pty_settings().read().await.project_paths.clone();
                Some(resolve_transfer_target(
                    &parsed,
                    &project_paths,
                    &[],
                    false,
                )?)
            }
            _ => None,
        };
        let (sessions, live_pty_ids) = snapshot_sessions_and_live_ptys(app).await;
        let by_bot_holder = if caller.is_root
            && resolved_from.is_none()
            && (req.bot_id.is_some() || req.bot_label.is_some())
        {
            lookup_by_bot_holder(app, &bots, &bridges, &req).await
        } else {
            None
        };
        let holder_lookup = |id: Uuid| {
            by_bot_holder
                .as_ref()
                .filter(|(hid, _)| *hid == id)
                .and_then(|(_, snap)| snap.clone())
        };
        let state = TransferAuthState {
            bots: &bots,
            bridges: &bridges,
            sessions: &sessions,
            live_pty_ids: &live_pty_ids,
        };
        let spec = authorize_detach(caller, resolved_from.as_ref(), &state, &holder_lookup, &req)?;
        let outcome = app.execute_telegram_detach(spec).await?;
        serde_json::to_value(&outcome)
            .map_err(|err| format!("{TELEGRAM_DETACH_ACTION}: failed to serialize response: {err}"))
    }

    /// Pre-routing handler for `telegram-transfer` and `telegram-detach`.
    pub(crate) async fn handle_telegram_transfer<S: TelegramTransferHost>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        is_app_outbox: bool,
        saw_session_token: bool,
        outbox_project: Option<&str>,
    ) -> Result<(), String> {
        let action = msg.action.clone().unwrap_or_default();
        let info = if saw_session_token {
            caller_session(app, msg).await
        } else {
            None
        };
        let caller = match validate_live_caller(&action, saw_session_token, info, outbox_project) {
            Ok(caller) => caller,
            Err(reason) => return self.reject_message(path, msg, &reason).await,
        };
        let result = match action.as_str() {
            TELEGRAM_TRANSFER_ACTION => self.run_transfer_action(app, &caller, &msg.body).await,
            TELEGRAM_DETACH_ACTION => self.run_detach_action(app, &caller, &msg.body).await,
            _ => Err(format!("Unknown Telegram transfer action '{action}'")),
        };
        match result {
            Ok(res) => {
                self.write_transfer_response(
                    app,
                    path,
                    msg,
                    &caller.working_directory,
                    &res,
                    is_app_outbox,
                )
                .await
            }
            Err(err) => self.reject_message(path, msg, &err).await,
        }
    }
}

#[cfg(test)]
mod tests;
