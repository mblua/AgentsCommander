//! Locked write pipeline for `agents.30.instance.no-git.json`.
//! Includes collecting preserved agent groups, retaining commands, refreshing pair hashes and
//! validating physical identity deltas before writing; excludes `settings.json` writes and reads.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::agent::{
    agents_instance_groups, read_agents_instance_file, refresh_registered_agent_row_metadata,
    restore_codex_home_carrier, retain_configuration_commands, validate_physical_identity_delta,
    write_agents_instance_file,
};
use super::super::agent_schema::AgentConfig;
use super::super::atomic_writer::serialize_settings_component;
use super::super::field::ProjectWriteMode;
use super::super::naming::{agents_instance_path, AGENTS_INSTANCE_KEYS};
use super::super::save_error::{
    SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveReason, SettingsSaveStage,
};
use super::super::schema::AppSettings;
use super::super::source::refresh_physical_pair_id_hashes;
use super::disk_gate::read_disk_object_for_write_typed;
use serde_json::{Map, Value};
use std::path::Path;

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
