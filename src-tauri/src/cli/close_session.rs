//! `close-session` CLI verb: lets the Root Agent, a room orchestrator or the master/root token
//! close another agent's sessions, under the shared close rule. Resolves `--target`, checks
//! that rule (`teams::authorize_close_session`, skipped for master/root tokens), writes a
//! `close-session` `OutboxMessage`, then polls one deadline (`--timeout` + 60s) for the
//! daemon's `responses/<request_id>.json` or a rejection. Owns `CloseSessionArgs` and the
//! exit-code contract (0 known status, 1 auth/IO/rejected, 2 outcome unknown). The actual
//! shutdown runs in the daemon mailbox, not here.

use clap::Args;
use std::path::PathBuf;
use uuid::Uuid;

use crate::config::teams;
use crate::filesystem::{directories, documents};
use crate::phone::types::OutboxMessage;

use super::send::{agent_name_from_root, session_sender_for_root};

/// §1440: colchon fijo de la espera de response, sumado a `--timeout`.
/// Cubre pickup (p90 10.1s observado), el probe de restore (5s), el
/// overshoot del handler sobre `--timeout` (max +3.5s observado) y la
/// escritura del response. Default total: 30 + 60 = 90s, igual que el
/// default de `send --confirm-timeout`. No escala con la cantidad de
/// sesiones del target: el CLI no la conoce (el daemon resuelve el target
/// recien en `handle_close_session` y cierra secuencialmente, ~`--timeout`
/// por sesion); expirar reporta "outcome unknown" (exit 2), no fallo.
const RESPONSE_WAIT_OVERHEAD_SECS: u64 = 60;

fn response_wait_budget(timeout_secs: u32) -> std::time::Duration {
    std::time::Duration::from_secs(u64::from(timeout_secs) + RESPONSE_WAIT_OVERHEAD_SECS)
}

/// §1440: mensaje de expiracion de la espera unica. `delivered_seen` decide
/// el sabor: el daemon termino y el response no aparecio donde el CLI
/// pollea, o no hay todavia rastro terminal del mensaje. Ambos ids van
/// etiquetados con su artefacto: `request` = responses/<`request_id>.json`,
/// `message` = outbox|delivered/<`msg_id>.json` y las lineas de app.log.
fn format_no_response_error(
    budget_secs: u64,
    request_id: &str,
    msg_id: &str,
    delivered_seen: bool,
) -> String {
    if delivered_seen {
        format!(
            "close-session delivered but daemon did not write a response within \
             {budget_secs}s; outcome unknown (request {request_id}, message {msg_id})"
        )
    } else {
        format!(
            "close-session: no confirmation within {budget_secs}s; outcome unknown \
             (request {request_id}, message {msg_id} still queued or in progress). The daemon \
             may still be closing sessions in the background: closing several sessions takes \
             about sessions x --timeout seconds and this wait budgets one. Verify with \
             list-peers-lean before retrying."
        )
    }
}

/// Pure: decide CLI exit code from the daemon's response body.
/// §224 G2 — exit codes:
///   0  — known status (closed | `already_closed` | `no_match` | `restore_in_progress`).
///   2  — unparseable JSON, missing `status` field, non-string status, or
///        unknown status value. Distinct from 1 (used elsewhere for auth/IO
///        failures) so scripts can distinguish "daemon spoke incoherently"
///        from "daemon refused".
///
/// Note: this contract applies only when the daemon successfully wrote a
/// response file the CLI could read. The orthogonal no-response path at the
/// end of `execute()` is NOT routed through this helper; see the single
/// response-poll loop (§1440). That fallback ALSO returns exit 2 (§224
/// G-IMPL-3): if no response appeared within the wait budget, whether or not
/// the message reached delivered/, the session's state is unknown (daemon
/// crashed mid-handle, response landed at an undeliverable path, still in
/// flight, or still queued). "Outcome unknown" belongs in the exit-2 class;
/// exit 0 or a fabricated failure here would re-create the silent-success /
/// false-timeout surfaces this exit code exists to prevent.
fn interpret_close_response_exit_code(content: &str) -> i32 {
    let resp: serde_json::Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(_) => return 2,
    };
    let Some(status) = resp.get("status").and_then(|v| v.as_str()) else {
        return 2;
    };
    match status {
        "closed" | "already_closed" | "no_match" | "restore_in_progress" => 0,
        _ => 2,
    }
}

