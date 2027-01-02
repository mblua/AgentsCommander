//! Applies UI edits to a physical agent file and persists them.
//! Owns `prepare_agent_file_edits` (row patches, profile sets and slots, then command
//! validation), the registered-instance save, the remembered source per menu, and the async
//! `persist_agent_file_edits` entry point.
//! Project personal catalogs are routed to the scoped catalog operation in `authority`; this
//! module writes only the registered file and `settings.json`.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::super::agent_schema::AgentFileSourcePreferences;
use super::super::super::agent_schema::{
    is_valid_profile_letter, ProfileCellConfig, ProfileSlotConfig,
};
use super::super::super::atomic_writer::write_value_atomic_labeled;
use super::super::super::field::SETTINGS_CAPTURE_LIMIT;
use super::super::super::owner::{
    OperationOutcome, SettingsOperationGuard, SettingsPublisher, SettingsState,
};
use super::super::super::schema::AppSettings;
use super::super::super::source::{
    source_bytes_revision, validate_configuration_identity_delta, SourceAvailability,
    SourceRevision,
};
use super::super::super::source_read::{list_active_sources, source_diagnostic, SourceReadContext};
use super::super::super::source_ref::{SourceKind, SourceRef, SourceScope};
use super::super::catalog::parse_catalog_schema2;
use super::super::command::validate_agent_commands;
use super::super::profile::{
    canonical_profile_source, normalized_profile_cells, physical_profile_rows,
    project_physical_profiles,
};
use super::super::registered_profile::{
    capture_registered_profile_gate, captured_registered_profile_object,
    recheck_registered_profile_gate,
};
use super::authority::{agent_file_checkpoint, read_agent_file_snapshot, CatalogDraft};
use super::{
    agent_file_decode, agent_file_read, AgentFileEdits, AgentFileProfileEdit, AgentFileRowAction,
    AgentFileRowEdit, AgentFileSaveOutcome, AgentFileSaveReply, AgentFileSourceMenu,
    SelectedAgentFileSnapshot,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

impl CatalogDraft for AgentFileEdits {
    fn apply_to(&self, before: &Value) -> Result<Value, String> {
        prepare_agent_file_edits(before, false, self)
    }
}

pub(crate) fn prepare_agent_file_edits(
    before: &Value,
    registered: bool,
    edits: &AgentFileEdits,
) -> Result<Value, String> {
    let mut incoming = project_physical_profiles(before, registered)?;
    let key = if registered { "id" } else { "key" };
    let rows = incoming
        .get_mut("agents")
        .and_then(Value::as_array_mut)
        .ok_or("invalidAgentsArray")?;
    apply_agent_row_edits(rows, key, registered, &edits.rows)?;
    let mut canonical = canonical_profile_source(before, &incoming, registered)?;
    let hashes = physical_profile_rows(&canonical, registered)?;
    let owner = if registered {
        canonical
            .get_mut("codingAgentProfiles")
            .and_then(Value::as_object_mut)
            .ok_or("invalidProfileContainer")?
    } else {
        canonical.as_object_mut().ok_or("invalidSource")?
    };
    apply_profile_set_edits(owner, &hashes, &edits.profile_sets)?;
    if let Some(slots) = &edits.profile_slots {
        apply_profile_slot_edits(owner, slots)?;
    }
    let (agents, profiles) = agent_file_decode(&canonical, registered)?;
    let (before_agents, _) = agent_file_decode(before, registered)?;
    validate_configuration_identity_delta(&before_agents, &agents)?;
    validate_agent_commands(&AppSettings {
        agents,
        coding_agent_profiles: profiles,
        ..AppSettings::default()
    })?;
    Ok(canonical)
}

fn apply_agent_row_edits(
    rows: &mut Vec<Value>,
    key: &str,
    registered: bool,
    row_edits: &[AgentFileRowEdit],
) -> Result<(), String> {
    let mut seen = HashSet::new();
    for edit in row_edits {
        if edit.entry_hint.is_empty() || !seen.insert(&edit.entry_hint) {
            return Err("duplicateOrInvalidRowEdit".into());
        }
        if !registered {
            crate::config::catalog_format::validate_catalog_key(&edit.entry_hint)?;
        }
        if edit.patch.contains_key("command") && edit.patch.contains_key("baseCommand") {
            return Err("ambiguousCommandEdit".into());
        }
        let index = rows
            .iter()
            .position(|row| row.get(key).and_then(Value::as_str) == Some(&edit.entry_hint));
        if matches!(edit.action, AgentFileRowAction::Delete) {
            if !edit.patch.is_empty() {
                return Err("deletePatchNotEmpty".into());
            }
            rows.remove(index.ok_or("unknownEntryHint")?);
            continue;
        }
        let mut row = index.map_or_else(
            || {
                let mut row = Map::new();
                row.insert(key.into(), Value::String(edit.entry_hint.clone()));
                Value::Object(row)
            },
            |i| rows[i].clone(),
        );
        let object = row.as_object_mut().ok_or("invalidAgentRow")?;
        for (field, value) in &edit.patch {
            apply_agent_row_field(object, field, value, registered)?;
        }
        if index.is_none() && !registered {
            let complete = serde_json::json!({"schemaVersion":2,"agents":[row.clone()]});
            parse_catalog_schema2(&serde_json::to_vec(&complete).map_err(|_| "invalidAgentRow")?)
                .map_err(|_| "incompleteNewCatalogRow")?;
        }
        if let Some(index) = index {
            rows[index] = row;
        } else {
            rows.push(row);
        }
    }
    Ok(())
}

fn apply_agent_row_field(
    object: &mut Map<String, Value>,
    field: &String,
    value: &Value,
    registered: bool,
) -> Result<(), String> {
    let common = [
        "label",
        "color",
        "command",
        "baseCommand",
        "envs",
        "instructionsFilename",
        "configSeed",
        "isolatedHome",
    ];
    let owned = common.contains(&field.as_str())
        || (registered
            && [
                "preflight",
                "preflightTimeoutSeconds",
                "contextRegex",
                "responseCloseHelpers",
                "backend",
                "order",
                "blockingMenus",
            ]
            .contains(&field.as_str()))
        || (!registered
            && [
                "description",
                "remove",
                "removable",
                "updateCommands",
                "autoUpdate",
                "idleBurst",
                "installCommands",
            ]
            .contains(&field.as_str()));
    if !owned {
        return Err("uneditablePatchKey".into());
    }
    if value.is_null() {
        if ![
            "preflight",
            "preflightTimeoutSeconds",
            "instructionsFilename",
            "configSeed",
            "contextRegex",
            "responseCloseHelpers",
            "order",
            "blockingMenus",
        ]
        .contains(&field.as_str())
        {
            return Err("requiredFieldRemoval".into());
        }
        object.remove(field);
    } else {
        if field == "order"
            && value
                .as_u64()
                .is_none_or(|order| order > u64::from(u32::MAX))
        {
            return Err("invalidAgentOrder".into());
        }
        if field == "command" || field == "baseCommand" {
            object.remove("command");
            object.remove("baseCommand");
        }
        object.insert(field.clone(), value.clone());
    }
    Ok(())
}

fn apply_profile_set_edits(
    owner: &mut Map<String, Value>,
    hashes: &BTreeMap<String, String>,
    profile_sets: &[AgentFileProfileEdit],
) -> Result<(), String> {
    let mut seen = HashSet::new();
    for edit in profile_sets {
        if !seen.insert(&edit.base_hash) {
            return Err("duplicateProfileEdit".into());
        }
        if !hashes.values().any(|hash| hash == &edit.base_hash) {
            return Err("unknownBaseHash".into());
        }
        if edit
            .labels
            .keys()
            .any(|letter| !is_valid_profile_letter(letter))
        {
            return Err("invalidProfileLetter".into());
        }
        let previous = owner
            .get("profilesByBaseHash")
            .and_then(|sets| sets.get(&edit.base_hash));
        let mut submitted = Map::new();
        for (letter, raw) in &edit.cells {
            if !is_valid_profile_letter(letter) {
                return Err("invalidProfileLetter".into());
            }
            let old = previous
                .and_then(|set| set.get(letter))
                .and_then(Value::as_object);
            submitted.insert(letter.clone(), submitted_profile_cell(raw, old)?);
        }
        let cells = normalized_profile_cells(Some(&Value::Object(submitted)))?;
        owner
            .get_mut("profilesByBaseHash")
            .and_then(Value::as_object_mut)
            .ok_or("invalidProfileContainer")?
            .insert(edit.base_hash.clone(), cells);
        owner
            .get_mut("profileLabelsByBaseHash")
            .and_then(Value::as_object_mut)
            .ok_or("invalidProfileContainer")?
            .insert(
                edit.base_hash.clone(),
                serde_json::to_value(&edit.labels).map_err(|_| "invalidProfileLabels")?,
            );
    }
    Ok(())
}

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the profile cell was just set to a JSON object"
)]
fn submitted_profile_cell(raw: &Value, old: Option<&Map<String, Value>>) -> Result<Value, String> {
    let cell: ProfileCellConfig =
        serde_json::from_value(raw.clone()).map_err(|_| "invalidProfileCells")?;
    let mut cell = serde_json::to_value(cell).map_err(|_| "invalidProfileCells")?;
    let known = [
        "enabled",
        "command",
        "additionalArguments",
        "env",
        "notes",
        "preflight",
        "preflightTimeoutSeconds",
        "id_hash",
        "id_hash_debug",
    ];
    for (field, value) in raw.as_object().ok_or("invalidProfileCells")? {
        if !known.contains(&field.as_str()) && old.and_then(|old| old.get(field)) != Some(value) {
            return Err("uneditableProfileKey".into());
        }
    }
    if let Some(old) = old {
        for (field, value) in old {
            if !known.contains(&field.as_str()) {
                cell.as_object_mut()
                    .unwrap()
                    .insert(field.clone(), value.clone());
            }
        }
    }
    Ok(cell)
}

