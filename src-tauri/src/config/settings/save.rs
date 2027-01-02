//! Entry point of settings persistence and the shared atomic JSON writer.
//! `save_settings` preserves the on-disk project fields and writes the rest;
//! `write_value_atomic` does the unique-temp, fsync, rename and read-back check.
//! `persist_loaded_settings_migrations` does the backup, write and adoption of the startup
//! migration save that the loader asks for.
//! `refresh_project_paths_from_disk` copies the project lists on disk into memory.
//! Owns the save op-id counter. Errors live in `save/error.rs`, the file lock in
//! `save/lock.rs`, narrow disk operations in `save/disk.rs`, the value builder in `save/value.rs`.

use super::agent::{
    agents_instance_groups, coding_agent_identity_with_physical_overlay, normalize_agent_order,
    read_agents_instance_file, set_agents_layer_state, StartupAgentRows,
};
use super::agents_layer::AgentsLayerState;
#[cfg(test)]
use super::atomic_writer::write_value_atomic;
use super::backup::write_pre_384_v1_backup;
use super::field::{
    MainWindowPlacementWriteMode, ProjectWriteMode, TerminalSnapshotGateWriteMode,
    FIELD_PROJECT_PATH,
};
#[cfg(test)]
use super::load::SETTINGS_PRESERVE_LOCK_HOOK;
use super::lock::SettingsFileLock;
use super::naming::{agents_instance_path, settings_path};
use super::project_path::{empty_project_transaction, select_project_source_locked};
#[cfg(test)]
use super::reconcile_project_state_to_path;
#[cfg(test)]
use super::save_error::SettingsSaveLegacyOutward;
use super::save_error::{
    report_settings_save_error, SettingsSaveError, SettingsSaveReportSurface, SettingsSaveStage,
};
use super::schema::AppSettings;
use crate::config::instance_artifacts::SETTINGS_FILE_NAME;
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::Arc;

mod agents_instance;
pub(crate) mod disk;
mod disk_gate;
mod locked;
mod value;

#[cfg(test)]
pub(crate) use agents_instance::save_agents_instance_file;
#[cfg(test)]
pub(crate) use disk::{
    compare_and_set_terminal_snapshots_enabled_at_path,
    read_pty_input_project_paths_strict_from_path,
    read_terminal_snapshot_security_settings_strict_from_path,
    read_terminal_snapshot_security_settings_strict_offloaded,
    refresh_and_decode_project_paths_from_path, set_main_window_placement_at_path,
    TerminalSnapshotSecuritySettings,
};
pub(crate) use disk_gate::read_disk_object_for_write_typed;
#[cfg(test)]
pub(crate) use disk_gate::validate_non_project_settings;
pub(crate) use locked::save_settings_value_locked_with_startup;
#[cfg(test)]
pub(crate) use value::preserve_main_window_placement_keys;

/// Save unrelated settings under the shared settings lock. Migration completes
/// first; afterward the sidecar bytes are preserved exactly and all six project
/// keys are excluded from managed settings. The returned runtime view is decoded
/// from the authoritative sidecar, never from a renderer's project draft.
pub fn save_settings(settings: &AppSettings) -> Result<AppSettings, String> {
    let dir = super::super::config_dir().ok_or("Could not determine home directory")?;
    let path = dir.join(SETTINGS_FILE_NAME);
    save_settings_to_path_preserving_project_paths(settings, &path)
}

/// Snapshot fixture/migration writer only. Production operations own a token
/// spanning fresh reads, mutation, sidecar commit, revalidation and rollback.
#[cfg(test)]
pub fn save_settings_with_project_paths(settings: &AppSettings) -> Result<(), String> {
    let dir = super::super::config_dir().ok_or("Could not determine home directory")?;
    let path = dir.join(SETTINGS_FILE_NAME);
    save_settings_with_project_paths_to_path(settings, &path)
}

#[cfg(test)]
pub(crate) fn save_settings_with_project_paths_to_path(
    settings: &AppSettings,
    path: &Path,
) -> Result<(), String> {
    reconcile_project_state_to_path(settings, path, true, true).map(|_| ())
}

/// The preserve-disk wrapper behind the default
/// `save_settings`. Preserves all six on-disk project fields (materializing a
/// group only when disk has no truth), then hands off to the hardened
/// atomic writer and returns the fresh-decoded settings.
pub(crate) fn save_settings_to_path_preserving_project_paths(
    settings: &AppSettings,
    path: &Path,
) -> Result<AppSettings, String> {
    save_settings_to_path_preserving_project_paths_typed(settings, path).map_err(|error| {
        report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
    })
}

pub(crate) fn save_settings_to_path_preserving_project_paths_typed(
    settings: &AppSettings,
    path: &Path,
) -> Result<AppSettings, SettingsSaveError> {
    save_settings_value(settings, path, ProjectWriteMode::Preserve)
}

