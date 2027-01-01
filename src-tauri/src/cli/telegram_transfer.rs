//! `telegram-transfer` CLI verb: transfers, assigns, or detaches a live
//! Telegram bot bridge via the daemon mailbox outbox without touching bot
//! tokens. Owns `TelegramTransferArgs`, local request validation, outbox
//! delivery, and §1440 single-loop polling (`0` JSON receipt, `1` local
//! validation / auth / daemon rejection, `2` timeout or unexpected response).
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::{ArgGroup, Args};
use uuid::Uuid;

use crate::cli::self_clear::resolve_self_clear_sender;
use crate::cli::token::validate_cli_token;
use crate::config::{agent_local_dir_name, config_dir};
use crate::filesystem::{app_outbox_pointer, directories, documents};
use crate::phone::types::{
    outbox_delivered_receipt, outbox_message_file, outbox_rejected_reason, OutboxMessage,
};
use crate::telegram::transfer_contract::{
    validate_transfer_note, DetachRequestBody, TransferRequestBody, TELEGRAM_DETACH_ACTION,
    TELEGRAM_TRANSFER_ACTION,
};

const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Args, Debug, PartialEq, Eq)]
#[command(
    group(ArgGroup::new("operation").required(true)),
    after_help = "\
Transfer, assign, or detach a live Telegram bot bridge without exposing bot tokens.\n\n\
PRECONDITION: The target session must already be awake with a live terminal PTY. This command \
never wakes or spawns a session implicitly.\n\n\
PERMISSIONS:\n  \
- Non-Root agent holding a Telegram bot: may transfer to another awake agent in the same room \
or to agentscommander://root-agent, or --detach its own bridge.\n  \
- Root Agent: may assign an idle bot or transfer an active bot to a room orchestrator \
(<project>:<room>), a Temporary Room (agentscommander://temp-room/trNN), or itself \
(agentscommander://root-agent), and may --detach its own bridge or revoke another session's \
bridge with --detach --from <TARGET> (or by --bot-id / --bot-label).\n\n\
NOTIFICATIONS: The daemon automatically posts a notice to the Telegram chat and injects an \
internal notice into the receiving or revoked agent's terminal when awake. Include --note \
(single-line, max 280 chars) to add context to both notices.\n\n\
OUTPUT (JSON on stdout): {\"action\",\"status\",\"botId\",\"botLabel\",\"from\",\
\"fromSessionId\",\"to\",\"toSessionId\",\"notifications\":{\"telegramChat\":{\"sent\",\
\"error\"},\"agentNotice\":{\"sent\",\"skipped\",\"error\"}}}.\n\n\
EXIT CODES:\n  \
0 - Completed (status is transferred, assigned, or detached); JSON receipt printed to stdout.\n  \
1 - Validation error, invalid token, or daemon rejection; error printed to stderr.\n  \
2 - Timeout (outcome unknown) or malformed/unexpected daemon response; error printed to stderr."
)]
pub struct TelegramTransferArgs {
    /// Session token from `AGENTSCOMMANDER_TOKEN` (never echoed in errors).
    #[arg(long)]
    pub token: Option<String>,

    /// Agent root directory (required; pass `AGENTSCOMMANDER_ROOT`).
    #[arg(long)]
    pub root: Option<String>,

    /// Target session to receive the Telegram bot (conflicts with --detach).
    #[arg(long, conflicts_with = "detach", group = "operation")]
    pub to: Option<String>,

    /// Detach or revoke a live Telegram bot bridge (conflicts with --to).
    #[arg(long, conflicts_with = "to", group = "operation")]
    pub detach: bool,

    /// Holder session to revoke the Telegram bot from (Root Agent only; requires --detach).
    #[arg(long, requires = "detach", conflicts_with = "to")]
    pub from: Option<String>,

    /// Configured Telegram bot ID (conflicts with --bot-label).
    #[arg(long, conflicts_with = "bot_label")]
    pub bot_id: Option<String>,

    /// Configured Telegram bot label (conflicts with --bot-id).
    #[arg(long, conflicts_with = "bot_id")]
    pub bot_label: Option<String>,

    /// Optional brief handoff or detach note (max 280 chars, single-line).
    #[arg(long)]
    pub note: Option<String>,

