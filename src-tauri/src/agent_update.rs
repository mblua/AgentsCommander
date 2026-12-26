//! Startup coding-agent update flow.
//!
//! At GUI startup a detached task (spawned in `lib.rs` setup, BEFORE the restore
//! task is submitted) plans and runs the per-command `updateCommands` sequences
//! for every coding agent the user REGISTERED (`AppSettings.agents[].command`)
//! AND enabled through the per-command policy map
//! `AppSettings.agent_auto_update_by_command`. Commands never asked
//! about get a first-time SI/NO prompt (asked once, never again, default No).
//! Updates run in parallel ACROSS commands (each command's sequence stays
//! strictly ordered) with a splash overlay on the sidebar while they run, and a
//! sticky red error toast per failing command.
//!
//! Every retained target is probed before and after its updater sequence. The
//! updater still decides what work to perform; the two bounded probes report
//! whether the installed version changed without changing updater admission.
//!
//! `AgentUpdateGate` is the process-local blocker every session open waits on
//! (`create_session_inner_impl`, the single chokepoint). The gate is released by
//! an independently owned `PassSupervisor` only after every target has published
//! a terminal event and every process owner has proved native-tree settlement.
//! Dropping the public await cannot orphan the pass or release the gate early.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

mod cancellation;
mod gate;
mod install;
mod pass;
mod plan;
mod target;
mod updater;

#[cfg(test)]
use crate::agent_version::AgentInstallCache;
#[cfg(test)]
use crate::agent_version::InstallState;
#[cfg(test)]
use crate::agent_version::InstallStatus;
#[cfg(test)]
use crate::agent_version::{Completion, INSTALL_CACHE_TTL};
#[cfg(test)]
use crate::config::agent_path::effective_search_path;
use crate::config::agent_path::warm_login_shell_path;
#[cfg(test)]
use crate::config::coding_agents_catalog::load_catalog_for_settings;
#[cfg(test)]
use crate::config::settings::SettingsState;
#[cfg(test)]
use crate::process::agent::update::OUTPUT_TAIL_BYTES;
pub use crate::web::event_broadcast::ManagedBroadcastEvents;
use serde_json::json;
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::{HashMap, HashSet};
use std::future::Future;
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::pin::Pin;
#[cfg(test)]
use std::process::Stdio;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

pub use cancellation::{cancel_all_updates, cancel_update};
pub use gate::{AgentUpdateGate, AnswerClaim, ClaimedPrompt, PromptState};
pub(crate) use install::start_agent_install;
pub use install::AgentInstallState;
#[cfg(test)]
use install::{
    agent_install_log_lines, install_finished_payload, run_agent_install,
    start_agent_install_with_timeout, AgentInstallRun,
};
#[cfg(test)]
pub(crate) use install::{contains_install_command, InstallInFlight};
pub use pass::pass_nodes;
use pass::PassSupervisor;
#[cfg(test)]
use pass::{
    finish_pass, run_target_probe, run_update_target, schedule_post_update_probes,
    settle_joined_update, skip_prompted_target, PassEnd, PassRuntime, SupervisedTargetTask,
    TargetTerminalizer,
};
use plan::emit_all;
pub use plan::{
    build_update_overview_rows, build_update_plan, probe_command_install_state, production_probe,
    update_overview, update_overview_with, AgentUpdateOverviewRow, AgentUpdatePlan,
    AgentUpdateState, AgentUpdateTasks, ProbeFn, UpdateTarget,
};
#[cfg(test)]
use plan::{mise_layout, mise_managed, MiseLayout};
#[cfg(test)]
use plan::{probe_commit_announce, TargetProbeOutcome};
pub use target::{
    AgentUpdateCancelAllResponse, AgentUpdateCancelDisposition, AgentUpdateCancelResponse,
    AgentUpdateCancellationChanged, AgentUpdateChange, AgentUpdateCommandRef, AgentUpdateNode,
    AgentUpdateOutcome, AgentUpdatePrompt, AgentUpdateResult, AgentUpdateStatus,
};
#[cfg(test)]
use target::{
    PostProbeSettledTestHook, ResponseReleaseTestHook, StepAdmission, StepAdmissionTestHook,
    TargetPhase, TargetWork, TerminalPublish,
};
#[cfg(test)]
use updater::{
    build_update_step_command, cancelled_update_result, failed_update_result, output_tail,
    run_update_sequence, run_update_sequence_cancellable, successful_update_result,
    with_target_settlement_hook, TargetNativeObservation, TargetOwnerSlot, TargetProcessOwner,
    TargetReaderSettlementHook, TargetSettlementHook, TargetWait, UpdaterStepOutcome,
    CANCELLATION_CLEANUP_ERROR, UPDATE_STEP_TIMEOUT,
};

