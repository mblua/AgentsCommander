//! Backend abstraction for PTY sessions: the `PtyBackend` trait every local or container backend
//! implements (spawn, write, resize, kill, screen reads, output activation).
//! Owns shared launch types: `BackendSpawnSpec`, `PtyViewport`, `LaunchWitness`, `NativeExit`,
//! `PreflightLaunch`, and screen read results such as `TerminalScreenRead`.
//! Screen frame stamping lives in the `screen_frame` submodule. No concrete backend lives here.

use std::any::Any;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::future::BoxFuture;
use uuid::Uuid;

use crate::errors::AppError;
use crate::pty::backend::screen_frame::{frame_from_screen_rows_read, FrameStamp, ScreenRowsSince};
use crate::pty::context_scrape::{ContextSessionLiveness, ScreenRowsRead};
use crate::pty::output::{
    CapturedVtScreen, PtyOutputTarget, PtyScreenSnapshot, TerminalOutputAttachError,
};
use crate::resource_monitor::{ResourceLaunchRegistration, ResourceLogicalAgentSlot};
use crate::session::profile::{CodingAgentKind, IdleTuning};

pub(crate) mod screen_frame;

pub use super::backend_kind::SessionBackendKind;
pub use super::input_limits::PTY_INPUT_MAX_BYTES;

pub(crate) enum TerminalScreenCopyRead {
    Copied(CapturedVtScreen),
    Unavailable,
    TooLarge,
}

impl std::fmt::Debug for TerminalScreenCopyRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Copied(captured) => formatter
                .debug_tuple("TerminalScreenCopyRead::Copied")
                .field(captured)
                .finish(),
            Self::Unavailable => formatter.write_str("TerminalScreenCopyRead::Unavailable"),
            Self::TooLarge => formatter.write_str("TerminalScreenCopyRead::TooLarge"),
        }
    }
}

pub(crate) enum TerminalScreenRead {
    Captured(std::sync::Arc<terminal_snapshot_renderer::TerminalScreenModel>),
    Unavailable,
    TooLarge,
}

impl std::fmt::Debug for TerminalScreenRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Captured(model) => formatter
                .debug_tuple("TerminalScreenRead::Captured")
                .field(model)
                .finish(),
            Self::Unavailable => formatter.write_str("TerminalScreenRead::Unavailable"),
            Self::TooLarge => formatter.write_str("TerminalScreenRead::TooLarge"),
        }
    }
}

/// The terminal size a session's PTY is opened at.
///
/// AC used to open every `ConPTY` at a hardcoded 120x30 and let the frontend correct it a few
/// hundred milliseconds later. That correction lands in the middle of a coding agent's TUI
/// startup, and a resize there makes Codex redraw its still-empty viewport and lose the
/// wakeup for the content that becomes ready right after: the terminal stays blank, alive,
/// until any key is pressed. Measured, outside AC: a resize burst at 250 ms hangs it 8/10;
/// opening at the right size and never resizing hangs it 0/10.
///
/// So the size the view has already fitted to is handed down at spawn, and no resize has to
/// happen at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtyViewport {
    pub cols: u16,
    pub rows: u16,
}

impl PtyViewport {
    /// What AC has always opened PTYs at. Used by every caller with no view of its own:
    /// the startup-restore loop, the delivery loop, the phone mailbox, the CLI, tests.
    /// Those sessions are not attached to a terminal, so nothing resizes them, so they were
    /// never exposed to this bug (18/18 of them painted in the user's production log).
    pub const DEFAULT: Self = Self {
        cols: 120,
        rows: 30,
    };

    /// The smallest viewport that could plausibly be a terminal a human is looking at.
    ///
    /// A `> 0` check is not enough. xterm does not hand back a zero for a degenerate box - it
    /// clamps to its own `MINIMUM_COLS` = 2 / `MINIMUM_ROWS` = 1 (`@xterm/addon-fit`) - so a
    /// container that is laid out but collapsed yields a perfectly well-formed **2x1**, which
    /// sails straight through a zero check and opens the `ConPTY` at 2x1. That is not a wedge: it
    /// drifts, the view corrects it, and the drift is now warned about. But it is not a size any
    /// real view asked for, and a TUI that comes up believing it has two columns lays itself out
    /// around that before anyone can tell it otherwise.
    ///
    /// 20x5 is a floor, not a judgement about what is usable: it only has to be low enough that
    /// no real terminal ever trips it and high enough that a collapsed box always does.
    const PLAUSIBLE_MIN: Self = Self { cols: 20, rows: 5 };

