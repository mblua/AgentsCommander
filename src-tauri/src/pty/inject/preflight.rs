//! Text preflight, shell profile classification, and blocked-close notice
//! validation/permit dispatch for PTY injection. Runs pre-write checks (deferred
//! for peer wakes and blocked-close notices, refreshed for internal notices),
//! strips the wake render's trailing `\n\r` on `send_enter` shells, formats the
//! closed-catalog Spanish blocker notice, and acquires policy-preserving notice
//! permits without importing the parent `inject` module.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use uuid::Uuid;

use crate::errors::AppError;
use crate::pty::backend_kind::SessionBackendKind;
use crate::pty::manager::{PtyInputPermit, PtyManager};
use crate::pty::response_close::{Blocker, ResponseCloseState, ResponseRouteIdentity};
use crate::session::manager::{CarrierSnapshot, SessionManager};
use crate::session::session::{Session, SessionStatus};

const DIAG_TARGET: &str = "agentscommander_lib::response_close_diag";
const BLOCKED_CLOSE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) const BLOCKED_CLOSE_TEXT_WRITE_FAILED: &str = "text_write_failed";
pub(super) const BLOCKED_CLOSE_ENTER_1_FAILED: &str = "enter_1_failed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PtyInjectionProfile {
    Established,
    Cursor,
    Pi,
    /// Exact-stem `hermes`, `opencode`, and `grok` CLIs: canonical delayed
    /// submit sequence, but no clear/compact, maintenance, or handoff
    /// capabilities.
    ExplicitSubmit,
    Unsupported,
}

pub(super) fn shell_file_stem(shell: &str) -> String {
    std::path::Path::new(shell.trim())
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(shell.trim())
        .to_lowercase()
}

/// Classify a direct shell from its trimmed file stem. `claude*`/`codex*` use
/// prefix matching; `agy`/`antigravity`, `agent`, `pi`, and the exact-stem
/// `hermes`/`opencode`/`grok` use exact matching.
pub(super) fn pty_injection_profile(shell: &str) -> PtyInjectionProfile {
    let stem = shell_file_stem(shell);
    if stem.starts_with("claude")
        || stem.starts_with("codex")
        || matches!(stem.as_str(), "agy" | "antigravity")
    {
        PtyInjectionProfile::Established
    } else if stem == "agent" {
        PtyInjectionProfile::Cursor
    } else if stem == "pi" {
        PtyInjectionProfile::Pi
    } else if matches!(stem.as_str(), "hermes" | "opencode" | "grok") {
        PtyInjectionProfile::ExplicitSubmit
    } else {
        PtyInjectionProfile::Unsupported
    }
}

/// Returns true when the direct shell command uses the canonical delayed Enter
/// sequence for pasted text blocks: Claude, Codex, Antigravity, Cursor `agent`,
/// and the exact-stem `pi`, `hermes`, `opencode`, and `grok` CLIs.
/// Classification is lexical: it uses only the trimmed shell file stem and does
/// not inspect shell arguments or wrapper contents.
pub(crate) fn needs_explicit_enter(shell: &str) -> bool {
    !matches!(
        pty_injection_profile(shell),
        PtyInjectionProfile::Unsupported
    )
}

/// Canonical injector check for trusted internal notices. Rejects root, exited,
/// agentless, and plain-shell records before the caller's final check.
pub(super) fn validate_supported_agent_session(
    session: &Session,
    session_id: Uuid,
) -> Result<(), String> {
    if session.is_root_agent {
        return Err(format!(
            "Session {session_id} is a root session, not a supported orchestrator agent"
        ));
    }
    if matches!(session.status, SessionStatus::Exited(_)) {
        return Err(format!("Session {session_id} exited before injection"));
    }
    if session.agent_id.is_none() {
        return Err(format!(
            "Session {session_id} has no configured coding-agent identity"
        ));
    }
    if !needs_explicit_enter(&session.shell) {
        return Err(format!(
            "Session {} shell '{}' is not a supported coding-agent CLI",
            session_id, session.shell
        ));
    }
    Ok(())
}

