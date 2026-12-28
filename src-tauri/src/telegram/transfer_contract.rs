//! Pure Telegram transfer and detach contract: wire types, `--note` validation,
//! token-free bot selection, and chat/agent notice formatters.
//!
//! This module is a pure leaf whose sole outbound crate dependency is
//! `crate::pty_input::is_forbidden_pty_scalar`. It never touches Tauri, disk,
//! network, or bot tokens.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "P01 contract/engine consumed in P02")
)]

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const TELEGRAM_TRANSFER_ACTION: &str = "telegram-transfer";
pub(crate) const TELEGRAM_DETACH_ACTION: &str = "telegram-detach";
pub(crate) const TRANSFER_NOTE_MAX_CHARS: usize = 280;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransferRequestBody {
    pub(crate) to: String,
    #[serde(default)]
    pub(crate) bot_id: Option<String>,
    #[serde(default)]
    pub(crate) bot_label: Option<String>,
    #[serde(default)]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DetachRequestBody {
    #[serde(default)]
    pub(crate) from: Option<String>,
    #[serde(default)]
    pub(crate) bot_id: Option<String>,
    #[serde(default)]
    pub(crate) bot_label: Option<String>,
    #[serde(default)]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TransferStatus {
    Transferred,
    Assigned,
    Detached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChatNoticeStatus {
    pub(crate) sent: bool,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AgentNoticeStatus {
    pub(crate) sent: bool,
    pub(crate) skipped: bool,
    pub(crate) error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransferNotifications {
    pub(crate) telegram_chat: ChatNoticeStatus,
    pub(crate) agent_notice: AgentNoticeStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransferOutcome {
    pub(crate) action: String,
    pub(crate) status: TransferStatus,
    pub(crate) bot_id: String,
    pub(crate) bot_label: String,
    pub(crate) from: Option<String>,
    pub(crate) from_session_id: Option<String>,
    pub(crate) to: Option<String>,
    pub(crate) to_session_id: Option<String>,
    pub(crate) notifications: TransferNotifications,
}

/// Token-free summary of a configured Telegram bot for selection and reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfiguredBotSummary {
    pub(crate) id: String,
    pub(crate) label: String,
}

/// Token-free summary of a live session bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BridgeSummary {
    pub(crate) session_id: Uuid,
    pub(crate) bot_id: String,
    pub(crate) bot_label: String,
}

/// Execution specification for transferring or assigning a Telegram bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TransferSpec {
    pub(crate) bot_id: String,
    pub(crate) source_session_id: Option<Uuid>,
    pub(crate) source_label: Option<String>,
    pub(crate) target_session_id: Uuid,
    pub(crate) target_label: String,
    pub(crate) notify_session_id: Option<Uuid>,
    pub(crate) note: Option<String>,
}

/// Execution specification for detaching or revoking a Telegram bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetachSpec {
    pub(crate) bot_id: String,
    pub(crate) source_session_id: Uuid,
    pub(crate) source_label: String,
    pub(crate) actor_is_root: bool,
    pub(crate) notify_session_id: Option<Uuid>,
    pub(crate) note: Option<String>,
}

