//! The agents file `agents.30.instance.no-git.json` beside `settings.json`.
//! Owns reading and decoding it, merging its `agents` and `codingAgentProfiles` groups into the
//! load base, the atomic write and the one-shot export from `settings.json`. The agents half
//! of a save (`save_agents_instance_file`) lives in `save/agents_instance.rs`.
//! This module reads the fallback state. `layer` maintains the readability registry.
//! Overlay and profile comparison rules live in `overlay`.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::filesystem::settings_sources;
mod overlay;

use super::super::agent_schema::AgentConfig;
use super::super::agents_layer::{
    agents_unreadable_startup_notice, apply_agents_layer_state, AgentsLayerState,
};
#[cfg(test)]
use super::super::atomic_writer::project_atomic_checkpoint;
use super::super::atomic_writer::{next_settings_save_op_id, replace_settings_file_atomic};
use super::super::lock::SettingsFileLock;
use super::super::naming::{agents_instance_path, AGENTS_INSTANCE_KEYS};
use super::super::overlay::OVERLAY_KEY_AGENTS;
use super::super::save_error::{SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveStage};
use super::super::schema::{AppSettings, CodingAgentProfilesConfig};
use super::command::StartupAgentRows;
use super::profile::duplicate_profile_document;
use super::registered_profile::{registered_profile_raw_gate, registered_profiles_for_read};
use crate::config::instance_artifacts::{
    AGENTS_INSTANCE_FILE_NAME, SETTINGS_LOCAL_OVERRIDE_FILE_NAME,
};
#[cfg(test)]
pub(crate) use overlay::absent_main_overlay_comparison;
pub(crate) use overlay::{
    prepare_registered_profile_owner, refresh_registered_agent_row_metadata,
    restore_agents_groups_for_redecode, restrict_split_profile_mutation_rows,
    retain_selected_legacy_profile_aliases, retain_unknown_registered_agent_fields,
    validate_registered_overlay_profile_edits, validate_split_canonical_profile_edits,
};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// `Ok(None)` when the file is absent. A file that is unreadable, is not
/// a JSON object, or holds a group that does not decode as its `AppSettings` field is
/// an `Err`: callers keep what they have and never replace it.
pub(crate) fn read_agents_instance_file(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    read_agents_instance_file_labeled(path, path)
}

pub(crate) fn read_agents_instance_file_labeled(
    path: &Path,
    label: &Path,
) -> Result<Option<Map<String, Value>>, String> {
    let contents = match settings_sources::text(path) {
        Ok(contents) => contents,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("could not read {}: {e}", label.display())),
    };
    parse_agents_instance_contents(&contents, label).map(Some)
}

/// Update the settings field and the directory registry through the same setter.
pub(crate) fn set_agents_layer_state(
    settings: &mut AppSettings,
    settings_path: &Path,
    state: AgentsLayerState,
) {
    apply_agents_layer_state(&mut settings.agents_layer, settings_path, state);
}

/// (B3, option C) - the agents layer's state from the file alone, for the
/// defaults fallback, where no merge result survives.
pub(crate) fn agents_layer_state_at(settings_path: &Path) -> AgentsLayerState {
    agents_layer_state_at_labeled(settings_path, settings_path)
}

pub(crate) fn agents_layer_state_at_labeled(
    io_path: &Path,
    settings_path: &Path,
) -> AgentsLayerState {
    let path = agents_instance_path(settings_path);
    match read_agents_instance_file_labeled(&agents_instance_path(io_path), &path) {
        Ok(_) => AgentsLayerState::Readable,
        Err(reason) => AgentsLayerState::Unreadable { path, reason },
    }
}