pub(crate) struct BlockedCloseTarget {
    pub(crate) member: ResponseRouteIdentity,
    pub(crate) selection_nonce: Uuid,
    pub(crate) shell: String,
    pub(crate) agent_id: Option<String>,
    pub(crate) blocker: Blocker,
    pub(crate) count: usize,
}

#[cfg(test)]
type PreProofBarrier = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[cfg(test)]
static PRE_PROOF_BARRIER: Mutex<Option<PreProofBarrier>> = Mutex::new(None);

#[cfg(test)]
static GUARDED_REJECTION: Mutex<Option<&'static str>> = Mutex::new(None);

#[cfg(test)]
impl BlockedCloseTarget {
    pub(crate) fn arm_pre_proof_barrier_for_test(
        entered: tokio::sync::oneshot::Sender<()>,
        release: tokio::sync::oneshot::Receiver<()>,
    ) {
        let previous = PRE_PROOF_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace((entered, release));
        assert!(previous.is_none(), "pre-proof barrier already armed");
    }

    pub(crate) fn clear_pre_proof_barrier_for_test() {
        let _ = PRE_PROOF_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    pub(crate) fn reset_guarded_rejection_for_test() {
        *GUARDED_REJECTION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    pub(crate) fn take_guarded_rejection_for_test() -> Option<&'static str> {
        GUARDED_REJECTION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}

#[cfg(test)]
async fn pause_pre_proof_barrier() {
    let barrier = PRE_PROOF_BARRIER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some((entered, release)) = barrier {
        let _ = entered.send(());
        let _ = release.await;
    }
}

pub(super) enum HoldPolicy<'a> {
    Exempt,
    PeerWake(&'a str),
    InternalNotice,
    BlockedClose(&'a BlockedCloseTarget),
}

fn catalog_blocker_label(label: &str) -> Option<&'static str> {
    match label {
        "codebase-memory-mcp" => Some("codebase-memory-mcp"),
        "codebase-memory" => Some("codebase-memory"),
        "codex-code-mode-host" => Some("codex-code-mode-host"),
        _ => None,
    }
}

pub(crate) fn blocker_label_code(label: &str) -> &'static str {
    catalog_blocker_label(label).unwrap_or("unknown")
}

pub(super) fn format_blocked_close_notice(blocker: Blocker, count: usize) -> String {
    let label = catalog_blocker_label(blocker.label).unwrap_or("proceso desconocido");
    format!(
        "Se intentó cerrar tu sesión. Lo impide {label} (PID {}). \
         Hay {count} procesos bloqueantes. Verificá su identidad. \
         Respetá el trabajo en curso. Si lo iniciaste intencionalmente y \
         confirmás que quedó colgado, cerralo. Si necesitás intervención, \
         avisá al usuario según tus instrucciones.",
        blocker.pid
    )
}

pub(super) struct NoticeOutcomeGuard {
    selection_nonce: Uuid,
    member_id: Uuid,
    outcome: &'static str,
    partial: bool,
}

impl NoticeOutcomeGuard {
    pub(super) fn new(target: &BlockedCloseTarget) -> Self {
        Self {
            selection_nonce: target.selection_nonce,
            member_id: target.member.session_id,
            outcome: "cancelled",
            partial: false,
        }
    }

    pub(super) fn set_outcome(&mut self, outcome: &'static str) {
        self.outcome = outcome;
    }