    /// A size the frontend fitted before the session existed.
    ///
    /// Anything below `PLAUSIBLE_MIN` warns and falls back to `DEFAULT` rather than failing the
    /// spawn: a bad fit should cost the user a corrective resize, never a session.
    ///
    /// **Spawn only.** There is deliberately NO floor on the resize path. A user really can drag
    /// a window down to a handful of columns, and refusing to follow them there would strand the
    /// PTY at a size the terminal is not - which is the exact bug class this type closes. The
    /// resize path refuses a degenerate size and nothing else.
    pub fn from_fit(cols: u16, rows: u16) -> Self {
        if cols < Self::PLAUSIBLE_MIN.cols || rows < Self::PLAUSIBLE_MIN.rows {
            log::warn!(
                "[pty] ignoring implausible fitted viewport {cols}x{rows} \
                 (floor {}x{}), opening at {}x{}",
                Self::PLAUSIBLE_MIN.cols,
                Self::PLAUSIBLE_MIN.rows,
                Self::DEFAULT.cols,
                Self::DEFAULT.rows
            );
            return Self::DEFAULT;
        }
        Self { cols, rows }
    }
}

/// One immutable snapshot of the configured default host shell paired
/// with a resolved agent command. Internal plumbing only: never serialized,
/// never an IPC field, never part of the frontend contract. `Some` only for a
/// resolved agent; the local backend uses it to launch a non-direct Windows
/// agent command through the configured shell instead of the historical
/// unconditional `cmd.exe /C` fallback. It must be `pub` (not `pub(crate)`)
/// because it appears in the signature of the `pub` session-creation family
/// that the Windows integration regression calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAgentHostShell {
    pub program: String,
    pub args: Vec<String>,
}

/// One stage argv plus the CLI env inputs, turned into a preflight launch.
#[derive(Debug, Clone)]
pub struct PreflightLaunchRequest {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub configured_env: Vec<(String, String)>,
    pub env_remove_keys: Vec<String>,
    pub extra_env: Vec<(String, String)>,
    pub resolved_agent_host_shell: Option<ResolvedAgentHostShell>,
}

/// The exact program, args, Windows command line, cwd and full env the CLI gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightLaunch {
    pub program: String,
    pub args: Vec<String>,
    pub windows_raw_args: Option<String>,
    pub cwd: String,
    pub env: Vec<(String, String)>,
}

pub(crate) struct BackendSpawnSpec {
    pub id: Uuid,
    /// The configured coding-agent PROFILE id (`settings.agents[].id`, an
    /// opaque string like `agent_1782513272568_0`), or None. It is NOT the CLI:
    /// several profiles can run the same `codex` binary, and a coding agent can be
    /// launched with no profile id at all. Diagnostics log it, and never key on it.
    pub agent_id: Option<String>,
    /// The CLI actually being launched, from the canonical detector
    /// (`CodingAgentKind::detect`). This is the identity the diagnostics key on: the
    /// stall predicate and the "concurrent startups on the shared ~/.codex" counter.
    pub coding_agent: Option<CodingAgentKind>,
    pub cmd: String,
    pub args: Vec<String>,
    /// The configured host shell paired with a resolved agent command.
    /// `Some` only for a resolved agent; `None` for ordinary shell sessions and
    /// direct `.exe` agents. Backend-facing plumbing only, never an IPC field.
    pub resolved_agent_host_shell: Option<ResolvedAgentHostShell>,
    pub cwd: String,
    pub selected_cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub container_image: Option<String>,
    pub configured_env: Vec<(String, String)>,
    pub env_remove_keys: Vec<String>,
    pub env_unset: Vec<String>,
    pub extra_env: Vec<(String, String)>,
    pub idle_tuning: IdleTuning,
    pub output_target: PtyOutputTarget,
    pub resource_registration: Option<ResourceLaunchRegistration>,
    pub logical_resource_slot: Option<ResourceLogicalAgentSlot>,
    /// Resolved host-credential copy-in for container sessions. None for
    /// local-process sessions and when copy-in is disabled/not applicable.
    pub container_credential: Option<crate::pty::container_credentials::ContainerCredentialPlan>,
    /// Read-write repo bind mounts for container sessions. Empty for
    /// local-process sessions and when the replica has no admissible repos.
    pub container_repo_mounts: Vec<crate::pty::container_repos::ContainerRepoMount>,
    /// Set by the backend BEFORE any process or runtime for this spec can
    /// exist; never cleared.
    pub launch_witness: LaunchWitness,
}

