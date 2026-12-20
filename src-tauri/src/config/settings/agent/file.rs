//! Snapshot model of one physical agent file (registered instance or catalog) for the UI.
//! Owns the wire types such as `SelectedAgentFileSnapshot`, `AgentFileEdits` and
//! `AgentFileSaveReply`, the decode of a captured file into rows and profile sets, and the
//! per-menu source choice in `agent_file_sources_reply`.
//! Catalog schema, validation and physical catalog decoding also live here.
//! Owner-locked reads and catalog saves live in `authority`; edit preparation and the
//! registered save live in `edit`.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

mod authority;
mod edit;

#[cfg(test)]
use super::super::list_active_sources;
use super::super::{
    decode_registered_raw, refresh_agent_id_hashes, refresh_pair_id_hashes, source_bytes_revision,
    source_diagnostic, validate_agent_command_text, validate_config_seed_dest, validate_env_rows,
    AppSettings, CodingAgentEnv, CodingAgentProfilesConfig, ConfigSeedConfig, ProfileCellConfig,
    SourceAvailability, SourceCapabilities, SourceDiagnostic, SourceKind, SourceReadContext,
    SourceRef, SourceRevision, SourceScope, SourceSelectionTicket, SETTINGS_CAPTURE_LIMIT,
};
use super::profile::PhysicalProfileSets;
use super::{
    collect_registered_profile_gate, duplicate_profile_document, is_valid_profile_letter,
    physical_profile_sets, profile_container, project_physical_profiles, validate_agent_commands,
    AgentBackendConfig, AgentConfig, ProfileSlotConfig, RegisteredProfileCapture,
};
use crate::config::agent_command::is_safe_instructions_filename;
use crate::config::catalog_format::{
    parse_strict_json, validate_catalog_key, validate_update_command_string,
};
#[cfg(test)]
pub(crate) use authority::AGENT_FILE_CHECKPOINT;
pub(crate) use authority::{
    agent_file_checkpoint, observe_agent_file, AgentFileReadReply, AgentFileReadRequest,
    BoundedSourceObservation, CatalogSourceOperationGuard,
};
#[cfg(test)]
pub(crate) use edit::save_agent_file_locked;
pub(crate) use edit::{
    persist_agent_file_edits, prepare_agent_file_edits, remember_agent_file_locked,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::Path;

// E2432 P02: finite physical-file APIs. These do not activate the broad source protocol.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentFileSourcePreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SourceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker: Option<SourceRef>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentFileSourceMenu {
    Settings,
    Picker,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentFileSourceFormat {
    Registered,
    CatalogSchema1,
    CatalogSchema2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentFileRowKind {
    Registered,
    CatalogComplete,
    CatalogPatch,
    Remove,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileRow {
    pub entry_hint: String,
    pub kind: AgentFileRowKind,
    pub raw: Value,
    pub base_hash: Option<String>,
    pub launchable: bool,
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedAgentFileSnapshot {
    pub source: SourceRef,
    pub revision: SourceRevision,
    pub context_revision: String,
    pub format: AgentFileSourceFormat,
    pub availability: SourceAvailability,
    pub capabilities: SourceCapabilities,
    pub rows: Vec<AgentFileRow>,
    // Raw cells retain extensions that typed runtime consumers do not understand.
    pub profiles_by_base_hash: BTreeMap<String, Value>,
    pub profile_labels_by_base_hash: BTreeMap<String, Value>,
    pub profile_slots: BTreeMap<String, ProfileSlotConfig>,
    pub diagnostics: Vec<SourceDiagnostic>,
    pub tickets: BTreeMap<String, BTreeMap<String, SourceSelectionTicket>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileSourceOption {
    pub source: SourceRef,
    pub revision: SourceRevision,
    pub context_revision: String,
    pub format: AgentFileSourceFormat,
    pub availability: SourceAvailability,
    pub capabilities: SourceCapabilities,
    pub diagnostics: Vec<SourceDiagnostic>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileSources {
    pub sources: Vec<AgentFileSourceOption>,
    pub last_selected: AgentFileSourcePreferences,
    pub active_source_by_menu: AgentFileSourcePreferences,
    pub menu_diagnostics: BTreeMap<String, Vec<SourceDiagnostic>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentFileRowEdit {
    pub entry_hint: String,
    pub action: AgentFileRowAction,
    pub patch: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentFileRowAction {
    Upsert,
    Delete,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentFileProfileEdit {
    pub base_hash: String,
    pub cells: BTreeMap<String, Value>,
    pub labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentFileEdits {
    pub rows: Vec<AgentFileRowEdit>,
    pub profile_sets: Vec<AgentFileProfileEdit>,
    pub profile_slots: Option<BTreeMap<String, ProfileSlotConfig>>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AgentFileSaveOutcome {
    Committed,
    Rejected,
    PartialOrUnknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileSaveReply {
    pub outcome: AgentFileSaveOutcome,
    pub snapshot: Option<SelectedAgentFileSnapshot>,
    pub effective_settings: Option<AppSettings>,
    pub diagnostics: Vec<SourceDiagnostic>,
}

pub(crate) fn agent_file_read(path: &Path) -> Result<Vec<u8>, String> {
    crate::path_identity::read_bounded_regular(path, SETTINGS_CAPTURE_LIMIT).map(|(bytes, _)| bytes)
}

pub(crate) fn agent_file_decode(
    value: &Value,
    registered: bool,
) -> Result<(Vec<AgentConfig>, CodingAgentProfilesConfig), String> {
    if registered {
        decode_registered_raw(value).map_err(|_| "invalidRegisteredSource".to_owned())
    } else {
        let (agents, profiles) = decode_physical_catalog(value)?;
        let agents = agents
            .into_iter()
            .map(|agent| AgentConfig {
                id: agent.id,
                id_hash: agent.id_hash,
                id_hash_debug: agent.id_hash_debug,
                label: agent.label,
                command: agent.command,
                color: agent.color,
                envs: agent.envs,
                isolated_home: agent.isolated_home,
                instructions_filename: agent.instructions_filename,
                config_seed: agent.config_seed,
                preflight: None,
                preflight_timeout_seconds: None,
                context_regex: None,
                blocking_menus: None,
                order: None,
                backend: AgentBackendConfig::default(),
            })
            .collect();
        Ok((agents, profiles))
    }
}

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "both values are JSON objects built or validated in this function"
)]
pub(crate) fn agent_file_projection(
    snapshot: &SelectedAgentFileSnapshot,
) -> Result<AppSettings, String> {
    if snapshot.availability != SourceAvailability::Available {
        return Err("sourceUnavailable".into());
    }
    let registered = snapshot.source.kind == SourceKind::RegisteredInstance;
    let mut value = serde_json::json!({
        "agents": snapshot.rows.iter().map(|row| row.raw.clone()).collect::<Vec<_>>()
    });
    let profiles = serde_json::json!({
        "profileBindingVersion": 1,
        "profilesByBaseHash": snapshot.profiles_by_base_hash,
        "profileLabelsByBaseHash": snapshot.profile_labels_by_base_hash,
        "profileSlots": snapshot.profile_slots
    });
    if registered {
        value["codingAgentProfiles"] = profiles;
    } else {
        value["schemaVersion"] = serde_json::json!(match snapshot.format {
            AgentFileSourceFormat::CatalogSchema2 => 2,
            _ => 1,
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(profiles.as_object().unwrap().clone());
    }
    let (agents, profiles) = agent_file_decode(&value, registered)?;
    Ok(AppSettings {
        agents,
        coding_agent_profiles: profiles,
        ..AppSettings::default()
    })
}

pub(crate) fn read_agent_file_snapshot(
    context: &SourceReadContext,
    source: &SourceRef,
) -> Result<SelectedAgentFileSnapshot, String> {
    let path = context
        .locator(source)
        .map_err(|_| "sourceContextUnavailable")?;
    let observation = observe_agent_file(&path);
    let validation = (source.kind == SourceKind::RegisteredInstance)
        .then(|| collect_registered_profile_gate(&context.settings_path));
    snapshot_from_captured_source(context, source, &observation, validation.as_ref())
}

pub(crate) fn snapshot_from_captured_source(
    context: &SourceReadContext,
    source: &SourceRef,
    observation: &BoundedSourceObservation,
    registered_validation: Option<&RegisteredProfileCapture>,
) -> Result<SelectedAgentFileSnapshot, String> {
    let path = context
        .locator(source)
        .map_err(|_| "sourceContextUnavailable")?;
    let registered = source.kind == SourceKind::RegisteredInstance;
    let mut snapshot = SelectedAgentFileSnapshot {
        source: source.clone(),
        revision: SourceRevision::Absent {},
        context_revision: context.revision.clone(),
        format: if registered {
            AgentFileSourceFormat::Registered
        } else {
            AgentFileSourceFormat::CatalogSchema1
        },
        availability: SourceAvailability::Absent,
        capabilities: SourceCapabilities::default(),
        rows: Vec::new(),
        profiles_by_base_hash: BTreeMap::new(),
        profile_labels_by_base_hash: BTreeMap::new(),
        profile_slots: BTreeMap::new(),
        diagnostics: Vec::new(),
        tickets: BTreeMap::new(),
    };
    if matches!(observation, BoundedSourceObservation::Absent) {
        snapshot.diagnostics.push(source_diagnostic("sourceAbsent"));
        return Ok(snapshot);
    }
    let decoded = decode_agent_file_snapshot(
        &mut snapshot,
        source,
        observation,
        registered_validation,
        &path,
        registered,
    );
    if let Err(reason) = decoded {
        invalidate_agent_file_snapshot(&mut snapshot, reason);
    }
    Ok(snapshot)
}

fn decode_agent_file_snapshot(
    snapshot: &mut SelectedAgentFileSnapshot,
    source: &SourceRef,
    observation: &BoundedSourceObservation,
    registered_validation: Option<&RegisteredProfileCapture>,
    path: &Path,
    registered: bool,
) -> Result<(), String> {
    let bytes = observation.bytes().ok_or("sourceReadFailed")?;
    snapshot.revision = source_bytes_revision(bytes);
    if let Some(reason) = duplicate_profile_document(bytes, path) {
        return Err(reason);
    }
    let value = parse_strict_json(bytes)?;
    let sets = physical_profile_sets(&value, registered)?;
    let (agents, profiles) = agent_file_decode(&value, registered)?;
    let projection = AppSettings {
        agents,
        coding_agent_profiles: profiles,
        ..AppSettings::default()
    };
    validate_agent_commands(&projection)?;
    if registered
        && let Some(reason) =
            registered_validation.and_then(RegisteredProfileCapture::ordinary_error)
    {
        return Err(reason);
    }
    let owner = profile_container(&value, registered)
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    snapshot.profile_slots = owner
        .get("profileSlots")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| "invalidProfileSlots")?
        .unwrap_or_default();
    if snapshot
        .profile_slots
        .keys()
        .any(|letter| !is_valid_profile_letter(letter))
    {
        return Err("invalidProfileLetter".into());
    }
    if !registered && value.get("schemaVersion").and_then(Value::as_u64) == Some(2) {
        snapshot.format = AgentFileSourceFormat::CatalogSchema2;
    }
    let editable = (registered
        || (source.scope == SourceScope::Project && source.kind == SourceKind::CatalogPersonal))
        && value.get("managed").is_none();
    snapshot.capabilities = SourceCapabilities {
        available_read: true,
        editable_save: editable,
        ..SourceCapabilities::default()
    };
    push_agent_file_rows(snapshot, &value, &sets, registered, editable)?;
    snapshot.profiles_by_base_hash = sets.cells.into_iter().collect();
    snapshot.profile_labels_by_base_hash = sets.labels.into_iter().collect();
    snapshot.availability = SourceAvailability::Available;
    Ok(())
}

fn push_agent_file_rows(
    snapshot: &mut SelectedAgentFileSnapshot,
    value: &Value,
    sets: &PhysicalProfileSets,
    registered: bool,
    editable: bool,
) -> Result<(), String> {
    for raw in value
        .get("agents")
        .and_then(Value::as_array)
        .ok_or("invalidAgentsArray")?
    {
        let hint = raw
            .get(if registered { "id" } else { "key" })
            .and_then(Value::as_str)
            .ok_or("invalidAgentKey")?
            .to_owned();
        let hash = sets.rows.get(&hint).cloned();
        let remove = raw.get("remove") == Some(&Value::Bool(true));
        let kind = if registered {
            AgentFileRowKind::Registered
        } else if remove {
            AgentFileRowKind::Remove
        } else if matches!(snapshot.format, AgentFileSourceFormat::CatalogSchema2) {
            AgentFileRowKind::CatalogComplete
        } else {
            AgentFileRowKind::CatalogPatch
        };
        if hash.is_none() {
            let mut diagnostic = source_diagnostic(if remove {
                "removedRow"
            } else {
                "incompleteRow"
            });
            diagnostic.entry_hint = Some(hint.clone());
            snapshot.diagnostics.push(diagnostic);
        }
        snapshot.rows.push(AgentFileRow {
            entry_hint: hint,
            kind,
            raw: raw.clone(),
            launchable: hash.is_some(),
            base_hash: hash,
            editable,
        });
    }
    Ok(())
}

fn invalidate_agent_file_snapshot(snapshot: &mut SelectedAgentFileSnapshot, reason: String) {
    snapshot.availability = SourceAvailability::Invalid;
    snapshot.capabilities = SourceCapabilities::default();
    snapshot.rows.clear();
    snapshot.profiles_by_base_hash.clear();
    snapshot.profile_labels_by_base_hash.clear();
    snapshot.profile_slots.clear();
    let code = [
        "sourceProfileConflict",
        "invalidLegacyProfileOrphans",
        "duplicateJsonMember",
    ]
    .into_iter()
    .find(|code| reason.contains(code))
    .unwrap_or("invalidSource");
    let mut diagnostic = source_diagnostic(code);
    if code == "sourceProfileConflict" {
        diagnostic.entry_hint = Some(reason);
    }
    snapshot.diagnostics.push(diagnostic);
}

#[cfg(test)]
pub(crate) fn list_agent_files(
    current: &AppSettings,
    path: &Path,
) -> Result<AgentFileSources, String> {
    let context =
        SourceReadContext::from_settings(current, path).map_err(|_| "sourceContextUnavailable")?;
    let sources = list_active_sources(&context)
        .iter()
        .map(|source| {
            let snapshot = read_agent_file_snapshot(&context, source)?;
            Ok(AgentFileSourceOption {
                source: snapshot.source,
                revision: snapshot.revision,
                context_revision: snapshot.context_revision,
                format: snapshot.format,
                availability: snapshot.availability,
                capabilities: snapshot.capabilities,
                diagnostics: snapshot.diagnostics,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    agent_file_sources_reply(
        sources,
        current
            .agent_file_source_by_menu
            .clone()
            .unwrap_or_default(),
    )
}

pub(crate) fn agent_file_sources_reply(
    mut sources: Vec<AgentFileSourceOption>,
    last_selected: AgentFileSourcePreferences,
) -> Result<AgentFileSources, String> {
    sources.sort_by_key(|option| {
        (
            match option.source.kind {
                SourceKind::RegisteredInstance => 0,
                SourceKind::CatalogBase => 1,
                SourceKind::CatalogProject => 2,
                SourceKind::CatalogPersonal => 3,
            },
            option.source.context_root.clone(),
        )
    });
    let mut active = AgentFileSourcePreferences::default();
    let mut diagnostics = BTreeMap::new();
    for (menu, remembered, selected) in [
        ("settings", &last_selected.settings, &mut active.settings),
        ("picker", &last_selected.picker, &mut active.picker),
    ] {
        if let Some(remembered) = remembered {
            if let Some(snapshot) = sources
                .iter()
                .find(|snapshot| &snapshot.source == remembered)
            {
                *selected = Some(remembered.clone());
                if snapshot.availability != SourceAvailability::Available {
                    diagnostics.insert(menu.to_owned(), snapshot.diagnostics.clone());
                }
            } else {
                diagnostics.insert(
                    menu.to_owned(),
                    vec![source_diagnostic("rememberedSourceUnavailable")],
                );
            }
        } else {
            *selected = sources
                .iter()
                .find(|s| {
                    s.source.kind == SourceKind::RegisteredInstance
                        && s.availability == SourceAvailability::Available
                })
                .or_else(|| {
                    sources
                        .iter()
                        .find(|s| s.availability == SourceAvailability::Available)
                })
                .map(|s| s.source.clone());
        }
    }
    Ok(AgentFileSources {
        sources,
        last_selected,
        active_source_by_menu: active,
        menu_diagnostics: diagnostics,
    })
}

// Only the ordinary optional field is lenient; captured raw authority stays strict.
pub(crate) fn deserialize_agent_file_source_preferences<'de, D>(
    deserializer: D,
) -> Result<Option<AgentFileSourcePreferences>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|value| serde_json::from_value(value).ok()))
}

pub(crate) fn default_true() -> bool {
    true
}

/// Optional per-agent idle-burst filter tuning. A present object on the
/// effective catalog entry activates the filter for mapped sessions; absent or
/// `null` leaves it off. Every subfield is optional: an absent one takes the
/// default declared in `session/profile.rs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IdleBurstConfig {
    /// Byte total (printable or not) that confirms a pending output burst.
    /// `0` disables the filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    /// Longest gap a pending burst may span before it is discarded as a short
    /// burst. `0` disables the filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_secs: Option<f64>,
    /// Silence age a chunk must find before it may open a burst candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_silence_secs: Option<f64>,
}

/// Optional per-OS install command for a coding agent. Every value is
/// ONE complete shell command string, never argv tokens. `default` applies to
/// any platform without its own key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstallCommands {
    pub default: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<String>,
}

/// One catalog entry: a built-in (or user-added) coding agent the user can pick
/// from. Maps cleanly onto `Omit<AgentConfig,"id">` plus `{key, description,
/// removable}` on the frontend. `removable`, `envs`, and `isolated_home` are
/// serde-guaranteed present (the frontend types them as required);
/// `instructions_filename` and `config_seed` are optional.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodingAgentDefinition {
    /// Stable identity within the catalog. Must match `^[a-z0-9-]+$` and be
    /// unique; it doubles as a testid/JSON-key/CSS token on the frontend and (in
    /// the Full phase) a directory name.
    pub key: String,
    pub label: String,
    pub description: String,
    pub color: String,
    #[serde(rename = "baseCommand")]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_filename: Option<String>,
    #[serde(default)]
    pub envs: Vec<CodingAgentEnv>,
    #[serde(default)]
    pub isolated_home: bool,
    /// Optional per-agent config-folder seed. Passthrough/authoring data in
    /// Phase 1: the embedded default ships it UNSET, so no agent seeds a folder
    /// and spawn behavior is byte-unchanged. Phase 2 wires it to the config-seed tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_seed: Option<ConfigSeedConfig>,
    /// May the user delete this built-in from the catalog? Ships `true` for all
    /// built-ins; defaults `true` so a hand-authored entry omitting it stays
    /// deletable.
    #[serde(default = "default_true")]
    pub removable: bool,
    /// Per-agent update-command sequence seeded by AC: an ORDERED
    /// array of COMPLETE command strings, each executed sequentially
    /// (updateCommands[0], then [1], ...) to install a new agent version, e.g.
    /// `["claude --update"]` or `["claude --update", "npm i -g @scope/cli"]`.
    /// NOT argv tokens: each element is one full shell command passed as-is,
    /// in array order. If a vendor changes its update command, updates stop
    /// working until a new release or the user edits the seeded file. Empty =
    /// no update command (agent cannot auto-update). Consumed by the
    /// follow-up update-check feature only.
    #[serde(default)]
    pub update_commands: Vec<String>,
    /// Stable catalog default for auto-update. Newly registered agents
    /// default to false ("No"). The per-user choice lives in
    /// `AppSettings.agent_auto_update_by_command`, keyed by command. Inert: the
    /// runtime reads only the settings map.
    #[serde(default)]
    pub auto_update: bool,
    /// Optional idle-burst filter for this agent's sessions. Declared
    /// after the older fields on purpose: field order is serialization
    /// order, and the managed revision hash is taken over this serialization.
    /// `install_commands` now follows it for the same reason, so a new
    /// field never reorders the bytes of an existing one. NOT part of the
    /// `settings.agents[]` snapshot: it is resolved from the effective catalog
    /// at every spawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_burst: Option<IdleBurstConfig>,
    /// Optional per-OS install command. One COMPLETE shell command string
    /// per platform key; `default` is required when the object is present. Declared
    /// LAST for the same reason as `idle_burst`: field order is serialization order
    /// and the managed revision hash is taken over this serialization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_commands: Option<InstallCommands>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CodingAgentDefinitionWire {
    pub key: String,
    pub label: String,
    pub description: String,
    pub color: String,
    #[serde(
        default,
        deserialize_with = "crate::config::settings::deserialize_present_command"
    )]
    pub command: Option<String>,
    #[serde(
        default,
        rename = "baseCommand",
        deserialize_with = "crate::config::settings::deserialize_present_command"
    )]
    pub canonical_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_filename: Option<String>,
    #[serde(default)]
    pub envs: Vec<CodingAgentEnv>,
    #[serde(default)]
    pub isolated_home: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_seed: Option<ConfigSeedConfig>,
    #[serde(default = "default_true")]
    pub removable: bool,
    #[serde(default)]
    pub update_commands: Vec<String>,
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_burst: Option<IdleBurstConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_commands: Option<InstallCommands>,
}

impl<'de> Deserialize<'de> for CodingAgentDefinition {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = CodingAgentDefinitionWire::deserialize(deserializer)?;
        let command = crate::config::settings::select_configuration_command(
            wire.canonical_command.as_deref(),
            wire.command.as_deref(),
        )
        .ok_or_else(|| <D::Error as serde::de::Error>::missing_field("baseCommand"))?
        .to_owned();
        Ok(Self {
            key: wire.key,
            label: wire.label,
            description: wire.description,
            color: wire.color,
            command,
            instructions_filename: wire.instructions_filename,
            envs: wire.envs,
            isolated_home: wire.isolated_home,
            config_seed: wire.config_seed,
            removable: wire.removable,
            update_commands: wire.update_commands,
            auto_update: wire.auto_update,
            idle_burst: wire.idle_burst,
            install_commands: wire.install_commands,
        })
    }
}

/// An independent schema2 candidate, never a schema1 patch/composition.
/// Existing readers, seeders and writers continue to use `CodingAgentCatalog`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodingAgentCatalogSchema2 {
    pub schema_version: u32,
    pub agents: Vec<CodingAgentDefinition>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub coding_agent_profiles:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, ProfileCellConfig>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub profile_labels:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdentityCatalogError {
    #[error("independentFormatRequired")]
    IndependentFormatRequired,
    #[error("invalid independent catalog: {0}")]
    InvalidFormat(String),
}

/// Pure, duplicate-key-aware schema2 decoder. It supplies only the model's own
/// serde defaults and never reads a second source, adapts schema1 or writes IO.
pub fn parse_catalog_schema2(
    bytes: &[u8],
) -> Result<CodingAgentCatalogSchema2, IdentityCatalogError> {
    let value = parse_strict_json(bytes).map_err(IdentityCatalogError::InvalidFormat)?;
    match value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
    {
        Some(2) => {}
        Some(1) => return Err(IdentityCatalogError::IndependentFormatRequired),
        _ => {
            return Err(IdentityCatalogError::InvalidFormat(
                "schemaVersion must be 2".into(),
            ));
        }
    }
    let projected = if value.get("profileBindingVersion").is_some() {
        crate::config::settings::project_physical_profiles(&value, false)
            .map_err(IdentityCatalogError::InvalidFormat)?
    } else {
        crate::config::settings::physical_profile_sets(&value, false)
            .map_err(IdentityCatalogError::InvalidFormat)?;
        let mut legacy = value;
        let keys: HashSet<String> = legacy
            .get("agents")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| {
                row.get("key")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        for field in ["codingAgentProfiles", "profileLabels"] {
            if let Some(map) = legacy
                .get_mut(field)
                .and_then(serde_json::Value::as_object_mut)
            {
                map.retain(|key, _| keys.contains(key));
            }
        }
        legacy
    };
    let mut catalog: CodingAgentCatalogSchema2 = serde_json::from_value(projected)
        .map_err(|error| IdentityCatalogError::InvalidFormat(error.to_string()))?;
    populate_catalog_profile_hashes(&mut catalog);
    let mut keys = HashSet::new();
    for agent in &catalog.agents {
        if agent.command.trim().is_empty() {
            return Err(IdentityCatalogError::InvalidFormat(format!(
                "catalog key '{}' requires an explicit nonempty command",
                agent.key
            )));
        }
        validate_definition(agent).map_err(IdentityCatalogError::InvalidFormat)?;
        if !keys.insert(agent.key.as_str()) {
            return Err(IdentityCatalogError::InvalidFormat(format!(
                "duplicate catalog key '{}'",
                agent.key
            )));
        }
    }
    for (key, letters) in catalog
        .coding_agent_profiles
        .iter()
        .map(|(key, cells)| (key, cells.keys().collect::<Vec<_>>()))
        .chain(
            catalog
                .profile_labels
                .iter()
                .map(|(key, labels)| (key, labels.keys().collect::<Vec<_>>())),
        )
    {
        if !keys.contains(key.as_str()) {
            return Err(IdentityCatalogError::InvalidFormat(format!(
                "profile map references unknown catalog key '{key}'"
            )));
        }
        if letters
            .iter()
            .any(|letter| letter.len() != 1 || !letter.as_bytes()[0].is_ascii_uppercase())
        {
            return Err(IdentityCatalogError::InvalidFormat(format!(
                "profile letters for '{key}' must be A through Z"
            )));
        }
    }
    Ok(catalog)
}

/// Catalog keys become transient IDs; physical definitions remain untouched.
pub(crate) fn decode_physical_catalog(
    value: &Value,
) -> Result<(Vec<AgentConfig>, CodingAgentProfilesConfig), String> {
    if !matches!(
        value.get("schemaVersion").and_then(Value::as_u64),
        Some(1 | 2)
    ) {
        return Err("unsupportedCatalogSchema".into());
    }
    if value.get("schemaVersion").and_then(Value::as_u64) == Some(2) {
        parse_catalog_schema2(&serde_json::to_vec(value).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    let sets = physical_profile_sets(value, false)?;
    let projected = project_physical_profiles(value, false)?;
    let mut agents = Vec::new();
    for raw in value
        .get("agents")
        .and_then(Value::as_array)
        .ok_or("invalidAgentsArray")?
    {
        let key = raw
            .get("key")
            .and_then(Value::as_str)
            .ok_or("invalidAgentKey")?;
        if !sets.rows.contains_key(key) {
            continue;
        }
        validate_catalog_key(key)?;
        let mut row = raw.as_object().cloned().ok_or("invalidAgentRow")?;
        row.insert("id".into(), Value::String(key.to_owned()));
        row.entry("label".to_owned())
            .or_insert_with(|| Value::String(String::new()));
        row.entry("color".to_owned())
            .or_insert_with(|| Value::String(String::new()));
        agents.push(serde_json::from_value(Value::Object(row)).map_err(|e| e.to_string())?);
    }
    let profiles = serde_json::json!({
        "profilesByAgent":projected.get("codingAgentProfiles"),
        "profileLabelsByAgent":projected.get("profileLabels"),
        "profileSlots":value.get("profileSlots").cloned().unwrap_or_else(|| serde_json::json!({}))
    });
    let mut profiles = serde_json::from_value(profiles).map_err(|e| e.to_string())?;
    refresh_agent_id_hashes(&mut agents);
    refresh_pair_id_hashes(&agents, &mut profiles);
    Ok((agents, profiles))
}

fn populate_catalog_profile_hashes(catalog: &mut CodingAgentCatalogSchema2) {
    for agent in &catalog.agents {
        for cell in catalog
            .coding_agent_profiles
            .get_mut(&agent.key)
            .into_iter()
            .flat_map(std::collections::BTreeMap::values_mut)
        {
            cell.id_hash = Some(crate::config::settings::pair_identity(
                &agent.command,
                &agent.envs,
                cell,
            ));
            cell.id_hash_debug = Some(crate::config::settings::pair_identity_debug(
                &agent.command,
                &agent.envs,
                cell,
            ));
        }
    }
}

/// Per-entry validation (G7). Reuses the same validators the settings save path
/// uses so the catalog and `settings.agents` cannot disagree about what is legal.
pub(crate) fn validate_definition(def: &CodingAgentDefinition) -> Result<(), String> {
    validate_catalog_key(&def.key)?;
    let context = format!("Coding agent '{}'", def.key);
    validate_agent_command_text(&context, &def.command)?;
    validate_env_rows(&def.envs, &context)?;
    if let Some(name) = def.instructions_filename.as_deref() {
        if !is_safe_instructions_filename(name) {
            return Err(format!("{context}: unsafe instructions filename '{name}'"));
        }
    }
    if let Some(cfg) = def.config_seed.as_ref() {
        if !cfg.dest.trim().is_empty() {
            validate_config_seed_dest(&cfg.dest)?;
        }
    }
    if let Some(burst) = def.idle_burst.as_ref() {
        validate_idle_burst_config(burst, &context)?;
    }
    if let Some(install) = def.install_commands.as_ref() {
        validate_install_commands(install, &context)?;
    }
    Ok(())
}

/// Every present `installCommands` value obeys the per-string
/// `updateCommands` rules (non-blank, no control character, U+2028 or U+2029).
/// The field name goes in the context; the command text is never echoed.
pub(crate) fn validate_install_commands(
    value: &InstallCommands,
    context: &str,
) -> Result<(), String> {
    for (name, command) in [
        ("default", Some(&value.default)),
        ("windows", value.windows.as_ref()),
        ("macos", value.macos.as_ref()),
        ("linux", value.linux.as_ref()),
    ] {
        if let Some(command) = command {
            validate_update_command_string(
                command,
                &format!("{context} installCommands.{name}"),
                0,
            )?;
        }
    }
    Ok(())
}

/// The `idleBurst` value rules, shared by the base path
/// (`validate_definition`) and, by construction, the strict local parser:
/// `maxBytes` is a non-negative integer and is already typed `u64` here;
/// `maxSecs` and `priorSilenceSecs` must be finite and >= 0. Absent is legal
/// and means "use the `session/profile.rs` default".
pub(crate) fn validate_idle_burst_config(
    config: &IdleBurstConfig,
    context: &str,
) -> Result<(), String> {
    for (name, value) in [
        ("maxSecs", config.max_secs),
        ("priorSilenceSecs", config.prior_silence_secs),
    ] {
        if let Some(value) = value {
            if !value.is_finite() || value < 0.0 {
                return Err(format!(
                    "{context}: 'idleBurst.{name}' must be a finite number >= 0"
                ));
            }
        }
    }
    Ok(())
}