    pub(super) fn finish(&mut self, result: Result<bool, String>) {
        match result {
            Ok(partial) => {
                self.partial = partial;
                self.outcome = "sent";
            }
            Err(error) => self.outcome = classify_blocked_close_error(&error),
        }
    }
}

impl Drop for NoticeOutcomeGuard {
    fn drop(&mut self) {
        log::info!(
            target: DIAG_TARGET,
            "response_close_diag stage=child_block_notice nonce={} member={} \
             outcome={} partial={}",
            self.selection_nonce,
            self.member_id,
            self.outcome,
            self.partial
        );
    }
}

fn validate_blocked_close_inner(
    session: Option<&Session>,
    current: &CarrierSnapshot,
    tracker: &ResponseCloseState,
    target: &BlockedCloseTarget,
) -> Result<(), &'static str> {
    let Some(session) = session else {
        return Err("missing_row");
    };
    if session.id != target.member.session_id {
        return Err("stale_session");
    }
    if current.pending_ids.contains(&session.id) {
        return Err("pending");
    }
    if matches!(session.status, SessionStatus::Exited(_)) {
        return Err("exited");
    }
    if session.is_coordinator || session.is_root_agent {
        return Err("role_changed");
    }
    if session.backend_kind != SessionBackendKind::LocalProcess
        || target.member.backend != SessionBackendKind::LocalProcess
    {
        return Err("nonlocal_backend");
    }
    if session.token != target.member.token {
        return Err("stale_token");
    }
    if current.versions.get(&session.id) != Some(&target.member.carrier_version) {
        return Err("stale_version");
    }
    if session.shell != target.shell {
        return Err("shell_changed");
    }
    if session.agent_id != target.agent_id {
        return Err("agent_changed");
    }
    if validate_supported_agent_session(session, session.id).is_err() {
        return Err("unsupported_session");
    }
    if !tracker.notice_current(&target.member) {
        return Err("stale");
    }
    Ok(())
}

pub(super) fn validate_blocked_close_session(
    session: Option<&Session>,
    current: &CarrierSnapshot,
    tracker: &ResponseCloseState,
    target: &BlockedCloseTarget,
) -> Result<(), &'static str> {
    let result = validate_blocked_close_inner(session, current, tracker, target);
    #[cfg(test)]
    if let Err(code) = result {
        *GUARDED_REJECTION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(code);
    }
    result
}

pub(super) async fn precheck_blocked_close(
    manager: &SessionManager,
    pty_manager: &Arc<Mutex<PtyManager>>,
    target: &BlockedCloseTarget,
) -> Result<ResponseCloseState, &'static str> {
    let tracker = pty_manager
        .lock()
        .map_err(|_error| "pty_manager_poisoned")?
        .response_close_state();
    manager
        .with_response_close_facts(|current| {
            let session = current
                .rows
                .iter()
                .find(|row| row.id == target.member.session_id);
            validate_blocked_close_inner(session, current, &tracker, target)
        })
        .await?;
    Ok(tracker)
}

pub(super) async fn resolve_injection_permit<F>(
    ordinary: F,
    pty_manager: &Arc<Mutex<PtyManager>>,
    hold_policy: &HoldPolicy<'_>,
) -> Result<PtyInputPermit, AppError>
where
    F: Future<Output = Result<PtyInputPermit, AppError>>,
{
    if let HoldPolicy::BlockedClose(target) = hold_policy {
        drop(ordinary);
        acquire_blocked_close_permit(pty_manager, target).await
    } else {
        ordinary.await
    }
}

async fn acquire_blocked_close_permit(
    pty_manager: &Arc<Mutex<PtyManager>>,
    target: &BlockedCloseTarget,
) -> Result<PtyInputPermit, AppError> {
    #[cfg(test)]
    pause_pre_proof_barrier().await;
    let response_close = pty_manager
        .lock()
        .map_err(|_error| AppError::PtyError("pty_manager_poisoned".to_string()))?
        .response_close_state();
    let proof = PtyManager::authority_route_proof(pty_manager, target.member.session_id)?;
    match tokio::time::timeout(
        BLOCKED_CLOSE_ACQUIRE_TIMEOUT,
        proof.acquire_notice_writer(target.member.generation, &response_close),
    )
    .await
    {
        Ok(result) => result,
        Err(_elapsed) => Err(AppError::PtyError("notice_acquire_timeout".to_string())),
    }
}