/// One prompt across every surface. One critical section per gate, serialized by
/// `gate.answer_serial` (tokio mutex, FIFO; held across the persist await; the std `state`
/// lock is taken twice, briefly, never across an await): classify -> persist -> claim ->
/// emit the closure -> release the loop. The prompt loop's expiry arm takes the SAME serial
/// section before it removes a pending entry, so the pending entry has exactly one remover
/// and that remover is the only emitter of `agent_update_prompt_closed`.
/// - First answer to persist wins: it records the policy, claims the pending entry, emits the
///   closure to every surface, and only then delivers the answer to the loop (which may then
///   show the next prompt): the closure of A always precedes the prompt of B.
/// - A later answer for a command with a recorded policy returns Ok(false) WITHOUT persisting.
/// - An answer for an expired prompt (timeout or pass ended) persists for future boots, is
///   recorded, and returns Ok(false); this boot is unaffected (accepted late semantics).
/// - A failed persist changes nothing (prompt still pending, nothing recorded) and returns
///   Err; the next answer in the queue proceeds and can win.
///
/// No await sits between claim, emit and deliver: a cancelled call (a WebSocket connection
/// dropped mid-command) either never claimed or completed all three.
pub async fn answer_prompt<P, Fut>(
    app: &impl ManagedBroadcastEvents,
    gate: &AgentUpdateGate,
    command: &str,
    enabled: bool,
    persist: P,
) -> Result<bool, String>
where
    P: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let _serial = gate.answer_serial.lock().await;
    match gate.prompt_state(command) {
        PromptState::NotPrompted => {
            return Err(format!(
                "agent_update_answer: '{command}' was not prompted this boot"
            ));
        }
        PromptState::Answered(_) => {
            log::info!(
                "[agent-update] answer for '{command}' (enabled={enabled}): ignored, already \
                answered this boot"
            );
            return Ok(false);
        }
        PromptState::Cancelled => return Ok(false),
        PromptState::Pending | PromptState::Expired => {}
    }
    persist().await?;
    match gate.claim_answer(command, enabled) {
        AnswerClaim::Claimed(claimed) => {
            // (1) the closure is enqueued on every surface (WebSocket queues, Tauri emit) ...
            emit_all(app, "agent_update_prompt_closed", json!(claimed.closed()));
            if let Some(skipped) = claimed.skipped() {
                emit_all(app, "agent_update_command_skipped", json!(skipped));
            }
            // (2) ... and only now is the loop released; `false` iff the receiver is already gone.
            let applied = claimed.deliver(enabled);
            log::info!(
                "[agent-update] answer for '{command}' (enabled={enabled}): {}",
                if applied {
                    "applied this boot"
                } else {
                    "recorded for future boots (prompt already expired)"
                }
            );
            Ok(applied)
        }
        AnswerClaim::Recorded => {
            log::info!(
                "[agent-update] answer for '{command}' (enabled={enabled}): recorded for future \
                boots (prompt already closed)"
            );
            Ok(false)
        }
    }
}

/// Exercise the production event serializer/broadcaster for transport parity.
/// The WebSocket transport test compares the untouched text frames emitted by
/// this same path for both Tauri- and Web-routed cancellation state.
#[cfg(test)]
pub(crate) fn emit_agent_update_transport_contract_for_test(app: &impl ManagedBroadcastEvents) {
    emit_all(
        app,
        "agent_update_command_verifying",
        json!(AgentUpdateCommandRef {
            command: "claude".to_string(),
            label: "Claude".to_string(),
        }),
    );
    emit_all(
        app,
        "agent_update_command_finished",
        json!(AgentUpdateResult {
            command: "claude".to_string(),
            label: "Claude".to_string(),
            ok: false,
            outcome: AgentUpdateOutcome::Cancelled,
            error: None,
            install_before: Some(InstallState {
                status: InstallStatus::Installed,
                version: Some("1.2.3".to_string()),
                path: None,
                detail: None,
                seq: 0,
            }),
            install_after: None,
            change: AgentUpdateChange::Unknown,
            verification_error: None,
        }),
    );
}

/// The public startup await owns only a completion receiver. The private
/// supervisor task owns every target and finalization fence, so aborting or
/// dropping this outer future cannot abort the pass.
pub async fn run_startup_updates<E>(app: E, gate: Arc<AgentUpdateGate>)
where
    E: ManagedBroadcastEvents + AgentUpdateTasks + AgentUpdateState + Clone + 'static,
{
    warm_login_shell_path().await;
    let completion = PassSupervisor::spawn(app, gate);
    let _ = completion.await;
}

#[cfg(test)]
mod tests;
