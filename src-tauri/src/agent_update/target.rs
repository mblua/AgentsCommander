//! Per-target update state types: `TargetWork`, `TargetPhase`, `TargetClaim`,
//! `TargetControl`, `StepAdmission` and `TerminalPublish`. Owns `AsyncFence` and
//! `ResponseReleaseGuard` for waiting and release, plus test hook structs. Holds no logic
//! beyond these small primitives.

use crate::agent_version::InstallState;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The identity of one command of this boot's pass, carried by the
/// closure, skip, and running-set payloads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateCommandRef {
    pub command: String,
    pub label: String,
}

/// One command's update outcome, shown in the sidebar as a red toast on failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentUpdateOutcome {
    Succeeded,
    #[default]
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentUpdateChange {
    Changed,
    Unchanged,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentUpdateCancelDisposition {
    Requested,
    AlreadyRequested,
    AlreadyTerminal,
    NotInPass,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateCancelResponse {
    pub command: String,
    pub disposition: AgentUpdateCancelDisposition,
}

impl Serialize for AgentUpdateCancelResponse {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut state = serializer.serialize_struct("AgentUpdateCancelResponse", 2)?;
        state.serialize_field("command", &self.command)?;
        state.serialize_field("disposition", &self.disposition)?;
        state.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateCancelAllResponse {
    pub requested: Vec<AgentUpdateCommandRef>,
    pub already_requested: Vec<AgentUpdateCommandRef>,
    pub already_terminal: Vec<AgentUpdateCommandRef>,
}

impl Serialize for AgentUpdateCancelAllResponse {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // `serde_json::Value` uses its configured map order while Tauri emits
        // this typed response directly. Pin one explicit wire order shared by
        // both paths so their actual bytes match without test canonicalization.
        let mut state = serializer.serialize_struct("AgentUpdateCancelAllResponse", 3)?;
        state.serialize_field("alreadyRequested", &self.already_requested)?;
        state.serialize_field("alreadyTerminal", &self.already_terminal)?;
        state.serialize_field("requested", &self.requested)?;
        state.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateCancellationChanged {
    pub cancel_requested: Vec<AgentUpdateCommandRef>,
    pub cancel_all_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateResult {
    pub command: String,
    pub label: String,
    pub ok: bool,
    #[serde(default)]
    pub outcome: AgentUpdateOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub install_before: Option<InstallState>,
    #[serde(default)]
    pub install_after: Option<InstallState>,
    #[serde(default)]
    pub change: AgentUpdateChange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacmanSkip {
    pub command: String,
    pub label: String,
    pub saved: bool,
}

/// Snapshot of the whole startup run, served to a late-mounting sidebar.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateStatus {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pacman_skips: Vec<PacmanSkip>,
    pub in_progress: bool,
    /// The currently registered-but-unanswered prompt (the sequential prompt
    /// phase has AT MOST one), so a late mount restores a prompt that was
    /// emitted before its listeners registered. Never resurrects a dead prompt:
    /// `drop_pending`, `resolve_answer`, and `mark_finished` all clear it.
    pub prompt: Option<AgentUpdatePrompt>,
    pub results: Vec<AgentUpdateResult>,
    /// Commands whose update sequence is running, in start order.
    pub running: Vec<AgentUpdateCommandRef>,
    /// Policy recorded by the winning answer per prompted command this boot (resolving or
    /// late).
    pub answered: BTreeMap<String, bool>,
    /// The agents of this boot's pass in pass order (catalog order); pruned of prompts
    /// answered No or expired; kept after the pass for the summary.
    pub nodes: Vec<AgentUpdateNode>,
    #[serde(default)]
    pub verifying: Vec<AgentUpdateCommandRef>,
    #[serde(default)]
    pub cancel_requested: Vec<AgentUpdateCommandRef>,
    #[serde(default)]
    pub cancel_all_requested: bool,
}

/// The pending SI/NO question for one command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdatePrompt {
    pub command: String,
    pub label: String,
}

/// One agent of this boot's pass in pass order; `install_before` is the
/// pre-update probe result once it ran (never cached, seq 0).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateNode {
    pub command: String,
    pub label: String,
    pub update_commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_before: Option<InstallState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetWork {
    PreProbe,
    UpdaterStep(usize),
    PostProbe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetPhase {
    Pending,
    Prompting,
    Probing,
    Starting(TargetWork, u64),
    SpawnCommitted(TargetWork, u64),
    Running(usize, u64),
    Verifying,
    Cleanup(TargetWork, u64),
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetClaim {
    Open,
    CancellationReserved,
}

#[derive(Default)]
pub(crate) struct AsyncFence {
    pub(crate) open: AtomicBool,
    pub(crate) notify: tokio::sync::Notify,
}

impl AsyncFence {
    pub(crate) fn open(&self) {
        if !self.open.swap(true, Ordering::AcqRel) {
            self.notify.notify_waiters();
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }

    pub(crate) async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_open() {
                return;
            }
            notified.await;
        }
    }
}

/// Opens response-release fences on normal return and on future cancellation.
/// A disconnected transport therefore cannot strand a terminalizer forever
/// after it reserved cancellation but before it returned a response.
pub(crate) struct ResponseReleaseGuard {
    pub(crate) fences: Vec<Arc<AsyncFence>>,
}

impl ResponseReleaseGuard {
    pub(crate) fn new(fences: Vec<Arc<AsyncFence>>) -> Self {
        Self { fences }
    }

    pub(crate) fn open_all(&mut self) {
        for fence in self.fences.drain(..) {
            fence.open();
        }
    }

    pub(crate) fn release(mut self) {
        self.open_all();
    }
}

impl Drop for ResponseReleaseGuard {
    fn drop(&mut self) {
        self.open_all();
    }
}

pub(crate) struct TargetControl {
    pub(crate) command_ref: AgentUpdateCommandRef,
    pub(crate) phase: TargetPhase,
    pub(crate) claim: TargetClaim,
    pub(crate) next_epoch: u64,
    pub(crate) cancel: tokio::sync::watch::Sender<bool>,
    pub(crate) acceptance: Arc<AsyncFence>,
    pub(crate) response_release: Arc<AsyncFence>,
    pub(crate) terminal_publication: Arc<AsyncFence>,
    pub(crate) terminal_emitted: bool,
    pub(crate) supervisor_failure: bool,
    #[cfg(test)]
    pub(crate) step_admission_hook: Option<StepAdmissionTestHook>,
    #[cfg(test)]
    pub(crate) response_release_hook: Option<ResponseReleaseTestHook>,
    #[cfg(test)]
    pub(crate) post_probe_settled_hook: Option<PostProbeSettledTestHook>,
}

#[cfg(test)]
pub(crate) struct StepAdmissionTestHook {
    pub(crate) after_begin: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) release_commit: Option<tokio::sync::oneshot::Receiver<()>>,
    pub(crate) after_commit: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) release_spawn: Option<tokio::sync::oneshot::Receiver<()>>,
}

#[cfg(test)]
pub(crate) struct ResponseReleaseTestHook {
    pub(crate) ready: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) release: Option<tokio::sync::oneshot::Receiver<()>>,
}

#[cfg(test)]
pub(crate) struct PostProbeSettledTestHook {
    pub(crate) ready: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) release: Option<tokio::sync::oneshot::Receiver<()>>,
}

impl TargetControl {
    pub(crate) fn new(command_ref: AgentUpdateCommandRef) -> Self {
        let (cancel, _receiver) = tokio::sync::watch::channel(false);
        Self {
            command_ref,
            phase: TargetPhase::Pending,
            claim: TargetClaim::Open,
            next_epoch: 0,
            cancel,
            acceptance: Arc::new(AsyncFence::default()),
            response_release: Arc::new(AsyncFence::default()),
            terminal_publication: Arc::new(AsyncFence::default()),
            terminal_emitted: false,
            supervisor_failure: false,
            #[cfg(test)]
            step_admission_hook: None,
            #[cfg(test)]
            response_release_hook: None,
            #[cfg(test)]
            post_probe_settled_hook: None,
        }
    }
}

pub(crate) enum StepAdmission {
    Cancelled,
    Committed {
        epoch: u64,
        cancel: tokio::sync::watch::Receiver<bool>,
    },
}

pub(crate) enum TerminalPublish {
    Published,
    CancellationReserved,
    AlreadyTerminal,
}