pub(super) fn map_blocked_close_text_write_error(error: &str) -> String {
    if let Some(rest) = error.strip_prefix("PTY write failed: ") {
        if rest == "PTY error: stale_pty_route"
            || rest == "PTY error: response_close_deferred"
            || rest.starts_with("Session not found: ")
        {
            return "stale".to_string();
        }
        return BLOCKED_CLOSE_TEXT_WRITE_FAILED.to_string();
    }
    error.to_string()
}

fn classify_blocked_close_error(error: &str) -> &'static str {
    if error.starts_with("menu_guard_deferred") {
        return "menu_guard_deferred";
    }
    if error.starts_with("typing_hold_deferred") {
        return "typing_hold_deferred";
    }
    if error.starts_with("Session not found: ") {
        return "stale";
    }
    match error {
        "missing_row" => "missing_row",
        "stale_session" => "stale_session",
        "pending" => "pending",
        "exited" => "exited",
        "role_changed" => "role_changed",
        "nonlocal_backend" => "nonlocal_backend",
        "stale_token" => "stale_token",
        "stale_version" => "stale_version",
        "shell_changed" => "shell_changed",
        "agent_changed" => "agent_changed",
        "unsupported_session" => "unsupported_session",
        "missing_snapshot" => "missing_snapshot",
        "pty_manager_poisoned" => "pty_manager_poisoned",
        "stale" | "PTY error: stale_pty_route" | "PTY error: response_close_deferred" => "stale",
        BLOCKED_CLOSE_TEXT_WRITE_FAILED => BLOCKED_CLOSE_TEXT_WRITE_FAILED,
        BLOCKED_CLOSE_ENTER_1_FAILED => BLOCKED_CLOSE_ENTER_1_FAILED,
        "PTY error: notice_acquire_timeout" => "acquire_timeout",
        "PTY error: route_registry_poisoned" | "PTY error: pty_manager_poisoned" => {
            "route_unavailable"
        }
        _ => "failed",
    }
}

pub(super) async fn prepare_text<'a, F>(
    manager: &SessionManager,
    session_id: Uuid,
    session: Option<Session>,
    hold_policy: &HoldPolicy<'_>,
    pre_write_check: F,
    text: &'a str,
    send_enter: bool,
) -> Result<(Option<F>, &'a str), String>
where
    F: FnOnce(Option<&Session>, Option<&CarrierSnapshot>) -> Result<(), String>,
{
    // Deliberately synchronous and immediately adjacent to the serialized write
    // boundary. Callers of the supported variant perform their final
    // filesystem/config guard here.
    // Peer and blocked-close callbacks use the fresh interior snapshot below,
    // after all waits.
    let legacy_check = if matches!(
        hold_policy,
        HoldPolicy::PeerWake(_) | HoldPolicy::BlockedClose(_)
    ) {
        Some(pre_write_check)
    } else {
        // Internal notices must not admit a stale row after waiting for the writer.
        // Refresh without retaining a shared state guard during caller I/O.
        let current = if matches!(hold_policy, HoldPolicy::InternalNotice) {
            manager.get_session(session_id).await
        } else {
            session
        };
        pre_write_check(current.as_ref(), None)?;
        None
    };

    // D1 - on a `send_enter` shell the two later lone `\r` are the submit;
    // the wake render's trailing `\n\r` rides inside the pasted burst and can
    // only add a blank line. Strip exactly that two-byte suffix and nothing
    // else, never down to empty. Plain shells keep every byte.
    let text = match text.strip_suffix("\n\r") {
        Some(stripped) if send_enter && !stripped.is_empty() => stripped,
        _ => text,
    };

    Ok((legacy_check, text))
}
