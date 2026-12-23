//! Instance settings target and typed access to its existing persistence operations.

use crate::config::instance_artifacts::SETTINGS_FILE_NAME;
use std::path::PathBuf;

pub(crate) use super::save::disk::{
    compare_and_set_terminal_snapshots_enabled, read_pty_input_project_paths_strict,
    read_pty_input_project_paths_strict_offloaded, read_terminal_snapshot_project_paths_strict,
    read_terminal_snapshot_security_settings_strict,
    read_terminal_snapshot_security_settings_strict_offloaded, set_main_window_placement,
};
use super::{settings_path, AppSettings, ProjectPathsRepairStage, ProjectPathsWriteTransaction};
use super::{AgentHelpFile, BlockingMenusFile};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::path::Path;

#[derive(Clone)]
pub(crate) struct SettingsFileTarget {
    path: PathBuf,
}

pub(crate) fn instance_settings_target() -> Option<SettingsFileTarget> {
    settings_path().map(|path| SettingsFileTarget { path })
}

pub(crate) fn instance_settings_display_path() -> Option<String> {
    super::super::config_dir().map(|d| d.join(SETTINGS_FILE_NAME).to_string_lossy().into_owned())
}

pub(crate) fn persisted_instance_token_matches(directory: &Path, token: &str) -> bool {
    let settings_token = crate::path_identity::read_bounded_regular(
        &directory.join(SETTINGS_FILE_NAME),
        1024 * 1024,
    )
    .ok()
    .and_then(|(bytes, _)| crate::path_identity::parse_json_no_duplicates(&bytes).ok())
    .and_then(|value| {
        value
            .get("rootToken")
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    settings_token.as_deref() == Some(token)
}

pub(crate) struct SettingsProjectTransaction {
    transaction: ProjectPathsWriteTransaction,
}

pub(crate) struct SettingsProjectCheckpoint {
    projection: Map<String, Value>,
}

pub(crate) struct RegisteredProjects {
    pub active: Vec<PathBuf>,
    pub archived: Vec<PathBuf>,
    pub complete: bool,
}

impl SettingsFileTarget {
    pub(crate) fn with_registered_projects<T>(
        &self,
        current: &AppSettings,
        allow_empty_read: bool,
        run: impl FnOnce(&Path, RegisteredProjects) -> Result<T, String>,
    ) -> Result<T, String> {
        let dir = self.path.parent().ok_or("Missing settings directory")?;
        let mut projects = RegisteredProjects {
            active: vec![],
            archived: vec![],
            complete: false,
        };
        let Ok(_lock) = super::SettingsFileLock::acquire_contextual(
            &self.path,
            std::time::Duration::from_secs(2),
            "project_colors",
        ) else {
            // Only a palette query may fall back to a read without reconciliation.
            return if allow_empty_read {
                run(dir, projects)
            } else {
                Err("Project registry busy".into())
            };
        };
        let source = super::read_disk_object_for_write_typed(
            &self.path,
            super::SettingsSaveStage::ProjectPathsRefreshDiskGate,
        )
        .and_then(|_| super::select_project_source_at_locked_path(&self.path));
        if let Ok(source) = source {
            let healthy = |settings: &AppSettings| {
                !super::project_state_has_structural(settings)
                    && settings.project_path_state.issues().next().is_none()
            };
            let mut fresh = current.clone();
            super::apply_selected_project_state(&mut fresh, &source.projection);
            projects.complete = healthy(current)
                && healthy(&fresh)
                && (source.destination.is_some()
                    || !source.projection.is_empty()
                    || (current.project_paths.is_empty()
                        && current.archived_project_paths.is_empty()));
            let state = &fresh.project_path_state;
            for (pairs, paths) in [
                (state.active_pairs(), &mut projects.active),
                (state.archived_pairs(), &mut projects.archived),
            ] {
                for pair in pairs {
                    if pair.issue.is_none() {
                        if let Some(path) = &pair.selected {
                            paths.push(PathBuf::from(path));
                        }
                    }
                }
            }
        }
        run(dir, projects)
    }

    #[cfg(test)]
    pub(crate) fn project_lock_contended(&self) -> bool {
        matches!(
            super::SettingsFileLock::acquire(&self.path, std::time::Duration::ZERO),
            Err(super::SettingsSaveError {
                cause: super::SettingsSaveCause::Semantic(super::SettingsSaveReason::LockTimedOut),
                ..
            })
        )
    }

    pub(crate) fn begin_project_paths(
        &self,
        current: &AppSettings,
    ) -> Result<SettingsProjectTransaction, String> {
        super::project_path::transaction::begin_project_paths_transaction_at_path(
            current, &self.path,
        )
        .map(|transaction| SettingsProjectTransaction { transaction })
    }

    pub(crate) fn repair_project_paths(
        &self,
        current: &mut AppSettings,
    ) -> Result<(), (ProjectPathsRepairStage, String)> {
        super::project_path::transaction::repair_fresh_project_paths_at_path(current, &self.path)
    }

    pub(crate) fn read_agent_help_layers(&self) -> (AgentHelpFile, Option<String>, AgentHelpFile) {
        let (local, error) = super::agent::load_local_agent_help_file(&self.path);
        let remote = super::agent::load_remote_agent_help_file(&self.path);
        (local, error, remote)
    }

    pub(crate) fn read_remote_agent_help_check_stamp(&self) -> Option<DateTime<Utc>> {
        super::agent::read_remote_agent_help_check_stamp(&self.path)
    }

    pub(crate) fn read_remote_blocking_menus_check_stamp(&self) -> Option<DateTime<Utc>> {
        super::agent::read_remote_blocking_menus_check_stamp(&self.path)
    }

    pub(crate) fn write_remote_agent_help_check_stamp(
        &self,
        at: DateTime<Utc>,
    ) -> Result<(), String> {
        super::agent::write_remote_agent_help_check_stamp(&self.path, at)
    }

    pub(crate) fn write_remote_blocking_menus_check_stamp(
        &self,
        at: DateTime<Utc>,
    ) -> Result<(), String> {
        super::agent::write_remote_blocking_menus_check_stamp(&self.path, at)
    }

    pub(crate) fn write_remote_agent_help_cache(
        &self,
        file: AgentHelpFile,
        source_url: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<(), String> {
        super::agent::write_remote_agent_help_cache(&self.path, file, source_url, fetched_at)
    }

    pub(crate) fn write_remote_blocking_menus_cache(
        &self,
        file: BlockingMenusFile,
        source_url: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<(), String> {
        super::agent::write_remote_blocking_menus_cache(&self.path, file, source_url, fetched_at)
    }

    #[cfg(test)]
    pub(crate) fn for_test_path(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }
}

impl SettingsProjectTransaction {
    pub(crate) fn fresh_settings(&self) -> &AppSettings {
        self.transaction.fresh_settings()
    }

    pub(crate) fn refresh_raw_projects(&self, current: &mut AppSettings) -> Result<(), String> {
        self.transaction.refresh_raw_projects(current)
    }

    pub(crate) fn commit_project_groups(
        &mut self,
        candidate: &AppSettings,
        active: bool,
        archived: bool,
    ) -> Result<AppSettings, String> {
        self.transaction
            .commit_project_groups(candidate, active, archived)
    }

    pub(crate) fn checkpoint(&self) -> Result<SettingsProjectCheckpoint, String> {
        self.transaction
            .raw_project_projection()
            .map(|projection| SettingsProjectCheckpoint { projection })
    }

    pub(crate) fn restore_checkpoint(
        &mut self,
        checkpoint: &SettingsProjectCheckpoint,
    ) -> Result<AppSettings, String> {
        self.transaction
            .restore_raw_project_projection(&checkpoint.projection)
    }
}

#[cfg(test)]
pub(crate) fn settings_fixture_path(directory: &Path) -> PathBuf {
    directory.join(SETTINGS_FILE_NAME)
}

#[cfg(test)]
mod tests;