/// The decode half of `read_agents_instance_file_labeled`, shared with the owner's
/// single capture so both judge the same bytes the same way.
pub(crate) fn parse_agents_instance_contents(
    contents: &str,
    label: &Path,
) -> Result<Map<String, Value>, String> {
    if let Some(reason) = duplicate_profile_document(contents.as_bytes(), label) {
        log::warn!("{reason}");
    }
    let map = match serde_json::from_str::<Value>(contents) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return Err(format!("{} is not a JSON object", label.display())),
        Err(e) => return Err(format!("{} is not valid JSON: {e}", label.display())),
    };
    if let Some(agents) = map.get(AGENTS_INSTANCE_KEYS[0]) {
        serde_json::from_value::<Vec<AgentConfig>>(agents.clone())
            .map_err(|e| format!("{} holds an undecodable agents array: {e}", label.display()))?;
    }
    let source = Value::Object(map.clone());
    let projected = registered_profiles_for_read(&source);
    if let Some(profiles) = projected.get(AGENTS_INSTANCE_KEYS[1]) {
        serde_json::from_value::<CodingAgentProfilesConfig>(profiles.clone()).map_err(|e| {
            format!(
                "{} holds an undecodable codingAgentProfiles object: {e}",
                label.display()
            )
        })?;
    }
    Ok(map)
}

/// The groups `object` actually holds, key by key.
pub(crate) fn agents_instance_groups(object: &Map<String, Value>) -> Map<String, Value> {
    AGENTS_INSTANCE_KEYS
        .iter()
        .filter_map(|key| object.get(*key).map(|v| ((*key).to_string(), v.clone())))
        .collect()
}

/// Load merge, on the raw base object before the overlay merge: each
/// group the agents file holds replaces the base object's key. When no source
/// supplies `agents`, `[]` is inserted, so a deleted or corrupt agents file costs
/// the agent list and never every other setting. A corrupt file is logged, keeps
/// the values already in `base`, and returns the unreadable state (option C).
pub(crate) fn merge_agents_instance_file(
    settings_path: &Path,
    base: &mut Value,
) -> AgentsLayerState {
    merge_agents_instance_file_labeled(settings_path, settings_path, base)
}

pub(crate) fn merge_agents_instance_file_labeled(
    io_path: &Path,
    settings_path: &Path,
    base: &mut Value,
) -> AgentsLayerState {
    merge_agents_instance_file_with_capture(io_path, settings_path, base, None)
}

pub(crate) fn merge_agents_instance_file_with_capture(
    io_path: &Path,
    settings_path: &Path,
    base: &mut Value,
    capture: Option<&mut Option<StartupAgentRows>>,
) -> AgentsLayerState {
    let path = agents_instance_path(settings_path);
    let read = read_agents_instance_file_labeled(&agents_instance_path(io_path), &path);
    merge_agents_instance_groups(path, read, base, capture)
}

/// The merge half of `merge_agents_instance_file_with_capture`, over a read the
/// caller already made, so one capture never reads the agents file twice.
pub(crate) fn merge_agents_instance_groups(
    path: PathBuf,
    read: AgentsInstanceRead,
    base: &mut Value,
    capture: Option<&mut Option<StartupAgentRows>>,
) -> AgentsLayerState {
    let mut sidecar_owner = false;
    let mut sidecar_absent = false;
    let state = match read {
        Ok(None) => {
            sidecar_absent = true;
            AgentsLayerState::Readable
        }
        Ok(Some(sidecar)) => {
            sidecar_owner = sidecar.contains_key("agents");
            if let Some(object) = base.as_object_mut() {
                object.extend(agents_instance_groups(&sidecar));
            }
            AgentsLayerState::Readable
        }
        Err(reason) => {
            log::error!("{} ({reason})", agents_unreadable_startup_notice(&path));
            AgentsLayerState::Unreadable { path, reason }
        }
    };
    if let Some(object) = base.as_object_mut() {
        object
            .entry(AGENTS_INSTANCE_KEYS[0])
            .or_insert_with(|| Value::Array(Vec::new()));
    }
    if let Some(capture) = capture
        && matches!(state, AgentsLayerState::Readable)
    {
        *capture = base
            .get("agents")
            .cloned()
            .and_then(|raw| StartupAgentRows::capture(raw, sidecar_owner, sidecar_absent));
    }
    state
}