/// Raw writer: serialize `AppSettings` verbatim (three primary project fields;
/// the companion fields are `#[serde(skip)]`, yielding a legacy-shaped file).
/// Used only for test seeding; production writes go through the preserve/
/// reconcile modes so companions are materialized.
pub(crate) fn persist_loaded_settings_migrations(
    settings: &mut AppSettings,
    path: &Path,
    legacy_profiles_detected: bool,
    legacy_profiles_contents: &Option<String>,
    startup: Option<&StartupAgentRows>,
) {
    let backup_ok = if legacy_profiles_detected {
        match legacy_profiles_contents.as_deref() {
            Some(contents) => match write_pre_384_v1_backup(path, contents) {
                Ok(()) => true,
                Err(e) => {
                    log::error!(
                        target: concat!(env!("CARGO_CRATE_NAME"), "::config::settings::load"),
                        "Failed to persist settings v2 migration backup; leaving settings.json \
                            untouched: {e}"
                    );
                    false
                }
            },
            None => true,
        }
    } else {
        true
    };
    if backup_ok {
        // P1 - the migration write is authorized, so persist explicit
        // contiguous ordinals. Finalize already ran at load; this renumber is
        // the write-side guarantee and cannot re-sort or revive stale values.
        normalize_agent_order(&mut settings.agents);
        // Route the startup root-token/migration write through PRESERVE
        // mode so it cannot erase project companions/conflicts before the
        // first snapshot, and so a present-but-invalid file is never
        // overwritten (the preserve writer's disk gate returns Err). On
        // success adopt the fresh-decoded settings so runtime/hidden agree.
        match save_settings_value_with_startup(settings, path, ProjectWriteMode::Preserve, startup)
        {
            Ok(written) => *settings = written,
            Err(error) => {
                let _ =
                    report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn save_settings_to_path(
    settings: &AppSettings,
    path: &Path,
) -> Result<(), SettingsSaveError> {
    let value = serde_json::to_value(settings).map_err(|source| {
        let outward = format!("Failed to serialize settings: {source}");
        SettingsSaveError::json(
            SettingsSaveStage::Serialize,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::Serialize(outward),
        )
    })?;
    write_value_atomic(&value, path).map(|_| ())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiskProjectLists {
    pub project_paths: Vec<String>,
    pub project_path: Option<String>,
    pub archived_project_paths: Option<Vec<String>>,
}

pub(crate) fn read_project_paths_from_disk(
    path: &Path,
) -> Result<Option<DiskProjectLists>, String> {
    let transaction =
        empty_project_transaction(path, "read_project_paths_from_disk").map_err(|error| {
            report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
        })?;
    let selected = select_project_source_locked(&transaction).map_err(|error| {
        report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
    })?;
    if selected.legacy.is_none() && selected.destination.is_none() {
        return Ok(None);
    }
    project_lists_from_projection(&selected.projection)
}

pub(crate) fn project_lists_from_projection(
    projection: &Map<String, Value>,
) -> Result<Option<DiskProjectLists>, String> {
    let value = Value::Object(projection.clone());
    let path = Path::new(crate::config::instance_artifacts::PROJECT_PATHS_FILE_NAME);
    let project_paths = match value.get("projectPaths") {
        None | Some(serde_json::Value::Null) => value
            .get(FIELD_PROJECT_PATH)
            .and_then(Value::as_str)
            .map(str::to_string)
            .into_iter()
            .collect(),
        // Non-string elements are dropped here, but rejected in the
        // archivedProjectPaths arm below. Deliberate. `projectPaths` only feeds
        // discovery; `archivedProjectPaths` feeds session retention, where a
        // silently-emptied list deletes sessions. Tightening this one is
        // a separate decision.
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect::<Vec<_>>(),
        Some(other) => {
            return Err(format!(
                "{}: projectPaths is {}, not an array (aborting save)",
                path.display(),
                other
            ));
        }
    };
    let project_path = value
        .get("projectPath")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let archived_project_paths = match value.get("archivedProjectPaths") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Array(arr)) => {
            // R2-G5: a non-string element is corruption, not an entry to
            // skip. The `projectPaths` arm above silently drops non-strings;
            // do not copy that here. `[123]` would read as `Some(vec![])`,
            // meaning disk authoritatively says nothing is archived.
            let mut archived = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(archived_path) = item.as_str() else {
                    return Err(format!(
                        "{}: archivedProjectPaths contains {}, not a string (aborting save)",
                        path.display(),
                        item
                    ));
                };
                archived.push(archived_path.to_string());
            }
            Some(archived)
        }
        Some(other) => {
            return Err(format!(
                "{}: archivedProjectPaths is {}, not an array (aborting save)",
                path.display(),
                other
            ));
        }
    };
    Ok(Some(DiskProjectLists {
        project_paths,
        project_path,
        archived_project_paths,
    }))
}

/// Overwrite `settings`' in-memory project lists with the
/// disk-authoritative ones. The deliberate list mutators
/// (`open_project`/`new_project`/`remove_project`)
/// call this under the `SettingsState` write lock BEFORE they add/remove, so a
/// concurrent CLI append is reconciled into the list rather than clobbered by the
/// following verbatim write. Aborts (propagates `Err`) on a non-`NotFound` read
/// error per G2; a missing home dir is a no-op (the following save surfaces it).
pub fn refresh_project_paths_from_disk(settings: &mut AppSettings) -> Result<(), String> {
    let Some(path) = settings_path() else {
        return Ok(());
    };
    refresh_project_paths_from_path(settings, &path)
}

pub(crate) fn refresh_project_paths_from_path(
    settings: &mut AppSettings,
    path: &Path,
) -> Result<(), String> {
    let lists = read_project_paths_from_disk(path).inspect_err(|error| {
        settings.project_paths_persistence_error = Some(error.clone());
    })?;
    if let Some(lists) = lists {
        settings.project_paths = lists.project_paths;
        settings.project_path = lists.project_path;
        settings.archived_project_paths = lists.archived_project_paths.unwrap_or_default();
    }
    settings.project_paths_persistence_error = None;
    Ok(())
}

/// Whether the current hidden project state carries structural corruption, which
/// must block any explicit project-list mutation (§4.2).
pub(crate) fn project_state_has_structural(settings: &AppSettings) -> bool {
    settings.project_paths_persistence_error.is_some()
        || settings.project_path_state.has_structural()
}

/// Refresh clone-based state replacements while borrowing their file lock.
/// Unavailable raw inputs clear transition evidence rather than retaining a stale seed source.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "serialized settings are always a JSON object"
)]
pub(crate) fn refresh_coding_agent_identity_at_locked_path(
    settings: &mut AppSettings,
    path: &Path,
) {
    let captured = (|| {
        let Some(object) =
            read_disk_object_for_write_typed(path, SettingsSaveStage::PreserveDiskGate)?
        else {
            return Ok(None);
        };
        let groups = read_agents_instance_file(&agents_instance_path(path));
        let layer = match &groups {
            Ok(_) => AgentsLayerState::Readable,
            Err(reason) => AgentsLayerState::Unreadable {
                path: agents_instance_path(path),
                reason: reason.clone(),
            },
        };
        let mut value = Value::Object(object);
        let groups = groups
            .ok()
            .flatten()
            .map(|groups| agents_instance_groups(&groups))
            .unwrap_or_default();
        let physical_groups = groups.keys().cloned().collect::<Vec<_>>();
        value.as_object_mut().unwrap().extend(groups);
        let raw = coding_agent_identity_with_physical_overlay(value, path, &physical_groups);
        Ok::<_, SettingsSaveError>(Some((raw, layer)))
    })();
    match captured {
        Ok(Some((raw, layer))) => {
            settings.coding_agent_identity_physical = Some(Arc::new(raw));
            set_agents_layer_state(settings, path, layer);
        }
        Ok(None) => settings.coding_agent_identity_physical = None,
        Err(error) => {
            log::warn!("[settings] binding physical refresh unavailable: {error:?}");
            settings.coding_agent_identity_physical = None;
        }
    }
}