    /// Seconds to wait for the daemon's response (default: 30).
    #[arg(long, default_value = "30")]
    pub timeout: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PollOutcome {
    code: i32,
    stdout: Option<String>,
    stderr: Option<String>,
}

fn build_action_and_body(
    args: &TelegramTransferArgs,
    note: Option<String>,
) -> Result<(&'static str, String), String> {
    match (args.to.as_deref(), args.detach) {
        (Some(raw_to), false) => {
            if args.from.is_some() {
                return Err("--from requires --detach".to_string());
            }
            let to = raw_to.trim();
            if to.is_empty() {
                return Err("--to must not be empty".to_string());
            }
            let payload = TransferRequestBody {
                to: to.to_string(),
                bot_id: args.bot_id.clone(),
                bot_label: args.bot_label.clone(),
                note,
            };
            let body = serde_json::to_string(&payload)
                .map_err(|err| format!("failed to serialize transfer request: {err}"))?;
            Ok((TELEGRAM_TRANSFER_ACTION, body))
        }
        (None, true) => {
            let from = match args.from.as_deref() {
                Some(raw_from) => {
                    let trimmed = raw_from.trim();
                    if trimmed.is_empty() {
                        return Err("--from must not be empty".to_string());
                    }
                    Some(trimmed.to_string())
                }
                None => None,
            };
            let payload = DetachRequestBody {
                from,
                bot_id: args.bot_id.clone(),
                bot_label: args.bot_label.clone(),
                note,
            };
            let body = serde_json::to_string(&payload)
                .map_err(|err| format!("failed to serialize detach request: {err}"))?;
            Ok((TELEGRAM_DETACH_ACTION, body))
        }
        (Some(_), true) => Err("--to and --detach cannot be used together".to_string()),
        (None, false) => Err("Specify either --to <TARGET> or --detach".to_string()),
    }
}

/// Validate local arguments (`--note`, target trimming, flag consistency) and
/// build the pre-routing `OutboxMessage` for the daemon mailbox.
fn build_outbox_message(
    args: &TelegramTransferArgs,
    sender: String,
    msg_id: &str,
    request_id: &str,
) -> Result<OutboxMessage, String> {
    let note = validate_transfer_note(args.note.as_deref())?;
    if args.bot_id.is_some() && args.bot_label.is_some() {
        return Err("Specify at most one of --bot-id or --bot-label".to_string());
    }
    let (action, body) = build_action_and_body(args, note)?;
    Ok(OutboxMessage {
        id: msg_id.to_string(),
        token: args.token.clone(),
        from: sender,
        to: String::new(),
        body,
        mode: String::new(),
        get_output: false,
        request_id: Some(request_id.to_string()),
        sender_agent: None,
        preferred_agent: String::new(),
        requested_profile: None,
        effective_agent_id: None,
        effective_profile: None,
        profile_fallback_applied: false,
        dispatch_not_applied: None,
        priority: "normal".to_string(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        command: None,
        action: Some(action.to_string()),
        target: None,
        force: None,
        timeout_secs: None,
        switch_coding_agent: None,
        switch_profile: None,
        dry_run: None,
        quiet_period_ms: None,
        pty_input: None,
    })
}

/// Map the daemon's response JSON payload to the CLI exit code:
/// `0` for `transferred` / `assigned` / `detached`, `2` otherwise.
fn interpret_response_exit_code(content: &str) -> i32 {
    let Ok(resp) = serde_json::from_str::<serde_json::Value>(content) else {
        return 2;
    };
    match resp.get("status").and_then(serde_json::Value::as_str) {
        Some("transferred" | "assigned" | "detached") => 0,
        _ => 2,
    }
}

fn format_no_response_error(
    action: &str,
    timeout_secs: u64,
    request_id: &str,
    msg_id: &str,
    delivered_seen: bool,
) -> String {
    if delivered_seen {
        format!(
            "{action} delivered but daemon did not write a response within \
             {timeout_secs}s; outcome unknown (request {request_id}, message {msg_id})"
        )
    } else {
        format!(
            "{action}: no confirmation within {timeout_secs}s; outcome unknown \
             (request {request_id}, message {msg_id} still queued or in progress)"
        )
    }
}

fn outbox_directory(is_root: bool, ac_dir: &Path) -> PathBuf {
    app_outbox_pointer::directory(is_root.then(config_dir).flatten().as_deref(), ac_dir)
}

fn write_outbox_request(
    outbox_dir: &Path,
    msg_id: &str,
    message: &OutboxMessage,
) -> Result<(), String> {
    directories::ensure_cli_outbox(outbox_dir)
        .map_err(|err| format!("failed to create outbox directory: {err}"))?;
    let json = serde_json::to_string_pretty(message)
        .map_err(|err| format!("failed to serialize message: {err}"))?;
    let outbox_path = outbox_message_file(outbox_dir, msg_id);
    documents::write_cli_outbox_message(&outbox_path, json.as_bytes())
        .map_err(|err| format!("failed to write outbox file: {err}"))
}

fn poll_transfer_response(
    outbox_dir: &Path,
    ac_dir: &Path,
    action: &str,
    request_id: &str,
    msg_id: &str,
    timeout: Duration,
) -> PollOutcome {
    let delivered_path = outbox_delivered_receipt(outbox_dir, msg_id);
    let rejected_reason_path = outbox_rejected_reason(outbox_dir, msg_id);
    let response_path = outbox_message_file(&ac_dir.join("responses"), request_id);
    let start = Instant::now();

    loop {
        if directories::cli_outbox_artifact_exists(&response_path) {
            // §1440 F1: keep polling if the response file is mid-write (non-atomic).
            if let Ok(content) = documents::read_cli_outbox_text(&response_path) {
                if serde_json::from_str::<serde_json::Value>(&content).is_ok() {
                    let trimmed = content.trim().to_string();
                    let code = interpret_response_exit_code(&trimmed);
                    let stderr = (code != 0).then(|| {
                        format!(
                            "Error: {action} returned unexpected response status \
                             (request {request_id})"
                        )
                    });
                    return PollOutcome {
                        code,
                        stdout: Some(trimmed),
                        stderr,
                    };
                }
            }
        }
        if directories::cli_outbox_artifact_exists(&rejected_reason_path) {
            let reason = documents::read_cli_outbox_text(&rejected_reason_path)
                .unwrap_or_else(|_| "unknown reason".to_string());
            let trimmed = reason.trim();
            let detail = if trimmed.is_empty() {
                "unknown reason"
            } else {
                trimmed
            };
            return PollOutcome {
                code: 1,
                stdout: None,
                stderr: Some(format!("Error: {action} rejected - {detail}")),
            };
        }
        let elapsed = start.elapsed();
        if elapsed >= timeout {
            let delivered = directories::cli_outbox_artifact_exists(&delivered_path);
            let msg =
                format_no_response_error(action, timeout.as_secs(), request_id, msg_id, delivered);
            return PollOutcome {
                code: 2,
                stdout: None,
                stderr: Some(format!("Error: {msg}")),
            };
        }
        std::thread::sleep(POLL_INTERVAL.min(timeout - elapsed));
    }
}

fn wait_for_transfer_response(
    outbox_dir: &Path,
    ac_dir: &Path,
    action: &str,
    request_id: &str,
    msg_id: &str,
    timeout: Duration,
) -> i32 {
    let outcome = poll_transfer_response(outbox_dir, ac_dir, action, request_id, msg_id, timeout);
    if let Some(stdout) = outcome.stdout {
        crate::cli_println!("{stdout}");
    }
    if let Some(stderr) = outcome.stderr {
        eprintln!("{stderr}");
    }
    outcome.code
}

pub fn execute(args: TelegramTransferArgs) -> i32 {
    let Some(root) = args.root.as_deref().filter(|r| !r.trim().is_empty()) else {
        eprintln!("Error: --root is required.");
        return 1;
    };

    let is_root = match validate_cli_token(&args.token) {
        Ok((_, privileged)) => privileged,
        Err(msg) => {
            eprintln!("{msg}");
            return 1;
        }
    };

    let sender = resolve_self_clear_sender(root);
    let msg_id = Uuid::new_v4().to_string();
    let request_id = Uuid::new_v4().to_string();
    let message = match build_outbox_message(&args, sender, &msg_id, &request_id) {
        Ok(message) => message,
        Err(err) => {
            eprintln!("Error: {err}");
            return 1;
        }
    };

    let ac_dir = PathBuf::from(root).join(agent_local_dir_name());
    let outbox_dir = outbox_directory(is_root, &ac_dir);
    if let Err(err) = write_outbox_request(&outbox_dir, &msg_id, &message) {
        eprintln!("Error: {err}");
        return 1;
    }

    let action = message
        .action
        .as_deref()
        .unwrap_or(TELEGRAM_TRANSFER_ACTION);
    wait_for_transfer_response(
        &outbox_dir,
        &ac_dir,
        action,
        &request_id,
        &msg_id,
        Duration::from_secs(args.timeout),
    )
}

#[cfg(test)]
mod tests;