/// Writes the agents file through `<name>.<pid>.<op>.tmp`, synced, then
/// replaced onto the destination. The temporary is removed on any failure.
pub(crate) fn write_agents_instance_file(
    groups: &Map<String, Value>,
    path: &Path,
) -> Result<(), SettingsSaveError> {
    let bytes = serde_json::to_vec_pretty(&Value::Object(groups.clone())).map_err(|source| {
        SettingsSaveError::json(
            SettingsSaveStage::Serialize,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    let op_id = next_settings_save_op_id();
    let tmp_path = path.with_file_name(format!(
        "{AGENTS_INSTANCE_FILE_NAME}.{}.{op_id}.tmp",
        std::process::id()
    ));
    let io_error = |stage: SettingsSaveStage, source: std::io::Error| {
        SettingsSaveError::io(
            stage,
            path,
            Some(&tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    };
    let result = (|| {
        #[cfg(test)]
        project_atomic_checkpoint(path, SettingsSaveStage::TempCreate)?;
        let mut temporary = settings_sources::agents_stage(&tmp_path)
            .map_err(|e| io_error(SettingsSaveStage::TempCreate, e))?;
        settings_sources::write_stage(&mut temporary, &bytes)
            .map_err(|e| io_error(SettingsSaveStage::TempWrite, e))?;
        settings_sources::sync_stage(&temporary)
            .map_err(|e| io_error(SettingsSaveStage::TempSync, e))?;
        drop(temporary);
        #[cfg(test)]
        project_atomic_checkpoint(path, SettingsSaveStage::AtomicReplace)?;
        replace_settings_file_atomic(&tmp_path, path)
            .map_err(|e| io_error(SettingsSaveStage::AtomicReplace, e))
    })();
    if result.is_err() {
        let _ = settings_sources::remove_stage(&tmp_path);
    }
    result
}

/// One-shot export of the legacy `agents` and `codingAgentProfiles`
/// keys still in the settings file. Writes the agents file before anything is
/// stripped and moves the disk values verbatim; true means "save", and that save
/// strips the keys. Never overwrites or merges an existing agents file.
pub(crate) fn export_agents_to_instance_file(
    settings: &mut AppSettings,
    settings_path: &Path,
) -> bool {
    // R12n: the read, the existence check and the write are one
    // decision, so they run under the settings lock. It is released on return,
    // before the loader's own save takes it again.
    let _lock = match SettingsFileLock::acquire_contextual(
        settings_path,
        std::time::Duration::from_secs(2),
        "export_agents_to_instance_file",
    ) {
        Ok(lock) => lock,
        Err(e) => {
            log::error!("[settings-migration] #2716 - {e}; nothing exported, nothing stripped");
            return false;
        }
    };
    if let Err(reason) = registered_profile_raw_gate(settings_path) {
        log::warn!("{reason}");
        return false;
    }
    let legacy = match settings_sources::text(settings_path)
        .ok()
        .and_then(|contents| serde_json::from_str::<Value>(&contents).ok())
    {
        Some(Value::Object(disk)) => agents_instance_groups(&disk),
        _ => return false,
    };
    if legacy.is_empty() {
        return false;
    }
    if legacy
        .get("codingAgentProfiles")
        .and_then(|profiles| profiles.get("profileBindingVersion"))
        == Some(&Value::from(1))
    {
        // Canonical groups keep their physical owner. Only the admitted legacy
        // preparation may transfer a registered profile packet to the sidecar.
        return false;
    }
    let path = agents_instance_path(settings_path);
    if settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_AGENTS)
    {
        log::info!(
            "[settings-migration] #2716 - the overlay {} owns agents; agents and \
                codingAgentProfiles stay in {} and are not exported",
            settings_path
                .with_file_name(SETTINGS_LOCAL_OVERRIDE_FILE_NAME)
                .display(),
            settings_path.display()
        );
        return false;
    }
    match read_agents_instance_file(&path) {
        Err(e) => {
            log::error!("[settings-migration] #2716 - {e}; nothing exported, nothing stripped");
            false
        }
        Ok(Some(_)) => {
            log::warn!(
                "[settings-migration] #2716 - {} still carries agents or codingAgentProfiles while \
                    {} exists; the agents file wins and is not overwritten",
                settings_path.display(),
                path.display()
            );
            false
        }
        Ok(None) => match write_agents_instance_file(&legacy, &path) {
            Ok(()) => {
                log::info!(
                    "[settings-migration] #2716 - exported agents and codingAgentProfiles to {}",
                    path.display()
                );
                true
            }
            Err(e) => {
                log::error!("[settings-migration] #2716 - {e}; nothing stripped");
                false
            }
        },
    }
}

/// One read of the agents file: `Ok(None)` is verified absence.
pub(crate) type AgentsInstanceRead = Result<Option<Map<String, Value>>, String>;
