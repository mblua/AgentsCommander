//! Coding-agent profile resolution and per-replica profile selection.
//! Defines the request and result types (`ProfileResolutionRequest`, `ProfileResolution`,
//! `ProfileSelectionResolution`) and re-exports the resolver and selection submodules.
//! Reads and writes `tooling` strings in an agent's config pair (decisions or state file).
//! Also owns the pure in-memory edits of profile cells and slots used by the coding-agent op
//! layer (add, update, clear, slot remove), the GUI holder rule and a read-only view; these
//! never touch disk.

use crate::config::settings::{
    empty_profile_cell, is_valid_profile_letter, normalize_profile_letter, AppSettings,
    CodingAgentProfilesConfig, ProfileCellConfig, ProfileSlotConfig,
};
use crate::filesystem::coding_agent_profiles::{profile_path_symlink_metadata, read_profile_text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod paths;
mod replica_profile;
mod resolve;
mod selection_state;
mod selection_write;
mod source_selection;

pub use paths::validate_profile_selection_agent_path;
pub(crate) use paths::{agent_name_from_dir, configured_ac_roots};
pub use replica_profile::{
    read_replica_current_coding_agent, read_replica_profile, read_replica_profile_content_hash,
    read_replica_profile_result, set_agent_default_profile, set_instance_profile_override,
    set_replica_profile_content_hash,
};
pub use resolve::{resolve_profile, resolve_profile_selection};
#[cfg(test)]
pub(crate) use selection_state::PreparedSourceSelection;
#[cfg(test)]
use selection_state::SelectionWriteOutcome;
pub(crate) use selection_state::{apply_replica_selection_default, selection_state_from_value};
pub use selection_state::{
    read_replica_selection_default, read_replica_selection_state, write_replica_selection_default,
    ReplicaSelectionDefault, ReplicaSelectionExpectation, ReplicaSelectionPair,
    ReplicaSelectionState, SelectionLockTransition, SelectionWriteIntent,
};
pub use selection_write::{
    clear_replica_selection_lock, set_replica_coding_agent_selection, write_replica_selection,
};
pub(crate) use source_selection::{
    apply_identity_reference_patch, discover_source_inventory, prepare_identity_reference_patch,
    SourceSelectionTarget,
};
use source_selection::{identity_reference_value, plan_identity_reference_patch};

#[derive(Debug, Clone)]
pub struct ProfileResolutionRequest<'a> {
    pub coding_agent_id: &'a str,
    pub launch_path: Option<&'a Path>,
    pub agent_matrix_name: Option<&'a str>,
    pub requested_profile: Option<&'a str>,
    /// When true and `requested_profile` is present, the explicit request
    /// outranks the instance override (replica pin) for this resolution only.
    /// Wake dispatch sets this; all other callers leave it false.
    pub requested_profile_authoritative: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileResolution {
    pub requested_profile: String,
    pub effective_profile: String,
    pub fallback_chain: Vec<String>,
    pub fallback_applied: bool,
    pub cell: ProfileCellConfig,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProfileAgentPath {
    pub launch_path: PathBuf,
    pub origin_matrix_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSelectionResolution {
    pub requested_profile_input: Option<String>,
    pub instance_profile_override: Option<String>,
    pub origin_default_profile: Option<String>,
    pub agent_default_profile: Option<String>,
    pub resolution: ProfileResolution,
}

fn read_json_object(path: &Path) -> Option<Value> {
    let content = read_profile_text(path).ok()?;
    serde_json::from_str::<Value>(&content).ok()
}

/// (C1) - through the shared loader, so a state key such as
/// `profileContentHash` is served from the state file first.
fn read_tooling_string(agent_dir: &Path, key: &str) -> Option<String> {
    crate::config::agent_config::read_agent_local_config_json(agent_dir)
        .ok()??
        .get("tooling")?
        .get(key)?
        .as_str()
        .map(str::to_string)
}

/// (C3) - which file of the config pair a `tooling` string lives in.
#[derive(Clone, Copy)]
enum ToolingSide {
    Decisions,
    State,
}

fn write_tooling_string(
    agent_dir: &Path,
    side: ToolingSide,
    key: &str,
    value: Option<&str>,
) -> Result<(), String> {
    let metadata = profile_path_symlink_metadata(agent_dir).map_err(|e| {
        format!(
            "Agent config dir '{}' is not readable: {}",
            agent_dir.display(),
            e
        )
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(format!(
            "Agent config dir '{}' is not a real directory",
            agent_dir.display()
        ));
    }
    let config_path = crate::config::config_file_path(agent_dir);
    crate::config::agent_config::update_agent_config(&config_path, |decisions, state| {
        let obj = match side {
            ToolingSide::Decisions => decisions,
            ToolingSide::State => state,
        };
        let tooling_value = obj
            .entry("tooling".to_string())
            .or_insert_with(|| serde_json::json!({}));
        // A malformed `tooling` is never silently reset: the write fails
        // with the stored bytes untouched (shape-based, like agent_config).
        let tooling = tooling_value
            .as_object_mut()
            .ok_or_else(|| format!("tooling must be a JSON object at {}", config_path.display()))?;
        match value {
            Some(value) => {
                tooling.insert(key.to_string(), Value::String(value.to_string()));
            }
            None => {
                tooling.remove(key);
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// Complete semantic slots captured from the SAME original physical snapshots.
pub(crate) fn source_original_slots(
    target: &SourceSelectionTarget,
) -> Result<
    Vec<(
        crate::config::settings::SourceOriginalSlot,
        crate::config::settings::ConfigurationRef,
    )>,
    crate::config::settings::IdentityReferenceError,
> {
    use crate::config::settings::{ConfigurationRef, IdentityReferenceError, SourceOriginalSlot};
    let mut slots = Vec::new();
    let mut capture = |slot, value: &Value| -> Result<(), IdentityReferenceError> {
        if !value.is_object() {
            return Err(IdentityReferenceError::Conflict);
        }
        if let Some(reference) = value.get("configurationRef") {
            let reference: ConfigurationRef = serde_json::from_value(reference.clone())
                .map_err(|_| IdentityReferenceError::Conflict)?;
            if reference.version != 1 {
                return Err(IdentityReferenceError::Conflict);
            }
            slots.push((slot, reference));
        }
        Ok(())
    };
    let decisions = identity_reference_value(&target.physical_revision[0])?;
    let state = identity_reference_value(&target.physical_revision[1])?;
    if let Some(tooling) = decisions.get("tooling") {
        capture(SourceOriginalSlot::Decision, tooling)?;
        if let Some(default) = tooling.get("replicaSelectionDefault") {
            let slot = if target
                .root
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("_agent_"))
            {
                SourceOriginalSlot::MatrixDefault
            } else {
                SourceOriginalSlot::ReplicaDefault
            };
            capture(slot, default)?;
        }
    }
    if let Some(tooling) = state.get("tooling") {
        if !tooling.is_object() {
            return Err(IdentityReferenceError::Conflict);
        }
        if let Some(history) = tooling.get("codingAgents") {
            for (key, entry) in history
                .as_object()
                .ok_or(IdentityReferenceError::Conflict)?
            {
                capture(SourceOriginalSlot::HistoryKey(key.clone()), entry)?;
            }
        }
        if let Some(history) = tooling.get("sourceReferences") {
            for (index, entry) in history
                .as_array()
                .ok_or(IdentityReferenceError::Conflict)?
                .iter()
                .enumerate()
            {
                capture(SourceOriginalSlot::HistoryIndex(index), entry)?;
            }
        }
    }
    Ok(slots)
}

pub(crate) fn source_target_is_affected(
    target: &SourceSelectionTarget,
    source: &crate::config::settings::SourceRef,
    mappings: &[crate::config::settings::SourceIdentityMapping],
) -> Result<bool, crate::config::settings::IdentityReferenceError> {
    let patch = plan_identity_reference_patch(target.physical_revision.clone(), source, mappings)?;
    let original = [
        identity_reference_value(&target.physical_revision[0])?,
        identity_reference_value(&target.physical_revision[1])?,
    ];
    Ok(patch.after != original)
}

#[cfg(test)]
mod tests;

/// Partial cell edit. Only `Some` fields change.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePatch {
    /// Replaces `cell.command` (wire name `additionalArguments`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additional_arguments: Option<String>,
    /// Replaces the WHOLE env map; `Some(empty)` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Per-agent label; trimmed; `""` removes the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Profile part of an op outcome and of the queue result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileOutcome {
    pub letter: String,
    /// `None` only for a slot-level remove.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The written cell after add/update/clear, else `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<ProfileCellConfig>,
    /// The agent's own label after the op, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Normalize a user-supplied profile letter to `A`-`Z`.
pub fn profile_letter(raw: &str) -> Result<String, String> {
    normalize_profile_letter(raw)
        .ok_or_else(|| format!("profile letter '{raw}' must be one letter A-Z"))
}

/// Create the cell `agent_id:letter`; the slot is created only when missing.
pub fn add_profile(
    p: &mut CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
    patch: ProfilePatch,
) -> Result<ProfileOutcome, String> {
    if agent_cell(p, agent_id, letter).is_some() {
        return Err(format!(
            "profile '{agent_id}:{letter}' already exists; use 'coding-agent profile update'"
        ));
    }
    p.profile_slots
        .entry(letter.to_string())
        .or_insert_with(|| ProfileSlotConfig {
            label: String::new(),
        });
    let mut cell = empty_profile_cell();
    apply_cell_patch(&mut cell, &patch);
    p.profiles_by_agent
        .entry(agent_id.to_string())
        .or_default()
        .insert(letter.to_string(), cell);
    apply_label(p, agent_id, letter, patch.label.as_deref());
    Ok(current_outcome(p, agent_id, letter))
}

/// Patch the existing cell `agent_id:letter`. Fields not in the patch stay as they are.
pub fn update_profile(
    p: &mut CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
    patch: ProfilePatch,
) -> Result<ProfileOutcome, String> {
    let Some(cell) = p
        .profiles_by_agent
        .get_mut(agent_id)
        .and_then(|cells| cells.get_mut(letter))
    else {
        return Err(format!(
            "profile '{agent_id}:{letter}' does not exist; use 'coding-agent profile add'"
        ));
    };
    if patch == ProfilePatch::default() {
        return Err("profile update needs at least one change".to_string());
    }
    apply_cell_patch(cell, &patch);
    apply_label(p, agent_id, letter, patch.label.as_deref());
    Ok(current_outcome(p, agent_id, letter))
}

/// GUI "Clear in this agent": remove this agent's cell and label for `letter`. No in-use guard.
pub fn clear_profile(
    p: &mut CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
) -> Result<ProfileOutcome, String> {
    let cell = p
        .profiles_by_agent
        .get_mut(agent_id)
        .and_then(|cells| cells.remove(letter));
    let label = p
        .profile_labels_by_agent
        .get_mut(agent_id)
        .and_then(|labels| labels.remove(letter));
    if cell.is_none() && label.is_none() {
        return Err(format!(
            "profile '{agent_id}:{letter}' has nothing to clear"
        ));
    }
    Ok(ProfileOutcome {
        letter: letter.to_string(),
        agent_id: Some(agent_id.to_string()),
        cell: None,
        label: None,
    })
}

/// GUI "Delete Profile": remove the slot and `letter` from every agent's cells and labels.
/// Refused for `A` and while a live agent holds the letter. Never touches the defaults.
pub fn remove_profile_slot(
    p: &mut CodingAgentProfilesConfig,
    live_agent_ids: &[&str],
    letter: &str,
) -> Result<ProfileOutcome, String> {
    if letter == "A" {
        return Err("profile A cannot be deleted".to_string());
    }
    let exists = p.profile_slots.contains_key(letter)
        || p.profiles_by_agent.values().any(|c| c.contains_key(letter))
        || p.profile_labels_by_agent
            .values()
            .any(|l| l.contains_key(letter));
    if !exists {
        return Err(format!("profile '{letter}' does not exist"));
    }
    let holders = profile_slot_holders(p, live_agent_ids, letter);
    if !holders.is_empty() {
        return Err(format!(
            "profile '{letter}' is in use by coding agent(s): {}; run 'coding-agent profile \
             clear --id <id> --letter {letter}' for each, then retry",
            holders.join(", ")
        ));
    }
    p.profile_slots.remove(letter);
    for cells in p.profiles_by_agent.values_mut() {
        cells.remove(letter);
    }
    for labels in p.profile_labels_by_agent.values_mut() {
        labels.remove(letter);
    }
    Ok(ProfileOutcome {
        letter: letter.to_string(),
        agent_id: None,
        cell: None,
        label: None,
    })
}

/// Ids in `live_agent_ids` (in that order) that hold `letter`.
/// Mirror of `profileSlotHolders` in src/shared/profile-utils.ts; keep in sync.
pub fn profile_slot_holders(
    p: &CodingAgentProfilesConfig,
    live_agent_ids: &[&str],
    letter: &str,
) -> Vec<String> {
    live_agent_ids
        .iter()
        .filter(|id| {
            agent_cell(p, id, letter).is_some_and(cell_holds_data)
                || agent_label(p, id, letter).is_some_and(|l| !l.trim().is_empty())
        })
        .map(|id| (*id).to_string())
        .collect()
}

/// Mirror of `profileCellHoldsData` in src/shared/profile-utils.ts; keep in sync.
fn cell_holds_data(cell: &ProfileCellConfig) -> bool {
    cell.enabled
        || !cell.command.trim().is_empty()
        || !cell.env.is_empty()
        || !cell.notes.trim().is_empty()
}

/// Reload `cell` and `label` from the written settings (after validation or save).
pub fn refresh_profile_outcome(o: ProfileOutcome, written: &AppSettings) -> ProfileOutcome {
    match o.agent_id.as_deref() {
        Some(agent_id) => current_outcome(&written.coding_agent_profiles, agent_id, &o.letter),
        None => o,
    }
}

/// Read-only view of one agent's profiles for `profile list`. `None` when no agent in
/// `s.agents` has exactly this id.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "first non-test caller is the profile list CLI in #5794 P02"
    )
)]
pub fn agent_profiles_view(s: &AppSettings, agent_id: &str) -> Option<serde_json::Value> {
    if !s.agents.iter().any(|a| a.id == agent_id) {
        return None;
    }
    let p = &s.coding_agent_profiles;
    let mut letters: BTreeSet<&str> = p.profile_slots.keys().map(String::as_str).collect();
    letters.insert("A");
    if let Some(cells) = p.profiles_by_agent.get(agent_id) {
        letters.extend(cells.keys().map(String::as_str));
    }
    let profiles: Vec<serde_json::Value> = letters
        .into_iter()
        .filter(|letter| is_valid_profile_letter(letter))
        .map(|letter| {
            serde_json::json!({
                "letter": letter,
                "label": resolved_label(p, agent_id, letter),
                "inUse": !profile_slot_holders(p, &[agent_id], letter).is_empty(),
                "cell": agent_cell(p, agent_id, letter),
            })
        })
        .collect();
    Some(serde_json::json!({
        "agentId": agent_id,
        "defaultProfile": p.default_profile_by_agent.get(agent_id),
        "profiles": profiles,
    }))
}

/// Own trimmed label, else slot label, else `""` (same chain as `resolveProfileLabel`).
fn resolved_label(p: &CodingAgentProfilesConfig, agent_id: &str, letter: &str) -> String {
    let own = agent_label(p, agent_id, letter).map_or("", |l| l.trim());
    if !own.is_empty() {
        return own.to_string();
    }
    p.profile_slots
        .get(letter)
        .map_or("", |slot| slot.label.trim())
        .to_string()
}

fn agent_cell<'a>(
    p: &'a CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
) -> Option<&'a ProfileCellConfig> {
    p.profiles_by_agent.get(agent_id)?.get(letter)
}

fn agent_label<'a>(
    p: &'a CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
) -> Option<&'a String> {
    p.profile_labels_by_agent.get(agent_id)?.get(letter)
}

fn current_outcome(p: &CodingAgentProfilesConfig, agent_id: &str, letter: &str) -> ProfileOutcome {
    ProfileOutcome {
        letter: letter.to_string(),
        agent_id: Some(agent_id.to_string()),
        cell: agent_cell(p, agent_id, letter).cloned(),
        label: agent_label(p, agent_id, letter).cloned(),
    }
}

fn apply_cell_patch(cell: &mut ProfileCellConfig, patch: &ProfilePatch) {
    if let Some(arguments) = &patch.additional_arguments {
        cell.command.clone_from(arguments);
    }
    if let Some(env) = &patch.env {
        cell.env.clone_from(env);
    }
    if let Some(notes) = &patch.notes {
        cell.notes.clone_from(notes);
    }
    if let Some(enabled) = patch.enabled {
        cell.enabled = enabled;
    }
}

/// Store the trimmed label; a blank label removes the key.
fn apply_label(
    p: &mut CodingAgentProfilesConfig,
    agent_id: &str,
    letter: &str,
    label: Option<&str>,
) {
    let Some(label) = label.map(str::trim) else {
        return;
    };
    if label.is_empty() {
        if let Some(labels) = p.profile_labels_by_agent.get_mut(agent_id) {
            labels.remove(letter);
        }
    } else {
        p.profile_labels_by_agent
            .entry(agent_id.to_string())
            .or_default()
            .insert(letter.to_string(), label.to_string());
    }
}