/// Shared flag a backend marks right before it can launch a process or
/// runtime. Unset after a spawn `Err` proves nothing was launched.
#[derive(Debug, Default, Clone)]
pub(crate) struct LaunchWitness(Arc<AtomicBool>);

impl LaunchWitness {
    pub(crate) fn mark(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub(crate) fn launched(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What one `kill_observed` call proves about the native child.
pub(crate) enum NativeExit {
    /// The child exit was observed during this kill.
    Observed,
    /// The retained reaper of this kill; `Ok` once `wait` returned an exit status.
    Reaping(std::thread::JoinHandle<Result<(), String>>),
    /// No child exit is known to this call (no instance, no child, or no support).
    Unobserved,
}

/// Evidence of one kill. `tree` is `None` when the child is the whole contract.
pub(crate) struct KillEvidence {
    pub(crate) child: NativeExit,
    /// `Ok(true)` once no process of the killed tree is left.
    pub(crate) tree: Option<Box<dyn Fn() -> Result<bool, &'static str> + Send>>,
}

impl KillEvidence {
    /// Never blocks. `None` = not finished yet.
    pub(crate) fn settled(&mut self) -> Option<Result<(), &'static str>> {
        match &self.child {
            NativeExit::Unobserved => return Some(Err("exit-unobserved")),
            NativeExit::Reaping(reaper) if !reaper.is_finished() => return None,
            NativeExit::Reaping(_) | NativeExit::Observed => {}
        }
        // The reaper already finished, so this join returns at once.
        let child = std::mem::replace(&mut self.child, NativeExit::Unobserved);
        if let NativeExit::Reaping(reaper) = child {
            if !matches!(reaper.join(), Ok(Ok(()))) {
                return Some(Err("exit-wait-failed"));
            }
        }
        self.child = NativeExit::Observed;
        match self.tree.as_ref().map(|tree| tree()) {
            None | Some(Ok(true)) => Some(Ok(())),
            Some(Ok(false)) => None,
            Some(Err(reason)) => Some(Err(reason)),
        }
    }
}

pub(crate) trait PtyBackend: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;

    fn spawn(&self, spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), AppError>>;

    fn write(
        &self,
        authority: &crate::pty::input_route::BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), AppError>;

    fn resize(&self, id: Uuid, cols: u16, rows: u16) -> Result<(), AppError>;

    fn kill(&self, id: Uuid) -> Result<(), AppError>;

    /// `kill` plus the evidence of this exact call. Default: no evidence.
    fn kill_observed(&self, id: Uuid) -> Result<NativeExit, AppError> {
        self.kill(id).map(|()| NativeExit::Unobserved)
    }

    /// `kill_observed` plus the evidence of the whole process tree, where one exists.
    fn kill_with_evidence(&self, id: Uuid) -> Result<KillEvidence, AppError> {
        self.kill_observed(id)
            .map(|child| KillEvidence { child, tree: None })
    }

    fn has_session(&self, id: Uuid) -> bool;

    /// Lightweight context-session liveness. Backends with a richer contained child oracle
    /// override this; the default preserves source compatibility and is truthful for routes
    /// whose `has_session` means an active transport.
    fn context_session_liveness(&self, id: Uuid) -> ContextSessionLiveness {
        if self.has_session(id) {
            ContextSessionLiveness::Live
        } else {
            ContextSessionLiveness::SessionOver
        }
    }

    fn get_screen_snapshot(&self, id: Uuid) -> Option<PtyScreenSnapshot>;

    /// Non-attaching history-backed snapshot for mobile/browser replay after `terminal.reset()`.
    /// Defaulted to `get_screen_snapshot` so test-only `PtyBackend` fakes stay source-compatible;
    /// both production backends override it to read their fanout's 64 KiB raw history ring.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "wired by PtyManager in P02 (#6236)")
    )]
    fn get_replay_snapshot(&self, id: Uuid) -> Option<PtyScreenSnapshot> {
        self.get_screen_snapshot(id)
    }

    /// Does this session's screen currently show a cell a human would see?
    ///
    /// **Defaulted**, following `screen_rows_since` below: `true` reads as "no claim,
    /// do not gate", so the ~20 in-tree `PtyBackend` fakes and any out-of-tree
    /// implementor keep compiling AND keep today's wake timing. Only a backend that
    /// owns a `SessionIoFanout` can answer; both production backends do, and both
    /// override this.
    fn has_rendered_visible_content(&self, _id: Uuid) -> bool {
        true
    }

    /// Read-only fixed-cell viewport copy. Backends unrelated to the two live
    /// production fanouts remain source-compatible and report unavailable.
    #[allow(private_interfaces, reason = "crate-private return type on pub trait")]
    fn copy_terminal_screen(&self, _id: Uuid) -> TerminalScreenCopyRead {
        TerminalScreenCopyRead::Unavailable
    }

    fn get_pty_size(&self, id: Uuid) -> Option<(u16, u16)>;

    /// The session's screen rows for the context scrape, plus what this backend
    /// knows about whether there is still a session behind the id.
    ///
    /// - `Rows`: the live grid.
    /// - `Unavailable`: no reading this tick, and NO claim about the session. Keep
    ///   sampling it. A child that is alive but whose handle cannot be queried lands
    ///   here, and calling that "over" would strand a live session forever.
    /// - `SessionOver`: there is no session here any more. Report unavailable once, then
    ///   stop sampling it.
    fn get_screen_rows(&self, id: Uuid) -> ScreenRowsRead;

    /// The session's screen, but only when it CHANGED since `seen`, plus the wrap
    /// flags and cursor row the watcher engine's frame diff needs.
    ///
    /// **Defaulted**, following `context_session_liveness` above, so the two `PtyBackend` test
    /// fakes (`pty/manager.rs:926`, `:1025`) and any out-of-tree implementor keep compiling.
    /// The default delegates to `get_screen_rows` and reports `stamp: None`, which reads as
    /// "changed": the property "the default never reports `Unchanged`" therefore falls out of
    /// the type instead of out of a rule an implementor has to remember.
    ///
    /// - `Unchanged`: the stamp matched. No rows were cloned.
    /// - `Frame`: the live grid.
    /// - `Missing`: no reading this tick, and NO claim about the session. Keep sampling it.
    /// - `Gone`: there is no session behind this id. Retire it now.
    ///
    /// The `Missing` / `Gone` split is the same distinction `get_screen_rows` draws between
    /// `Unavailable` and `SessionOver`, carried on a type that can also say "nothing changed".
    fn screen_rows_since(&self, id: Uuid, _seen: Option<FrameStamp>) -> ScreenRowsSince {
        frame_from_screen_rows_read(self.get_screen_rows(id))
    }

    fn register_response_watcher(
        &self,
        session_id: Uuid,
        request_id: String,
        response_dir: PathBuf,
    );

    fn terminate_job_for_session(&self, id: Uuid) -> bool;

    /// Tag an imminent AC stop with the liveness of the child BEFORE any process
    /// is touched, for callers that are about to kill outside the PTY layer (the resource
    /// monitor kills a process tree by pid). Diagnostics only; the default no-op covers
    /// backends with no local child (container transport).
    fn publish_stop_witness(&self, _id: Uuid, _source: &str) {}

    fn detached_work(
        &self,
        _id: Uuid,
        _query: Option<&crate::pty::response_close::WorkQuery>,
    ) -> Option<crate::pty::response_close::DetachedWork> {
        None
    }

    /// Terminal-output attach and detach are deliberately defaulted so all existing test-only
    /// backends remain source-compatible. Only the two production adapters forward to their
    /// fanouts.
    ///
    /// `label` is the calling webview's window label, supplied by Tauri rather than by
    /// JavaScript, and it is the identity the emission gate is keyed on.
    fn activate_terminal_output(
        &self,
        _id: Uuid,
        _label: &str,
        _include_history: bool,
    ) -> Result<Option<PtyScreenSnapshot>, TerminalOutputAttachError> {
        Err(TerminalOutputAttachError::SessionUnavailable)
    }

    fn detach_terminal_output(&self, _id: Uuid, _label: &str) {}

    /// Releases every attachment held by a destroyed window, across every session.
    fn release_window_attachments(&self, _label: &str) {}

    fn shutdown_terminal_output(&self) {}

    fn kill_all_jobs(&self) -> (usize, usize);

    /// Preflights run only on the local backend; every other backend refuses.
    fn prepare_preflight_launch(
        &self,
        _request: PreflightLaunchRequest,
    ) -> Result<PreflightLaunch, AppError> {
        Err(AppError::Other(
            "Preflights run only for local agents.".to_string(),
        ))
    }
}
struct BackendRawWriter {
    backend: Arc<dyn PtyBackend>,
}
impl crate::pty::input_route::RawPtyWriter for BackendRawWriter {
    fn write(
        &self,
        authority: &crate::pty::input_route::BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), AppError> {
        self.backend.write(authority, id, data)
    }
}
pub(crate) fn raw_writer(
    backend: Arc<dyn PtyBackend>,
) -> Arc<dyn crate::pty::input_route::RawPtyWriter> {
    Arc::new(BackendRawWriter { backend })
}

