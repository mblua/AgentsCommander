//! The agents file `agents.30.instance.no-git.json` beside `settings.json`.
//! Owns reading and decoding it, merging its `agents` and `codingAgentProfiles` groups into the
//! load base, the atomic write, the one-shot export from `settings.json`, and the agents half of
//! a save in `save_agents_instance_file`.
//! This module reads the fallback state. `layer` maintains the readability registry.
//! Overlay and profile comparison rules live in `overlay`.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::filesystem::settings_sources;
mod layer;
mod overlay;
pub(crate) use self::layer::{
    agents_layer_unreadable_for_dir, agents_unreadable_cli_error, agents_unreadable_session_error,
    agents_unreadable_startup_notice, try_with_agents_layer_publication_state, AgentsLayerState,
};

#[cfg(test)]
use super::super::project_atomic_checkpoint;
use super::super::replace_settings_file_atomic;
use super::super::{
    next_settings_save_op_id, read_disk_object_for_write_typed, refresh_physical_pair_id_hashes,
    serialize_settings_component, validate_physical_identity_delta, AgentsInstanceRead,
    AppSettings, CodingAgentProfilesConfig, ProjectWriteMode, SettingsFileLock, SettingsSaveError,
    SettingsSaveLegacyOutward, SettingsSaveReason, SettingsSaveStage, OVERLAY_KEY_AGENTS,
};
use super::{
    duplicate_profile_document, registered_profile_raw_gate, registered_profiles_for_read,
    retain_configuration_commands, AgentConfig, StartupAgentRows,
};
use crate::config::instance_artifacts::{
    AGENTS_INSTANCE_FILE_NAME, SETTINGS_LOCAL_OVERRIDE_FILE_NAME,
};
#[cfg(test)]
pub(crate) use layer::{
    hold_agents_layer_state_for_test, try_with_agents_layer_publication_state_in,
    AgentsPublicationLockError,
};
#[cfg(test)]
pub(crate) use overlay::absent_main_overlay_comparison;
pub(crate) use overlay::{
    prepare_registered_profile_owner, refresh_registered_agent_row_metadata,
    restore_agents_groups_for_redecode, restore_codex_home_carrier,
    restrict_split_profile_mutation_rows, retain_selected_legacy_profile_aliases,
    retain_unknown_registered_agent_fields, validate_registered_overlay_profile_edits,
    validate_split_canonical_profile_edits,
};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The two top-level groups that live in `agents.30.instance.no-git.json`
/// instead of the settings file. Serde names, so the file reuses the settings shape.
pub(crate) const AGENTS_INSTANCE_KEYS: [&str; 2] = ["agents", "codingAgentProfiles"];

/// The agents file sits beside the settings file.
pub(crate) fn agents_instance_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name(AGENTS_INSTANCE_FILE_NAME)
}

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
    self::layer::apply_agents_layer_state(&mut settings.agents_layer, settings_path, state);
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

/// The agents-file half of a save, run under the settings lock before
/// the settings file is written. Returns the groups the agents file now holds, which
/// are exactly the keys the caller may strip from `out`. `Reconcile` never writes the
/// caller's groups; `Preserve` writes them except a key the overlay owns.
pub(crate) fn save_agents_instance_file(
    settings: &AppSettings,
    path: &Path,
    mode: &ProjectWriteMode,
    #[cfg(test)] disk: Option<&Map<String, Value>>,
    out: &Map<String, Value>,
    disk_gate_stage: SettingsSaveStage,
    prepared_groups: (Option<&Value>, Option<&Value>, Option<bool>),
) -> Result<Map<String, Value>, SettingsSaveError> {
    let (prepared_duplicate_agents, prepared_profiles, profiles_in_sidecar) = prepared_groups;
    let sidecar_path = agents_instance_path(path);
    let existing = read_existing_agents_instance(&sidecar_path, disk_gate_stage)?;
    let existing_groups = existing.as_ref().map(agents_instance_groups);
    // Read the physical base, never the request or its overlay. The legacy
    // settings group remains authoritative only when the sidecar lacks it.
    let legacy = if existing_groups.as_ref().is_some_and(|groups| {
        AGENTS_INSTANCE_KEYS
            .iter()
            .all(|key| groups.contains_key(*key))
    }) {
        None
    } else {
        read_disk_object_for_write_typed(path, disk_gate_stage)?
    };
    let base_profiles = existing_groups
        .as_ref()
        .and_then(|groups| groups.get("codingAgentProfiles"))
        .or_else(|| {
            legacy
                .as_ref()
                .and_then(|disk| disk.get("codingAgentProfiles"))
        });
    let target = match mode {
        #[cfg(test)]
        ProjectWriteMode::Reconcile { .. } => {
            let target = existing
                .clone()
                .unwrap_or_else(|| disk.map(agents_instance_groups).unwrap_or_default());
            if existing.is_none() && !target.is_empty() {
                write_agents_instance_file(&target, &sidecar_path)?;
            }
            return Ok(agents_instance_groups(&target));
        }
        ProjectWriteMode::Preserve => {
            // With neither physical file present, an overlay-backed first save
            // establishes the main owner only. Defaults/effective overlay data
            // do not grant authority to create a registered sidecar.
            if existing.is_none() && legacy.is_none() && !settings.local_overlay_state.is_empty() {
                return Ok(Map::new());
            }
            collect_preserved_agents_groups(
                settings,
                &sidecar_path,
                out,
                (existing_groups.as_ref(), base_profiles),
                profiles_in_sidecar,
            )?
        }
    };
    // A carrier belongs to a group this file already owns. An empty target
    // must not create an absent sidecar from a legacy main-file carrier.
    if existing.is_none() && target.is_empty() {
        return Ok(Map::new());
    }
    let before = physical_agents_before(legacy.as_ref(), existing_groups.as_ref());
    let editable_agents = matches!(mode, ProjectWriteMode::Preserve)
        && !settings.local_overlay_state.owns_top_level("agents");
    let editable_profiles = matches!(mode, ProjectWriteMode::Preserve)
        && !settings
            .local_overlay_state
            .owns_top_level("codingAgentProfiles");
    let rejected =
        |reason: String| agents_instance_rejected(disk_gate_stage, &sidecar_path, reason);
    let target = finalize_agents_target(
        target,
        &before,
        existing.as_ref(),
        base_profiles,
        (prepared_duplicate_agents, prepared_profiles),
        (editable_agents, editable_profiles),
        &rejected,
    )?;
    finish_agents_instance_write(existing.as_ref(), target, &sidecar_path)
}

