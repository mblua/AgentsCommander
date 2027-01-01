//! The stored preflight test runs and the stage reports they hold. Only data: the chain
//! (`preflight.rs`) and the test commands (`test_run.rs`) both use it, and it uses neither.

use std::collections::HashMap;

use crate::config::agent_command::PreflightStageSource;

pub(super) const MAX_STORED_RUNS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PreflightStageStatus {
    Pending,
    Running,
    Passed,
    Failed,
    TimedOut,
    SpawnFailed,
    Signaled,
    Cancelled,
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreflightStageReport {
    pub source: PreflightStageSource,
    pub label: String,
    pub effective_profile: String,
    pub command_text: String,
    pub timeout_seconds: u32,
    pub status: PreflightStageStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub stdout: String,
    pub stderr: String,
    /// "May be truncated": output of exactly `PROBE_OUTPUT_CAP` bytes is flagged too.
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub detail: Option<String>,
    pub cleanup_defect: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PreflightTestPhase {
    Preparing,
    Running,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PreflightTestOutcome {
    Passed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreflightTestSnapshot {
    pub run_id: String,
    pub agent_id: String,
    pub replica_path: String,
    pub effective_profile: String,
    pub settings_revision: String,
    pub phase: PreflightTestPhase,
    pub outcome: Option<PreflightTestOutcome>,
    pub message: Option<String>,
    pub stages: Vec<PreflightStageReport>,
}

pub(super) struct StoredRun {
    pub(super) snapshot: PreflightTestSnapshot,
    pub(super) cancel: tokio::sync::watch::Sender<bool>,
    pub(super) key: String,
}

/// The stored test runs, oldest first.
#[derive(Default)]
pub(super) struct PreflightRuns {
    pub(super) runs: HashMap<String, StoredRun>,
    pub(super) order: Vec<String>,
}

impl PreflightRuns {
    pub(super) fn insert(&mut self, run_id: String, run: StoredRun) {
        self.runs.insert(run_id.clone(), run);
        self.order.push(run_id);
        while self.runs.len() > MAX_STORED_RUNS {
            let finished = self.order.iter().position(|id| {
                self.runs
                    .get(id)
                    .is_some_and(|run| run.snapshot.phase == PreflightTestPhase::Finished)
            });
            let Some(index) = finished else { break };
            let id = self.order.remove(index);
            self.runs.remove(&id);
        }
    }

    pub(super) fn active_for(&self, key: &str) -> Option<String> {
        self.order.iter().find_map(|id| {
            let run = self.runs.get(id)?;
            let active = run.key == key && run.snapshot.phase != PreflightTestPhase::Finished;
            active.then(|| id.clone())
        })
    }
}