fn verified_service_scope(
    member: &crate::pty::response_close::ResponseRouteIdentity,
    row: &crate::session::session::Session,
    helper_patterns: Vec<String>,
) -> Option<crate::pty::response_close::ServiceScope> {
    if row.id != member.session_id
        || row.token != member.token
        || row.backend_kind != SessionBackendKind::LocalProcess
        || member.backend != SessionBackendKind::LocalProcess
        || row.is_coordinator
        || row.is_root_agent
    {
        return None;
    }
    let coding_agent = row
        .agent_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())?
        .to_owned();
    let identity = crate::config::teams::verify_pty_input_replica_cwd(std::path::Path::new(
        &row.working_directory,
    ))
    .ok()?;
    if identity.canonical_fqn != member.target || identity.is_coordinator {
        return None;
    }
    let project = identity
        .project_identity
        .canonical_path
        .to_str()?
        .to_owned();
    let agent = identity.matrix_identity.canonical_path.to_str()?.to_owned();
    let rest = identity
        .workgroup
        .strip_prefix("room-")
        .or_else(|| identity.workgroup.strip_prefix("wg-"))?;
    let (digits, team) = rest.split_once('-')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) || team.is_empty() {
        return None;
    }
    Some(crate::pty::response_close::ServiceScope {
        project,
        team: team.to_owned(),
        agent,
        coding_agent,
        helper_patterns,
    })
}

