//! Shared Tauri state types.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub(crate) use crate::startup::AppOutbox;

/// Tracks which sessions are currently detached into their own windows.
pub type DetachedSessionsState = Arc<Mutex<HashSet<uuid::Uuid>>>;

/// Serializes the config-seed critical section (`perform_config_seed`) for a
/// replica, so two concurrent same-replica spawns cannot clobber each other's
/// in-flight `<dest>.acseed-*` scratch during `clear_stale_seed_scratch`
/// (grinch HIGH-1; see `config/config_seed.rs` CONCURRENCY CONTRACT). Acquired
/// in `commands::session.rs` around the seed swap.
pub type ConfigSeedLockState = Arc<tokio::sync::Mutex<()>>;

/// §224 A.2.5 / G1 — set true while the post-startup session-restore loop is
/// running (`lib.rs` setup task that calls `create_session_inner` for every
/// persisted session). Read by `mailbox::handle_close_session` to decide
/// whether `session_ids.is_empty()` means "no live session for this FQN" or
/// "restore loop hasn't reached this session yet — retry briefly."
pub struct RestoreInProgress(pub AtomicBool);

/// Master token generated at app startup. Allows bypassing team validation (`can_reach`).
/// Persisted to `master-token.txt` in `config_dir` for CLI use. Regenerated on each app startup.
/// See #34.
/// Field is private — use `matches()` for constant-time comparison.
pub struct MasterToken(String);

impl MasterToken {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    /// Constant-time comparison to prevent timing oracle attacks.
    pub fn matches(&self, candidate: &str) -> bool {
        crate::token_comparison::equal(&self.0, candidate)
    }

    /// Display value (for printing to stdout at startup only).
    pub fn value(&self) -> &str {
        &self.0
    }
}

#[derive(Default)]
pub struct SnapshotStageHistory {
    current: Mutex<Option<&'static str>>,
}

impl SnapshotStageHistory {
    pub(crate) fn current_stage(&self) -> &'static str {
        self.current
            .lock()
            .ok()
            .and_then(|current| *current)
            .unwrap_or("none")
    }

    pub(crate) fn enter(&self, stage: &'static str) {
        if let Ok(mut current) = self.current.lock() {
            *current = Some(stage);
        }
    }

    #[cfg(test)]
    pub(crate) fn current_for_test(&self) -> &Mutex<Option<&'static str>> {
        &self.current
    }
}

/// Process-lived owners shared by every runtime and explicit component constructor.
#[derive(Clone)]
pub struct AppOwners {
    pub catalog_reseed: Arc<crate::config::coding_agents_catalog::CatalogReseedState>,
    pub installs: Arc<crate::agent_update::AgentInstallState>,
    pub startup_summary: Arc<crate::startup::StartupMigrationSummary>,
    pub response_effects: Arc<crate::session::selection::response_close::ResponseEffectRegistry>,
    pub coordinator_order: Arc<crate::config::coordinator_clocks::CoordinatorCreateOrder>,
    pub spawn: Arc<crate::pty::spawn_diagnostics::SpawnRegistry>,
    pub messages: Arc<crate::config::injected_messages::MessageWarnings>,
    pub snapshot_stage: Arc<SnapshotStageHistory>,
    pub remote: Arc<crate::pty::remote_watcher::RemoteActivityState>,
    pub git: Arc<crate::pty::git_watcher::GitState>,
    pub activity: Arc<crate::config::activity_log::ActivityCoalescer>,
    pub capture: Arc<crate::capture::state::CaptureState>,
    #[cfg(windows)]
    pub git_guard: Arc<crate::pty::local_backend::GitGuardTempSequence>,
}

#[allow(
    clippy::new_without_default,
    reason = "new() builds fresh shared owners; Default would hide that allocation"
)]
impl AppOwners {
    pub fn new() -> Self {
        Self {
            catalog_reseed: Arc::new(
                crate::config::coding_agents_catalog::CatalogReseedState::new(),
            ),
            installs: Arc::new(crate::agent_update::AgentInstallState::new()),
            startup_summary: Arc::new(crate::startup::StartupMigrationSummary::new()),
            response_effects: Arc::new(
                crate::session::selection::response_close::ResponseEffectRegistry::new(),
            ),
            coordinator_order: Arc::new(
                crate::config::coordinator_clocks::CoordinatorCreateOrder::new(),
            ),
            spawn: Arc::new(crate::pty::spawn_diagnostics::SpawnRegistry::new()),
            messages: Arc::new(crate::config::injected_messages::MessageWarnings::new()),
            snapshot_stage: Arc::new(SnapshotStageHistory::default()),
            remote: Arc::new(crate::pty::remote_watcher::RemoteActivityState::new()),
            git: Arc::new(crate::pty::git_watcher::GitState::new()),
            activity: Arc::new(crate::config::activity_log::ActivityCoalescer::new()),
            capture: Arc::new(crate::capture::state::CaptureState::new()),
            #[cfg(windows)]
            git_guard: Arc::new(crate::pty::local_backend::GitGuardTempSequence::new()),
        }
    }
}