fn apply_profile_slot_edits(
    owner: &mut Map<String, Value>,
    slots: &BTreeMap<String, ProfileSlotConfig>,
) -> Result<(), String> {
    if slots.keys().any(|letter| !is_valid_profile_letter(letter)) {
        return Err("invalidProfileLetter".into());
    }
    let mut replacement = Map::new();
    for (letter, slot) in slots {
        let mut raw = owner
            .get("profileSlots")
            .and_then(|slots| slots.get(letter))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        raw.insert("label".into(), Value::String(slot.label.clone()));
        replacement.insert(letter.clone(), Value::Object(raw));
    }
    owner.insert("profileSlots".into(), Value::Object(replacement));
    Ok(())
}

pub(crate) fn save_agent_file_locked(
    current: &AppSettings,
    guard: &mut SettingsOperationGuard<'_>,
    source: &SourceRef,
    expected: &SourceRevision,
    context_revision: &str,
    edits: &AgentFileEdits,
) -> Result<SelectedAgentFileSnapshot, String> {
    let context = SourceReadContext::from_settings(current, guard.settings_path())
        .map_err(|_| "sourceContextUnavailable")?;
    if context.revision != context_revision {
        return Err("staleSourceContext".into());
    }
    let snapshot = read_agent_file_snapshot(&context, source)?;
    if &snapshot.revision != expected {
        return Err("staleSourceRevision".into());
    }
    if !snapshot.capabilities.editable_save {
        return Err("sourceReadOnlyOrUnavailable".into());
    }
    let registered = source.kind == SourceKind::RegisteredInstance;
    if registered
        && (current.local_overlay_state.owns_top_level("agents")
            || current
                .local_overlay_state
                .owns_top_level("codingAgentProfiles"))
    {
        return Err("overlayOwnedGroups".into());
    }
    let path = context
        .locator(source)
        .map_err(|_| "sourceContextUnavailable")?;
    let bytes = agent_file_read(&path)?;
    if &source_bytes_revision(&bytes) != expected {
        return Err("staleSourceRevision".into());
    }
    let before = crate::config::catalog_format::parse_strict_json(&bytes)?;
    let candidate = prepare_agent_file_edits(&before, registered, edits)?;
    if serde_json::to_vec_pretty(&candidate)
        .map_err(|_| "invalidSource")?
        .len()
        > SETTINGS_CAPTURE_LIMIT
    {
        return Err("sourceTooLarge".into());
    }
    if registered {
        guard.verify_agent_file_context(context_revision)?;
        if &source_bytes_revision(&agent_file_read(&path)?) != expected {
            return Err("staleSourceRevision".into());
        }
        guard.publish(SettingsPublisher::AgentsSave, |_| {
            write_value_atomic_labeled(&candidate, &path, &path)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })?;
    } else {
        return Err("catalogRequiresScopedOperation".into());
    }
    let snapshot = read_agent_file_snapshot(&context, source)?;
    if snapshot.availability != SourceAvailability::Available {
        return Err("sourcePostPublicationUnavailable".into());
    }
    Ok(snapshot)
}