pub(crate) fn work_query(
    member: &crate::pty::response_close::ResponseRouteIdentity,
    coordinator: &crate::pty::response_close::ResponseRouteIdentity,
    row: &crate::session::session::Session,
    helper_patterns: Vec<String>,
) -> crate::pty::response_close::WorkQuery {
    crate::pty::response_close::WorkQuery {
        token: member.token,
        to: coordinator.target.clone(),
        scope: verified_service_scope(member, row, helper_patterns),
    }
}

pub(crate) fn probe_detached_work_sync(
    backend: &dyn PtyBackend,
    member: &crate::pty::response_close::ResponseRouteIdentity,
    coordinator: &crate::pty::response_close::ResponseRouteIdentity,
    row: &crate::session::session::Session,
    helper_patterns: Vec<String>,
) -> crate::pty::response_close::DetachedWork {
    let query = work_query(member, coordinator, row, helper_patterns);
    let session_id = member.session_id;
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        backend.detached_work(session_id, Some(&query))
    })) {
        Ok(Some(work)) => work,
        Ok(None) => crate::pty::response_close::DetachedWork::Clear,
        Err(_) => crate::pty::response_close::DetachedWork::Unknown { reason: "panic" },
    }
}

pub(crate) async fn probe_detached_work(
    backend: Option<Arc<dyn PtyBackend>>,
    member: crate::pty::response_close::ResponseRouteIdentity,
    coordinator: crate::pty::response_close::ResponseRouteIdentity,
    row: crate::session::session::Session,
    helper_patterns: Vec<String>,
) -> crate::pty::response_close::DetachedWork {
    let Some(backend) = backend else {
        return crate::pty::response_close::DetachedWork::Unknown {
            reason: "pty_unavailable",
        };
    };
    tokio::task::spawn_blocking(move || {
        probe_detached_work_sync(
            backend.as_ref(),
            &member,
            &coordinator,
            &row,
            helper_patterns,
        )
    })
    .await
    .unwrap_or(crate::pty::response_close::DetachedWork::Unknown {
        reason: "probe_join_error",
    })
}

#[cfg(test)]
mod tests;