/// Applies the prepared groups and retention rules to the agents-file target,
/// then validates the physical identity delta.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the retained settings value is always a JSON object"
)]
fn finalize_agents_target(
    target: Map<String, Value>,
    before: &Map<String, Value>,
    existing: Option<&Map<String, Value>>,
    base_profiles: Option<&Value>,
    (prepared_duplicate_agents, prepared_profiles): (Option<&Value>, Option<&Value>),
    (editable_agents, editable_profiles): (bool, bool),
    rejected: &impl Fn(String) -> SettingsSaveError,
) -> Result<Map<String, Value>, SettingsSaveError> {
    let mut retained = Value::Object(target);
    if editable_agents && let Some(prepared) = prepared_duplicate_agents {
        retained["agents"] = prepared.clone();
    }
    retain_configuration_commands(
        &mut retained,
        &Value::Object(before.clone()),
        "id",
        false,
        editable_agents && prepared_duplicate_agents.is_none(),
        editable_profiles,
    )
    .map_err(rejected)?;
    let mut target = retained
        .as_object()
        .expect("retained settings object")
        .clone();
    if editable_profiles {
        refresh_target_pair_id_hashes(&mut target, before, editable_agents).map_err(rejected)?;
    }
    if let Some(prepared) = prepared_profiles {
        apply_prepared_agents_groups(&mut target, prepared, editable_agents, editable_profiles);
    }
    // Prepared packets may retain original raw rows. Derive metadata from the
    // final physical rows, after insertion, without changing protected rows.
    if editable_agents {
        refresh_registered_agent_row_metadata(&mut target).map_err(rejected)?;
    }
    // Prepared canonical profiles cannot replace the physical owner's HOME carrier.
    restore_codex_home_carrier(&mut target, base_profiles);
    if editable_agents || editable_profiles {
        let physical_before = if prepared_profiles.is_some()
            && before
                .get("codingAgentProfiles")
                .is_some_and(|profiles| profiles.get("profileBindingVersion").is_none())
        {
            // A legacy same-owner transfer already owns these incumbents in
            // main. Moving their packet must not turn them into new duplicates.
            before.clone()
        } else {
            existing.cloned().unwrap_or_default()
        };
        validate_physical_identity_delta(
            &physical_before,
            &target,
            editable_agents,
            editable_profiles,
        )
        .map_err(rejected)?;
    }
    Ok(target)
}

/// Reads the physical agents file for a save; an unreadable file refuses the
/// overwrite.
fn read_existing_agents_instance(
    sidecar_path: &Path,
    disk_gate_stage: SettingsSaveStage,
) -> Result<Option<Map<String, Value>>, SettingsSaveError> {
    read_agents_instance_file(sidecar_path).map_err(|e| {
        SettingsSaveError::io(
            disk_gate_stage,
            sidecar_path,
            None,
            std::io::Error::other(e.clone()),
            SettingsSaveLegacyOutward::DiskRead(format!(
                "Refusing to overwrite {}: {e}",
                sidecar_path.display()
            )),
        )
    })
}

/// The physical groups before the save: legacy main-file groups, overridden by
/// the agents file's own groups.
fn physical_agents_before(
    legacy: Option<&Map<String, Value>>,
    existing_groups: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let mut before = legacy.map(agents_instance_groups).unwrap_or_default();
    if let Some(groups) = existing_groups {
        before.extend(groups.clone());
    }
    before
}