pub(crate) fn remember_agent_file_locked(
    current: &AppSettings,
    guard: &mut SettingsOperationGuard<'_>,
    menu: AgentFileSourceMenu,
    source: &SourceRef,
) -> Result<AgentFileSourcePreferences, String> {
    let context = SourceReadContext::from_settings(current, guard.settings_path())
        .map_err(|_| "sourceContextUnavailable")?;
    if !list_active_sources(&context).contains(source) {
        return Err("sourceAbsentOrForged".into());
    }
    let receipt = capture_registered_profile_gate(guard.settings_path())?;
    let mut raw = captured_registered_profile_object(&receipt, guard.settings_path())?
        .ok_or("sourceContextUnavailable")?;
    let bytes = receipt
        .iter()
        .find(|(path, _)| path == guard.settings_path())
        .and_then(|(_, bytes)| bytes.as_ref())
        .ok_or("sourceContextUnavailable")?;
    if agent_file_read(guard.settings_path())? != *bytes {
        return Err("staleSettingsRevision".into());
    }
    let mut preferences: AgentFileSourcePreferences = raw
        .get("agentFileSourceByMenu")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| "invalidSourcePreferences")?
        .unwrap_or_default();
    match menu {
        AgentFileSourceMenu::Settings => preferences.settings = Some(source.clone()),
        AgentFileSourceMenu::Picker => preferences.picker = Some(source.clone()),
    }
    raw.insert(
        "agentFileSourceByMenu".into(),
        serde_json::to_value(&preferences).map_err(|_| "invalidSourcePreferences")?,
    );
    let raw = Value::Object(raw);
    if serde_json::to_vec_pretty(&raw)
        .map_err(|_| "invalidSourcePreferences")?
        .len()
        > SETTINGS_CAPTURE_LIMIT
    {
        return Err("sourceTooLarge".into());
    }
    guard.verify_agent_file_context(&context.revision)?;
    if !list_active_sources(&context).contains(source) {
        return Err("sourceAbsentOrForged".into());
    }
    recheck_registered_profile_gate(&receipt)?;
    if agent_file_read(guard.settings_path())? != *bytes {
        return Err("staleSettingsRevision".into());
    }
    guard.publish(SettingsPublisher::SettingsSave, |path| {
        write_value_atomic_labeled(&raw, path, path)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })?;
    agent_file_checkpoint("preference_published", guard.settings_path());
    Ok(preferences)
}