/// the project-aware atomic writer. Builds the output object per `mode`,
/// writes it atomically, then re-decodes the exact written value so the returned
/// `AppSettings` carries fresh runtime projections + hidden state (never the
/// possibly-stale caller state). See §4.2/§4.3.
pub(crate) fn save_settings_value(
    settings: &AppSettings,
    path: &Path,
    mode: ProjectWriteMode,
) -> Result<AppSettings, SettingsSaveError> {
    save_settings_value_with_startup(settings, path, mode, None)
}

pub(crate) fn save_settings_value_with_startup(
    settings: &AppSettings,
    path: &Path,
    mode: ProjectWriteMode,
    startup: Option<&StartupAgentRows>,
) -> Result<AppSettings, SettingsSaveError> {
    let _lock = SettingsFileLock::acquire_contextual(
        path,
        std::time::Duration::from_secs(2),
        "save_settings_value",
    )?;
    #[cfg(test)]
    SETTINGS_PRESERVE_LOCK_HOOK.with(|hook| {
        if let Some(callback) = hook.borrow().as_ref() {
            callback(path);
        }
    });
    save_settings_value_locked_with_startup(
        settings,
        path,
        mode,
        TerminalSnapshotGateWriteMode::Preserve,
        MainWindowPlacementWriteMode::Preserve,
        startup,
    )
}

/// Locked half of the project-aware writer. Assumes `settings.json.lock` is
/// already held by the caller (both production entry points acquire it before
/// reaching here), and performs #2058 backup rotation after a successful write.
pub(crate) fn save_settings_value_locked(
    settings: &AppSettings,
    path: &Path,
    mode: ProjectWriteMode,
    terminal_snapshot_gate_mode: TerminalSnapshotGateWriteMode,
    main_window_placement_mode: MainWindowPlacementWriteMode,
) -> Result<AppSettings, SettingsSaveError> {
    save_settings_value_locked_with_startup(
        settings,
        path,
        mode,
        terminal_snapshot_gate_mode,
        main_window_placement_mode,
        None,
    )
}