/// Print a human-readable status line on stdout, after the JSON response.
/// §224 G7 — AC #2 requires "stdout message such as `No sessions matched ...`".
/// JSON is preserved for scripts; the prose line satisfies the literal AC text.
fn print_status_prose(content: &str) {
    let Ok(resp) = serde_json::from_str::<serde_json::Value>(content) else {
        return;
    };
    let target = resp.get("target").and_then(|v| v.as_str()).unwrap_or("");
    match resp.get("status").and_then(|v| v.as_str()) {
        Some("no_match") => {
            crate::cli_println!("No sessions matched '{}' — nothing to close.", target);
        }
        Some("already_closed") => {
            crate::cli_println!(
                "Session for '{}' already closed (raced before destroy).",
                target
            );
        }
        Some("restore_in_progress") => {
            crate::cli_println!(
                "Daemon is still restoring sessions; '{}' may exist once restore completes. \
                 Retry in a few seconds.",
                target
            );
        }
        // "closed" is self-explanatory from the JSON output.
        _ => {}
    }
}

#[derive(Args)]
#[command(after_help = "\
AUTHORIZATION: The Root Agent can close any subagent or orchestrator in a room of a \
registered project, but not itself. An orchestrator can close only subagents of its own team \
in its own room. Other agents cannot close sessions. If more than one known project has the \
target's project name, the request is rejected and no session is closed. Known projects are \
the registered projects the app has loaded, their immediate child projects, and the projects \
of room agents in sessions the app lists, including exited sessions. The request is also \
rejected if the project of such a session cannot be found. The master/root token bypasses \
these checks.\n\n\
BEHAVIOR: By default, graceful shutdown is used — an exit command is injected into \
the agent's PTY (e.g., /exit for Claude Code) and the system waits for clean exit. \
If the agent doesn't exit within --timeout seconds, it falls back to force-kill. \
Use --force to skip graceful shutdown and kill immediately. \
The CLI waits --timeout + 60 seconds for the daemon's response. A target with several \
sessions is closed sequentially (about --timeout each) and can outlast the wait: exit 2 \
then means outcome unknown, the close keeps running server-side and is not cancelled; \
verify with list-peers-lean.\n\n\
DISCOVERY: --target takes `<project>:<room>/<agent>`: the project folder name, the room \
folder under the project's `.ac` folder, and the agent name without `__agent_`. \
`list-peers-lean --snapshot-targets` lists every room orchestrator and member of registered \
projects for the Root Agent, and the subagents of its own room for an orchestrator; use each \
entry's `name`. That list grants no authority, skips agents that fail identity checks, and \
fails if two projects it scans (registered projects and the projects directly inside them) \
share a name, or one folder is found twice; then write the name yourself. For the Root Agent, \
the default `list-peers-lean` shows orchestrators and Temporary Rooms, not subagents. \
Temporary Rooms are not valid targets.")]
pub struct CloseSessionArgs {
    /// Session token from `AGENTSCOMMANDER_TOKEN`. Shape-validated in the CLI;
    /// per-session authorization happens at the daemon mailbox. See `--help` TOKEN VALIDATION
    /// MODEL.
    #[arg(long)]
    pub token: Option<String>,

    /// Agent root directory (required). Your working directory — used to derive your agent name
    #[arg(long)]
    pub root: Option<String>,

    /// Target room agent: "<project>:<room>/<agent>" (e.g., "myproject:room-1-ac-devs/dev-rust"),
    /// or a room-local name (e.g., "room-1-ac-devs/dev-rust") resolved when unambiguous across
    /// your project paths. See DISCOVERY.
    #[arg(long)]
    pub target: String,

    /// Force-kill immediately, skipping graceful shutdown
    #[arg(long)]
    pub force: bool,

    /// Graceful shutdown timeout in seconds per session (default: 30). The CLI also waits
    /// this plus 60 seconds for the daemon's response.
    #[arg(long, default_value = "30")]
    pub timeout: u32,
}

