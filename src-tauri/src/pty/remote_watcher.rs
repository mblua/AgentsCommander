//! The remote activity producer.
//!
//! One polling sweeper answers two questions per repo: is CI running on the
//! repo's exact `HEAD`, and is the repository's default branch ahead of it. Both
//! answers come from the external `gh` binary, because the local shortcut is
//! invalid: room repos are shallow clones, so a missing object does not mean "not
//! an ancestor".
//!
//! The sweeper publishes a path-keyed snapshot (`REMOTE_ACTIVITY_SNAPSHOT`) and
//! emits one `ac_remote_activity_updated` payload per changed round. The
//! transition stream (`RemoteTransition`) is produced here but consumed only by
//! Phase B, so `lib.rs` drops its receiver for the life of this phase.
//!
//! `gh` is not pinned by the repository and is absent on many machines. Every
//! failure - absent, unauthenticated, timed out, rate limited, unparseable -
//! maps to `Unknown`, never to a confident `Idle`/`Running`/`Current`. No test in
//! this module invokes the real `gh` or the network: queries go through the
//! injected `GhSpawner`, local git reads through the injected `LocalGitRunner`.

#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::Mutex;
use std::time::Duration;

#[cfg(test)]
use crate::config::remote_activity_cache::{PersistedCiState, REMOTE_ACTIVITY_SNAPSHOT_FILE_NAME};
#[cfg(test)]
use crate::config::settings::SettingsState;
#[cfg(test)]
use crate::session::manager::SessionManager;
#[cfg(test)]
use crate::shutdown::ShutdownSignal;
#[cfg(test)]
use chrono::Utc;
#[cfg(test)]
use chrono::{DateTime, Local};
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Instant;
#[cfg(test)]
use tokio::sync::mpsc;

mod ci_parse;
mod gh_command;
mod outcome;
mod query;
mod schedule;
mod seams;
mod sweeper;
mod sweeper_state;

#[cfg(test)]
use ci_parse::{
    merge_ci_observations, parse_ci_jobs_response, parse_ci_response, parse_ci_run_response,
    parse_compare_response, CiAnswer, CiCompletionDecision, CiCompletionState, CiRunObservation,
};
use ci_parse::{parse_github_nwo, QueryKey};
#[cfg(test)]
use gh_command::GhCommandSpec;
use gh_command::{build_gh_command_spec, is_sha40, GhQuery};
#[cfg(test)]
use outcome::persisted_failure_reason;
use outcome::{activity_for, persisted_repo_ci};
use query::{query_key, room_map, run_local_git, spawn_gh};
use schedule::{clamp_interval_secs, due, jitter_offset, BACKOFF_CAP, SECONDARY_BACKOFF_BASE};
#[cfg(test)]
use schedule::{failure_interval, Axis, INTERVAL_FLOOR_SECS};
#[cfg(test)]
use seams::{
    failure_kind, GhCallOutput, GhProbe, GhSpawner, JitterSource, LocalGitRunner, PublicationClock,
};
pub(crate) use seams::{CiState, RemoteActivityPayload, RemoteSweeperSeams, StalenessState};
use seams::{Emitter, FailureKind};
pub use sweeper_state::RemoteActivityState;
#[cfg(test)]
use sweeper_state::SnapshotWarningLimiter;
use sweeper_state::{
    KeyOutcome, KeyPlan, PathFacts, RoundCtx, SnapshotPersistence, StalenessCarry, SweeperState,
    DEFAULT_BRANCH_LABEL, GH_BUDGET_BURST, MAX_GH_CALLS_PER_MINUTE,
};
pub(crate) use sweeper_state::{RemoteActivity, RemoteSweeper, RemoteTransition, TransitionKind};

/// These are calls to one host; more parallelism buys 429s, not freshness.
const QUERY_CONCURRENCY: usize = 2;
/// Matches `CONTEXT_SAMPLE_QUEUE_CAPACITY`: a stuck consumer must never slow a round.
const TRANSITION_QUEUE_CAPACITY: usize = 1024;
/// The loop tick. Per-key due times decide the work, this only decides how often
/// due times are checked.
const ROUND_INTERVAL: Duration = Duration::from_secs(10);

/// The rendered `%BASE%` for a branch-stale notice. The comparison is
/// `repos/<nwo>/compare/HEAD...<sha>`, answered by GitHub, so the text says
/// GitHub and never `origin/<x>`: a local remote may be named otherwise, be
/// stale, or not exist. The branch name is never printed twice: an unresolved
/// base keeps its sentinel prose, and a base equal to the branch is named by
/// relation. The raw label is left untouched everywhere else, because the
/// suppression compares it for identity.
pub(crate) fn base_branch_display(branch: &str, base_label: &str) -> String {
    if base_label == DEFAULT_BRANCH_LABEL {
        format!("{DEFAULT_BRANCH_LABEL} on GitHub")
    } else if base_label == branch {
        "its counterpart on GitHub".to_string()
    } else {
        format!("{base_label} on GitHub")
    }
}

/// The per-round line is a `debug!`, deliberately diverging from `GitSweeper`'s
/// `info!` round line: at this cadence an `info!` is about 2880 lines a day for
/// every user. Exposed as a value so a test can read the level instead of
/// pattern-matching a literal buried in a macro call.
pub(super) const ROUND_LOG_LEVEL: log::Level = log::Level::Debug;

#[cfg(test)]
mod tests;