pub(crate) async fn persist_agent_file_edits(
    owner: &SettingsState,
    source: SourceRef,
    expected: SourceRevision,
    context_revision: String,
    edits: AgentFileEdits,
) -> Result<AgentFileSaveReply, String> {
    let owner = Arc::clone(owner);
    tokio::task::spawn_blocking(move || {
        if source.kind == SourceKind::CatalogPersonal && source.scope == SourceScope::Project {
            return owner.save_catalog_source_blocking(source, expected, context_revision, edits);
        }
        let mut selected_context = None;
        let report = owner
            .with_operation_blocking("save_agent_file_source", |current, guard| {
                selected_context =
                    SourceReadContext::from_settings(current, guard.settings_path()).ok();
                save_agent_file_locked(
                    current,
                    guard,
                    &source,
                    &expected,
                    &context_revision,
                    &edits,
                )
            })
            .map_err(|_| "settingsOwnerUnavailable")?;
        let snapshot = match report.value {
            Some(snapshot) => Some(snapshot),
            None => selected_context
                .as_ref()
                .and_then(|context| read_agent_file_snapshot(context, &source).ok()),
        };
        let outcome = match report.outcome {
            OperationOutcome::Committed => AgentFileSaveOutcome::Committed,
            OperationOutcome::Rejected => AgentFileSaveOutcome::Rejected,
            OperationOutcome::PartialOrUnknown => AgentFileSaveOutcome::PartialOrUnknown,
        };
        let diagnostics = report
            .error
            .map(|reason| {
                let code = [
                    "staleSourceRevision",
                    "staleSourceContext",
                    "sourceProfileConflict",
                    "overlayOwnedGroups",
                    "catalogLockTimeout",
                    "sourceReadOnlyOrUnavailable",
                    "uneditablePatchKey",
                    "unknownBaseHash",
                ]
                .into_iter()
                .find(|code| reason.contains(code))
                .unwrap_or("sourceSaveFailed");
                let mut diagnostic = source_diagnostic(code);
                if code == "sourceProfileConflict" {
                    diagnostic.entry_hint = Some(reason);
                }
                vec![diagnostic]
            })
            .unwrap_or_default();
        Ok(AgentFileSaveReply {
            outcome,
            snapshot,
            effective_settings: owner.blocking_current_snapshot().ok(),
            diagnostics,
        })
    })
    .await
    .map_err(|_| "sourceWorkerFailed")?
}