pub fn execute(args: CloseSessionArgs) -> i32 {
    let root = match args.root {
        Some(ref r) => r.clone(),
        None => {
            log::error!("--root is required. Specify your agent's root directory.");
            eprintln!("Error: --root is required. Specify your agent's root directory.");
            return 1;
        }
    };

    // Validate token
    let is_root = match crate::cli::token::validate_cli_token(&args.token) {
        Ok((_token, root)) => root,
        Err(msg) => {
            log::error!("{msg}");
            eprintln!("{msg}");
            return 1;
        }
    };

    // Pre-validate coordinator authorization.
    // Check master token from LocalDir as additional bypass (independent of validate_cli_token).
    let is_master = is_root || {
        if let Some(ref token_str) = args.token {
            crate::filesystem::master_token::matches(
                crate::config::config_dir().as_deref(),
                token_str,
            )
        } else {
            false
        }
    };

    let sender = close_session_sender(&root, is_master);

    // Resolve --target against known projects (Decision 2 / §AR2-shared).
    // Belt-and-braces alongside the mailbox-side resolver at handle_close_session
    // entry (§AR2-G1). Fail-fast at the CLI gives users immediate feedback on
    // ambiguous or unknown targets without writing to the outbox.
    let settings = match crate::config::settings::load_settings_for_cli_strict() {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("Error: {error}");
            return 1;
        }
    };
    let resolved_target =
        match crate::config::teams::resolve_agent_target(&args.target, &settings.project_paths) {
            Ok(fqn) => fqn,
            Err(e) => {
                log::error!("{e}");
                eprintln!("Error: {e}");
                return 1;
            }
        };

    if !is_master {
        if let Err(reason) =
            teams::authorize_close_session(&sender, &resolved_target, &settings.project_paths, &[])
        {
            log::error!("{reason}");
            eprintln!("Error: {reason}");
            return 1;
        }
    }

    let msg_id = Uuid::new_v4().to_string();
    let request_id = Uuid::new_v4().to_string();

    let message = close_session_message(
        args.token,
        sender,
        resolved_target,
        &request_id,
        &msg_id,
        args.force,
        args.timeout,
    );

    // Write to outbox — use app outbox for root/master token, else agent's outbox
    let ac_dir = PathBuf::from(&root).join(crate::config::agent_local_dir_name());
    let outbox_dir = close_session_outbox(&ac_dir, is_root);

    if let Err(e) = directories::ensure_cli_outbox(&outbox_dir) {
        log::error!("failed to create outbox directory: {e}");
        eprintln!("Error: failed to create outbox directory: {e}");
        return 1;
    }

    let outbox_path = crate::phone::types::outbox_message_file(&outbox_dir, &msg_id);
    let json = match serde_json::to_string_pretty(&message) {
        Ok(j) => j,
        Err(e) => {
            log::error!("failed to serialize message: {e}");
            eprintln!("Error: failed to serialize message: {e}");
            return 1;
        }
    };

    if let Err(e) = documents::write_cli_outbox_message(&outbox_path, json.as_bytes()) {
        log::error!("failed to write outbox file: {e}");
        eprintln!("Error: failed to write outbox file: {e}");
        return 1;
    }

    wait_for_close_response(&outbox_dir, &ac_dir, &request_id, &msg_id, args.timeout)
}

/// Master/root-token requests keep the path-derived sender. The daemon uses it to find the
/// response directory for messages from the app outbox.
fn close_session_sender(root: &str, is_master: bool) -> String {
    if is_master {
        agent_name_from_root(root)
    } else {
        session_sender_for_root(root)
    }
}

fn close_session_outbox(ac_dir: &std::path::Path, is_root: bool) -> PathBuf {
    crate::filesystem::app_outbox_pointer::directory(
        is_root.then(crate::config::config_dir).flatten().as_deref(),
        ac_dir,
    )
}

fn close_session_message(
    token: Option<String>,
    sender: String,
    resolved_target: String,
    request_id: &str,
    msg_id: &str,
    force: bool,
    timeout_secs: u32,
) -> OutboxMessage {
    OutboxMessage {
        id: msg_id.to_string(),
        token,
        from: sender,
        to: resolved_target.clone(),
        body: String::new(),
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
        action: Some("close-session".to_string()),
        target: Some(resolved_target),
        force: Some(force),
        timeout_secs: Some(timeout_secs),
        switch_coding_agent: None,
        switch_profile: None,
        dry_run: None,
        quiet_period_ms: None,
        pty_input: None,
    }
}