/// The disk-validation rejection of an agents-file save.
fn agents_instance_rejected(
    disk_gate_stage: SettingsSaveStage,
    sidecar_path: &Path,
    reason: String,
) -> SettingsSaveError {
    SettingsSaveError::semantic(
        disk_gate_stage,
        sidecar_path,
        None,
        SettingsSaveReason::DiskSettingsValidationRejected,
        SettingsSaveLegacyOutward::DiskValidation(reason),
    )
}

/// Refreshes the target's pair id hashes from its physical agents rows,
/// validating those rows first when the agents group is not editable.
fn refresh_target_pair_id_hashes(
    target: &mut Map<String, Value>,
    before: &Map<String, Value>,
    editable_agents: bool,
) -> Result<(), String> {
    // A present empty physical agents array is authoritative. Never substitute
    // the effective (possibly overlay-owned) base for physical metadata.
    let agents = target
        .get("agents")
        .or_else(|| before.get("agents"))
        .cloned();
    if !editable_agents && let Some(rows) = &agents {
        let _: Vec<AgentConfig> =
            serde_json::from_value(rows.clone()).map_err(|error| error.to_string())?;
    }
    if let Some(profiles) = target.get_mut("codingAgentProfiles") {
        refresh_physical_pair_id_hashes(agents.as_ref(), profiles);
    }
    Ok(())
}

/// Places the prepared profiles and agents groups into the editable groups the
/// target already holds.
fn apply_prepared_agents_groups(
    target: &mut Map<String, Value>,
    prepared: &Value,
    editable_agents: bool,
    editable_profiles: bool,
) {
    if editable_profiles && target.contains_key("codingAgentProfiles") {
        match prepared.get("codingAgentProfiles") {
            Some(profiles) => {
                target.insert("codingAgentProfiles".into(), profiles.clone());
            }
            None => {
                target.remove("codingAgentProfiles");
            }
        }
    }
    if editable_agents
        && target.contains_key("agents")
        && let Some(rows) = prepared.get("agents")
    {
        target.insert("agents".into(), rows.clone());
    }
}

/// Keeps unrelated physical fields, then writes the agents file only when it
/// changed and is not empty. Returns the groups the file now holds.
fn finish_agents_instance_write(
    existing: Option<&Map<String, Value>>,
    mut target: Map<String, Value>,
    sidecar_path: &Path,
) -> Result<Map<String, Value>, SettingsSaveError> {
    // Preserve unrelated physical fields as well as recognized groups.
    if let Some(existing) = existing {
        for (key, value) in existing {
            if !AGENTS_INSTANCE_KEYS.contains(&key.as_str()) {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    if existing == Some(&target) {
        return Ok(agents_instance_groups(&target));
    }
    if !target.is_empty() {
        write_agents_instance_file(&target, sidecar_path)?;
    }
    Ok(agents_instance_groups(&target))
}

pub(crate) fn collect_preserved_agents_groups(
    settings: &AppSettings,
    sidecar_path: &Path,
    out: &Map<String, Value>,
    physical: (Option<&Map<String, Value>>, Option<&Value>),
    profiles_in_sidecar: Option<bool>,
) -> Result<Map<String, Value>, SettingsSaveError> {
    let (existing_groups, base_profiles) = physical;
    let mut groups = existing_groups.cloned().unwrap_or_default();
    // `out` is read after `write_identity_rows` and `restore_base`, so
    // the identity rows and the base values reach the agents file.
    for key in AGENTS_INSTANCE_KEYS {
        // Publication eligibility comes from the original physical owner,
        // independently of whether profile conversion was possible. A
        // canonical main owner stays put; legacy and new ordinary groups
        // retain the established materialization path.
        let owns = existing_groups
            .as_ref()
            .is_some_and(|groups| groups.contains_key(key))
            || !base_profiles.is_some_and(|profiles| {
                profiles.get("profileBindingVersion") == Some(&Value::from(1))
            });
        let canonical_split_rows = key == "agents"
            && existing_groups.as_ref().is_some_and(|groups| {
                !groups.contains_key("agents")
                    && groups.get("codingAgentProfiles").is_some_and(|profiles| {
                        profiles.get("profileBindingVersion") == Some(&Value::from(1))
                    })
            });
        if !owns
            || canonical_split_rows
            || (key == "codingAgentProfiles" && profiles_in_sidecar == Some(false))
        {
            continue;
        }
        if settings.local_overlay_state.owns_top_level(key) {
            continue;
        }
        let value = match out.get(key) {
            Some(value) => value.clone(),
            None if key == AGENTS_INSTANCE_KEYS[0] => {
                serialize_settings_component(&settings.agents, sidecar_path)?
            }
            None => serialize_settings_component(&settings.coding_agent_profiles, sidecar_path)?,
        };
        groups.insert(key.to_string(), value);
    }
    Ok(groups)
}
