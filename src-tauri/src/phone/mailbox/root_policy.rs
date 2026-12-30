//! Pure leaf policy and error classification for messages targeting the Root Agent.
//!
//! Kept free of Tauri, filesystem I/O, and sibling mailbox orchestration modules
//! so `outbox_auth`, `temp_room_outbox`, `handoff`, and `wake_workers` can share
//! it without introducing module cycles.

use super::notice::OutboxOrigin;
use crate::phone::messaging::parse_file_notification;
use crate::phone::types::OutboxMessage;
use crate::session::selection::SelectionCoordinatorError;

pub(crate) const ERR_ROOT_WAKE_RESTORE_DEFERRED: &str = "root_wake_restore_deferred";
pub(crate) const ERR_ROOT_WAKE_NOT_ALLOWED: &str = "root_wake_not_allowed";
pub(crate) const ERR_MULTIPLE_ROOT_SESSIONS: &str = "Multiple Root Agent session records";
pub(crate) const ERR_NO_RESOLVABLE_ROOT_AGENT: &str =
    "No resolvable coding agent is configured for the Root Agent";
pub(crate) const ERR_UNRESOLVED_CODING_AGENT_PREFIX: &str = "unresolved_coding_agent_reference:";
pub(crate) const ERR_UNREADABLE_AGENTS_LAYER_PREFIX: &str =
    "Cannot start this coding agent: AgentsCommander could not read ";
pub(crate) const ERR_ROOT_TOKEN_REQUIRED: &str =
    "Messaging the Root Agent requires a live Room orchestrator session token";

/// Explicit fail-closed auth policy for messages targeting the Root Agent.
///
/// Both `is_master` and `OutboxOrigin::Master` are rejected because master
/// credentials bypass live-session CWD anti-spoof checks.
pub(crate) fn validate_root_recipient_auth(
    origin: OutboxOrigin,
    is_master: bool,
    saw_session_token: bool,
) -> Result<(), &'static str> {
    if origin == OutboxOrigin::Replica && !is_master && saw_session_token {
        Ok(())
    } else {
        Err(ERR_ROOT_TOKEN_REQUIRED)
    }
}

/// Rejects outbox fields that are disallowed when targeting the Root Agent, in
/// deterministic order.
pub(crate) fn validate_root_recipient_flags(msg: &OutboxMessage) -> Result<(), &'static str> {
    if msg.command.is_some() {
        return Err("Messaging the Root Agent is file-based; --command is not allowed");
    }
    if msg.action.is_some() {
        return Err("Messaging the Root Agent is file-based; action messages are not allowed");
    }
    if !msg.preferred_agent.is_empty() && msg.preferred_agent != "auto" {
        return Err("--agent cannot override the Root Agent's configured coding agent");
    }
    if msg.requested_profile.is_some() {
        return Err("--profile cannot override the Root Agent's configured profile");
    }
    if msg.get_output {
        return Err("--get-output is not allowed when messaging the Root Agent");
    }
    if msg.pty_input.is_some() {
        return Err("--pty-input is not allowed when messaging the Root Agent");
    }
    Ok(())
}

/// Validates disallowed flags and enforces a canonical file-notification body
/// for messages targeting the Root Agent.
pub(crate) fn validate_root_recipient_payload(msg: &OutboxMessage) -> Result<(), &'static str> {
    validate_root_recipient_flags(msg)?;
    if parse_file_notification(&msg.body).is_none() {
        return Err("Messaging the Root Agent is file-based; canonical file notification required");
    }
    Ok(())
}

/// Returns true when a Root Agent wake error represents a transient deferral
/// that should retry without burning delivery attempts.
pub(crate) fn is_root_wake_deferred_error(error: &str) -> bool {
    error.starts_with(ERR_ROOT_WAKE_RESTORE_DEFERRED)
        || error == SelectionCoordinatorError::Busy.to_string()
}

/// Returns true when a Root Agent wake error is permanent and should reject
/// immediately rather than retry.
pub(crate) fn is_permanent_root_wake_error(error: &str) -> bool {
    error.starts_with(ERR_ROOT_WAKE_NOT_ALLOWED)
        || error.contains(ERR_NO_RESOLVABLE_ROOT_AGENT)
        || error.starts_with("Invalid agent command from ")
        || error.starts_with(ERR_UNRESOLVED_CODING_AGENT_PREFIX)
        || error.starts_with(ERR_UNREADABLE_AGENTS_LAYER_PREFIX)
        || error.starts_with(ERR_MULTIPLE_ROOT_SESSIONS)
}

#[cfg(test)]
pub(crate) use tests::root_wake_test_message;
#[cfg(test)]
mod tests;
