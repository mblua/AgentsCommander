//! Coding-agent catalog schema-2 model, strict parser and definition validators.
//! Includes physical catalog decoding and pair-hash population; excludes UI snapshots and disk IO.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::agent_schema::{
    deserialize_present_command, select_configuration_command, AgentConfig, CodingAgentEnv,
    ProfileCellConfig,
};
use super::super::field::ConfigSeedConfig;
use super::super::schema::CodingAgentProfilesConfig;
use super::super::source::{
    pair_identity, pair_identity_debug, refresh_agent_id_hashes, refresh_pair_id_hashes,
};
use super::super::validate::validate_config_seed_dest;
use super::command::validate_agent_command_text;
use super::profile::{physical_profile_sets, project_physical_profiles};
use super::rules::validate_env_rows;
use crate::config::catalog_format::{
    parse_strict_json, validate_catalog_key, validate_update_command_string,
};
use crate::config::instructions_filename::is_safe_instructions_filename;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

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
    #[serde(default, deserialize_with = "deserialize_present_command")]
    pub command: Option<String>,
    #[serde(
        default,
        rename = "baseCommand",
        deserialize_with = "deserialize_present_command"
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
        let command = select_configuration_command(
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
        project_physical_profiles(&value, false).map_err(IdentityCatalogError::InvalidFormat)?
    } else {
        physical_profile_sets(&value, false).map_err(IdentityCatalogError::InvalidFormat)?;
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
            cell.id_hash = Some(pair_identity(&agent.command, &agent.envs, cell));
            cell.id_hash_debug = Some(pair_identity_debug(&agent.command, &agent.envs, cell));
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