fn wait_for_close_response(
    outbox_dir: &std::path::Path,
    ac_dir: &std::path::Path,
    request_id: &str,
    msg_id: &str,
    timeout_secs: u32,
) -> i32 {
    // §1440: espera unica del veredicto terminal del daemon. El daemon escribe
    // rejected/<msg_id>.reason.txt al rechazar (antes de tocar sesiones),
    // responses/<request_id>.json al terminar, y mueve el mensaje a delivered/
    // SOLO DESPUES de escribir el response (ultima linea de
    // handle_close_session). Pollear el response subsume la vieja espera de
    // "delivery confirmation", cuyo presupuesto fijo de 30s expiraba durante
    // cierres graceful normales de ~30s y reportaba un timeout falso (97.9%
    // de los graceful).
    let delivered_path = crate::phone::types::outbox_delivered_receipt(outbox_dir, msg_id);
    let rejected_reason_path = crate::phone::types::outbox_rejected_reason(outbox_dir, msg_id);

    let responses_dir = ac_dir.join("responses");
    let response_path = responses_dir.join(format!("{request_id}.json"));
    let budget = response_wait_budget(timeout_secs);
    let poll = std::time::Duration::from_millis(250);
    let start = std::time::Instant::now();

    loop {
        if directories::cli_outbox_artifact_exists(&response_path) {
            // §1440 F1: the daemon writes this file with std::fs::write (no
            // atomic rename) and, in the common case, TWICE (mailbox.rs
            // handle_close_session, §224 A.6 dual-write: the outbox-derived
            // write and the resolved-sender write land on the same file,
            // with an .await in between), so a poll tick can observe it
            // empty or truncated. An artifact that does not parse yet is
            // NOT a terminal verdict: keep polling; the next tick reads the
            // completed file. A genuinely malformed response (daemon bug)
            // or a persistent read failure therefore reports exit 2 at the
            // deadline instead of an immediate 2 (or a fabricated 1).
            if let Ok(content) = documents::read_cli_outbox_text(&response_path) {
                if serde_json::from_str::<serde_json::Value>(&content).is_ok() {
                    crate::cli_println!("{}", content);
                    // §224 G7 — print a human-readable prose line for no_match
                    // / already_closed / restore_in_progress so AC #2's
                    // "stdout message such as `No sessions matched ...`" lands
                    // even when callers don't parse the JSON.
                    print_status_prose(&content);
                    // §224 G2 — validate the daemon's contract: known status
                    // → exit 0; missing / unknown status → exit 2. (Content
                    // that does not parse never reaches this call: the §1440
                    // F1 gate above keeps polling instead.)
                    return interpret_close_response_exit_code(&content);
                }
            }
        }
        if directories::cli_outbox_artifact_exists(&rejected_reason_path) {
            let reason = documents::read_cli_outbox_text(&rejected_reason_path)
                .unwrap_or_else(|_| "unknown reason".to_string());
            let trimmed = reason.trim();
            log::error!("close-session rejected — {trimmed}");
            eprintln!("Error: close-session rejected — {trimmed}");
            return 1;
        }
        if start.elapsed() >= budget {
            // §1440 / §224 G-IMPL-3: no response within the budget. The
            // session's terminal state is UNKNOWN: the daemon may still be
            // closing sessions, may have crashed mid-handle, or the response
            // may have landed at an undeliverable path (G-IMPL-2 + a non-
            // enumerable --root). Exit 2 ("outcome unknown"), never a
            // fabricated failure. Prose to stderr, not stdout, so script
            // consumers don't mistake it for the happy-path JSON.
            let m = format_no_response_error(
                budget.as_secs(),
                request_id,
                msg_id,
                directories::cli_outbox_artifact_exists(&delivered_path),
            );
            log::error!("{m}");
            eprintln!("Error: {m}");
            return 2;
        }
        std::thread::sleep(poll);
    }
}

#[cfg(test)]
mod tests;