/// Validate and normalize an optional `--note` value.
pub(crate) fn validate_transfer_note(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || crate::pty_input::is_forbidden_pty_scalar(ch))
    {
        return Err(
            "Transfer --note cannot contain control or forbidden terminal characters".to_string(),
        );
    }
    let count = trimmed.chars().count();
    if count > TRANSFER_NOTE_MAX_CHARS {
        return Err(format!(
            "Transfer --note exceeds maximum length of {TRANSFER_NOTE_MAX_CHARS} characters \
             (got {count})"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn format_bot_candidates(bots: &[ConfiguredBotSummary]) -> String {
    bots.iter()
        .map(|bot| format!("{} (id={})", bot.label, bot.id))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Resolve a configured bot without ever exposing bot tokens.
pub(crate) fn resolve_configured_bot<'a>(
    bots: &'a [ConfiguredBotSummary],
    bot_id: Option<&str>,
    bot_label: Option<&str>,
) -> Result<&'a ConfiguredBotSummary, String> {
    if bots.is_empty() {
        return Err(
            "No Telegram bots are configured. Configure a bot in Settings first.".to_string(),
        );
    }
    if bot_id.is_some() && bot_label.is_some() {
        return Err("Specify at most one of --bot-id or --bot-label".to_string());
    }
    if let Some(id) = bot_id {
        return bots.iter().find(|bot| bot.id == id).ok_or_else(|| {
            format!(
                "Telegram bot id '{id}' not found. Configured bots: {}",
                format_bot_candidates(bots)
            )
        });
    }
    if let Some(label) = bot_label {
        let matches: Vec<&ConfiguredBotSummary> =
            bots.iter().filter(|bot| bot.label == label).collect();
        return match matches.as_slice() {
            [only] => Ok(*only),
            [] => Err(format!(
                "Telegram bot label '{label}' not found. Configured bots: {}",
                format_bot_candidates(bots)
            )),
            many => {
                let candidates = many
                    .iter()
                    .map(|bot| format!("{} (id={})", bot.label, bot.id))
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(format!(
                    "Multiple Telegram bots match label '{label}'; specify --bot-id. \
                     Candidates: {candidates}"
                ))
            }
        };
    }
    if let [only] = bots {
        return Ok(only);
    }
    Err(format!(
        "Multiple Telegram bots are configured; specify --bot-id or --bot-label. \
         Available bots: {}",
        format_bot_candidates(bots)
    ))
}

/// Format the Telegram chat notification message for a transfer, assign, detach,
/// or root-revoke operation.
pub(crate) fn format_chat_notice(
    status: TransferStatus,
    bot_label: &str,
    from_label: Option<&str>,
    to_label: Option<&str>,
    root_revoked: bool,
    note: Option<&str>,
) -> String {
    let mut message = match status {
        TransferStatus::Transferred => {
            let from = from_label.unwrap_or("unknown");
            let to = to_label.unwrap_or("unknown");
            format!("[AgentsCommander] Telegram transferred: {from} -> {to} (bot: {bot_label}).")
        }
        TransferStatus::Assigned => {
            let to = to_label.unwrap_or("unknown");
            format!(
                "[AgentsCommander] Telegram assigned to {to} \
                 by agentscommander://root-agent (bot: {bot_label})."
            )
        }
        TransferStatus::Detached if root_revoked => {
            let from = from_label.unwrap_or("unknown");
            format!(
                "[AgentsCommander] Telegram revoked from {from} \
                 by agentscommander://root-agent (bot: {bot_label})."
            )
        }
        TransferStatus::Detached => {
            let from = from_label.unwrap_or("unknown");
            format!("[AgentsCommander] Telegram disconnected from {from} (bot: {bot_label}).")
        }
    };
    if let Some(note) = note {
        message.push_str(" Note: ");
        message.push_str(note);
    }
    message
}

/// Format the internal PTY notice injected into the target or revoked session.
///
/// Always appends `\n\r` so `pty::inject::preflight` strips it on `send_enter`
/// shells and preserves the line break on plain shells.
pub(crate) fn format_agent_notice(
    status: TransferStatus,
    bot_label: &str,
    bot_id: &str,
    from_label: Option<&str>,
    note: Option<&str>,
) -> String {
    let mut message = match status {
        TransferStatus::Transferred => {
            let from = from_label.unwrap_or("unknown");
            format!(
                "[AgentsCommander] Telegram bot '{bot_label}' ({bot_id}) has been transferred \
                 to this session from {from}. Incoming Telegram messages will now arrive here."
            )
        }
        TransferStatus::Assigned => format!(
            "[AgentsCommander] Telegram bot '{bot_label}' ({bot_id}) has been assigned \
             to this session by agentscommander://root-agent. \
             Incoming Telegram messages will now arrive here."
        ),
        TransferStatus::Detached => format!(
            "[AgentsCommander] Telegram bot '{bot_label}' ({bot_id}) has been detached \
             from this session by agentscommander://root-agent. \
             This session is no longer connected to Telegram."
        ),
    };
    if let Some(note) = note {
        match status {
            TransferStatus::Transferred | TransferStatus::Assigned => {
                message.push_str(" Handoff note: ");
            }
            TransferStatus::Detached => {
                message.push_str(" Note: ");
            }
        }
        message.push_str(note);
    }
    message.push_str("\n\r");
    message
}

#[cfg(test)]
mod tests;
