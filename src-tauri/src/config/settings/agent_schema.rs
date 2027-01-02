//! Pure coding-agent, profile-cell, blocking-menu and source-preference schema types.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::agent::response_close_helper::ResponseCloseHelpers;
use super::field::{default_true, ConfigSeedConfig};
use super::source_ref::SourceRef;
use crate::config::local_overlay::PairedLeaf;
use crate::pty::backend_kind::SessionBackendKind;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// One entry of an agent's `blockingMenus` array, or whatever the user wrote there.
/// Untagged so `Invalid` catches malformed entries without failing settings deserialization.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum BlockingMenuEntry {
    Valid(BlockingMenuConfig),
    /// Anything that did not deserialize as a `BlockingMenuConfig`. Skipped by evaluation.
    Invalid(serde_json::Value),
}

impl BlockingMenuEntry {
    pub fn valid(&self) -> Option<&BlockingMenuConfig> {
        match self {
            BlockingMenuEntry::Valid(config) => Some(config),
            BlockingMenuEntry::Invalid(_) => None,
        }
    }
}

/// One configured blocking menu pattern and notification.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BlockingMenuConfig {
    pub pattern: String,
    pub notification: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured_against: Option<String>,
}

/// Configuration selection uses the frozen cross-runtime set, never Rust trim.
pub(crate) fn configuration_command_has_content(value: &str) -> bool {
    value.chars().any(|c| {
        !matches!(c,
            '\u{0009}'..='\u{000D}' | '\u{0020}' | '\u{00A0}' | '\u{1680}' |
            '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' |
            '\u{205F}' | '\u{3000}' | '\u{FEFF}'
        )
    })
}

pub(crate) fn select_configuration_command<'a>(
    new: Option<&'a str>,
    old: Option<&'a str>,
) -> Option<&'a str> {
    new.filter(|value| configuration_command_has_content(value))
        .or_else(|| old.filter(|value| configuration_command_has_content(value)))
        .or(new)
        .or(old)
}

/// Absent is optional; a present null or any other non-string is an error.
pub(crate) fn deserialize_present_command<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    String::deserialize(deserializer).map(Some)
}

pub(crate) fn raw_configuration_command<'a>(
    row: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, String> {
    for name in [key, "command"] {
        if row.get(name).is_some_and(|value| !value.is_string()) {
            return Err(format!("{name} must be a string"));
        }
    }
    Ok(select_configuration_command(
        row.get(key).and_then(Value::as_str),
        row.get("command").and_then(Value::as_str),
    ))
}

pub(crate) fn overlay_configuration_command(
    row: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, String> {
    raw_configuration_command(row, key).map(|value| value.map(str::to_owned))
}

pub(crate) const CONFIGURATION_COMMAND_PAIRS: &[PairedLeaf] = &[
    PairedLeaf {
        path: &["agents", "*"],
        canonical: "baseCommand",
        legacy: "command",
        select: overlay_configuration_command,
    },
    PairedLeaf {
        path: &["codingAgentProfiles", "profilesByAgent", "*", "*"],
        canonical: "additionalArguments",
        legacy: "command",
        select: overlay_configuration_command,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentBackendConfig {
    #[serde(default)]
    pub kind: SessionBackendKind,
    /// #868 - optional per-agent Docker image override for container runtime.
    /// `None` falls back to `AGENTSCOMMANDER_CONTAINER_IMAGE` at launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl Default for AgentBackendConfig {
    fn default() -> Self {
        Self {
            kind: SessionBackendKind::LocalProcess,
            image: None,
        }
    }
}

impl AgentBackendConfig {
    pub(crate) fn is_default(&self) -> bool {
        self.kind == SessionBackendKind::LocalProcess
    }
}

impl From<&AgentBackendConfig> for SessionBackendKind {
    fn from(config: &AgentBackendConfig) -> Self {
        config.kind
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfig {
    pub id: String,
    #[serde(
        default,
        rename = "id_hash",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_agent_id_hash"
    )]
    // Base-command legacy metadata; profile-cell id_hash identifies a command/profile pair.
    pub id_hash: Option<String>,
    #[serde(
        default,
        rename = "id_hash_debug",
        skip_serializing_if = "Option::is_none"
    )]
    pub id_hash_debug: Option<Vec<String>>,
    pub label: String,
    #[serde(rename = "baseCommand")]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_timeout_seconds: Option<u32>,
    pub color: String,
    /// Base environment rows applied to every launch of this coding agent.
    #[serde(default)]
    pub envs: Vec<CodingAgentEnv>,
    /// When true for Codex, AC provides an isolated `CODEX_HOME` at spawn time.
    #[serde(default, alias = "isolateCodexHome")]
    pub isolated_home: bool,
    /// #529 - filename AC writes into the agent root at launch (content = AC
    /// context + Role.md). `None`/empty falls back to the command-derived default
    /// (Claude -> CLAUDE.md, Codex/Pi/Antigravity/else -> AGENTS.md). Serialized as
    /// `instructionsFilename`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_filename: Option<String>,
    /// #6205 - size limit in bytes for this agent's instructions file; `None` uses the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_max_bytes: Option<u32>,
    /// #598 - optional config-folder seed (e.g. `.claude`) copied from a
    /// convention-chosen template into the replica at spawn. `None`/inactive
    /// means no seeding. Serialized as `configSeed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_seed: Option<ConfigSeedConfig>,
    /// #1032 - per-agent regex run over this agent's screen rows to read its
    /// context-window usage. Capture group 1 is the percentage. `None`/absent means
    /// the feature is off for this agent: no event, no reading, no PTY lock, no
    /// #1032 - per-agent regex run over this agent's screen rows to read its
    /// context-window usage. Capture group 1 is the percentage. `None`/absent means
    /// the feature is off for this agent: no event, no reading, no PTY lock, no
    /// compile. Serialized as `contextRegex`.
    ///
    /// The engine ships no anchoring rules of its own; every rule that makes a
    /// pattern trustworthy lives in the pattern, because only the user knows what
    /// their agent renders. A reading may enqueue an informational notice to the exact
    /// workgroup coordinator, but it never drives remedial or destructive session action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_regex: Option<String>,
    /// #6299 - child processes that do not block this agent's response close (Linux).
    #[serde(default, skip_serializing_if = "ResponseCloseHelpers::is_empty")]
    pub response_close_helpers: ResponseCloseHelpers,
    /// #1905 - legacy. Read by `export_blocking_menus_to_local_file`, which moves it to
    /// `settings-blocking-menus.local.json` and sets it to `None`, and by the menu guard as
    /// layer 0 while it is still present. No production writer sets `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocking_menus: Option<Vec<BlockingMenuEntry>>,
    /// #2306 P1 - explicit zero-based position of this tool inside
    /// `settings.agents`. `None` means no usable stored position: the record
    /// predates the field, or its JSON value was not a nonnegative 32-bit
    /// integer. Leaving `order` absent never fails the settings decode.
    ///
    /// Loading finalizes every record to a unique contiguous `Some(0..n-1)`
    /// position and loading alone never writes; the next authorized save
    /// persists what the loader derived.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_agent_order"
    )]
    pub order: Option<u32>,
    /// Backend used for future non-local session transports. Omitted/default
    /// keeps today's local-process behavior.
    #[serde(default, skip_serializing_if = "AgentBackendConfig::is_default")]
    pub backend: AgentBackendConfig,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentConfigWire {
    pub id: String,
    #[serde(
        default,
        rename = "id_hash",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_agent_id_hash"
    )]
    pub id_hash: Option<String>,
    #[serde(
        default,
        rename = "id_hash_debug",
        deserialize_with = "deserialize_agent_id_hash_debug"
    )]
    pub id_hash_debug: Option<Vec<String>>,
    pub label: String,
    #[serde(default, deserialize_with = "deserialize_present_command")]
    pub command: Option<String>,
    #[serde(
        default,
        rename = "baseCommand",
        deserialize_with = "deserialize_present_command"
    )]
    pub canonical_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_timeout_seconds: Option<u32>,
    pub color: String,
    #[serde(default)]
    pub envs: Vec<CodingAgentEnv>,
    #[serde(default, alias = "isolateCodexHome")]
    pub isolated_home: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_filename: Option<String>,
    #[serde(default, deserialize_with = "deserialize_agent_order")]
    pub instructions_max_bytes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_seed: Option<ConfigSeedConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_regex: Option<String>,
    #[serde(default)]
    pub response_close_helpers: ResponseCloseHelpers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocking_menus: Option<Vec<BlockingMenuEntry>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_agent_order"
    )]
    pub order: Option<u32>,
    #[serde(default, skip_serializing_if = "AgentBackendConfig::is_default")]
    pub backend: AgentBackendConfig,
}

impl<'de> Deserialize<'de> for AgentConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = AgentConfigWire::deserialize(deserializer)?;
        let command = select_configuration_command(
            wire.canonical_command.as_deref(),
            wire.command.as_deref(),
        )
        .ok_or_else(|| <D::Error as serde::de::Error>::missing_field("baseCommand"))?
        .to_owned();
        Ok(Self {
            id: wire.id,
            id_hash: wire.id_hash,
            id_hash_debug: wire.id_hash_debug,
            label: wire.label,
            command,
            preflight: wire.preflight,
            preflight_timeout_seconds: wire.preflight_timeout_seconds,
            color: wire.color,
            envs: wire.envs,
            isolated_home: wire.isolated_home,
            instructions_filename: wire.instructions_filename,
            instructions_max_bytes: wire.instructions_max_bytes,
            config_seed: wire.config_seed,
            context_regex: wire.context_regex,
            response_close_helpers: wire.response_close_helpers,
            blocking_menus: wire.blocking_menus,
            order: wire.order,
            backend: wire.backend,
        })
    }
}

/// #2306 P1 - tolerant decode for [`AgentConfig::order`], also used by
/// [`AgentConfig::instructions_max_bytes`] (#6205).
///
/// Only a nonnegative integer that fits `u32` decodes as `Some`. `null`,
/// negative, fractional, string and overflowing values become `None` so one
/// hand-edited ordinal cannot make the whole settings file unreadable; absent
/// and invalid are indistinguishable after decode by design.
pub(crate) fn deserialize_agent_order<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value
        .as_ref()
        .and_then(Value::as_u64)
        .and_then(|raw| u32::try_from(raw).ok()))
}

/// Optional, non-authoritative metadata: preserve strings and ignore other JSON types.
pub(crate) fn deserialize_agent_id_hash<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| match value {
        Value::String(hash) => Some(hash),
        _ => None,
    }))
}

/// Optional debug leaves are accepted only as a complete array of strings.
pub(crate) fn deserialize_agent_id_hash_debug<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| match value {
        Value::Array(values) => values
            .into_iter()
            .map(|value| match value {
                Value::String(value) => Some(value),
                _ => None,
            })
            .collect(),
        _ => None,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CodingAgentEnv {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub source: CodingAgentEnvSource,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum CodingAgentEnvSource {
    #[default]
    User,
    #[serde(alias = "agentsCommander")]
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSlotConfig {
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileCellConfig {
    #[serde(default, rename = "id_hash", skip_serializing_if = "Option::is_none")]
    pub id_hash: Option<String>,
    #[serde(
        default,
        rename = "id_hash_debug",
        skip_serializing_if = "Option::is_none"
    )]
    pub id_hash_debug: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    #[serde(rename = "additionalArguments")]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_timeout_seconds: Option<u32>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProfileCellConfigWire {
    #[serde(
        default,
        rename = "id_hash",
        deserialize_with = "deserialize_agent_id_hash"
    )]
    pub id_hash: Option<String>,
    #[serde(
        default,
        rename = "id_hash_debug",
        deserialize_with = "deserialize_agent_id_hash_debug"
    )]
    pub id_hash_debug: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "deserialize_present_command")]
    pub command: Option<String>,
    #[serde(
        default,
        rename = "additionalArguments",
        deserialize_with = "deserialize_present_command"
    )]
    pub canonical_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_timeout_seconds: Option<u32>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: String,
}

impl<'de> Deserialize<'de> for ProfileCellConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = ProfileCellConfigWire::deserialize(deserializer)?;
        let command = select_configuration_command(
            wire.canonical_command.as_deref(),
            wire.command.as_deref(),
        )
        .unwrap_or_default()
        .to_owned();
        Ok(Self {
            id_hash: wire.id_hash,
            id_hash_debug: wire.id_hash_debug,
            enabled: wire.enabled,
            command,
            preflight: wire.preflight,
            preflight_timeout_seconds: wire.preflight_timeout_seconds,
            env: wire.env,
            notes: wire.notes,
        })
    }
}

pub fn is_valid_profile_letter(letter: &str) -> bool {
    letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase()
}

pub fn normalize_profile_letter(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() == 1 {
        let upper = trimmed.to_ascii_uppercase();
        if is_valid_profile_letter(&upper) {
            return Some(upper);
        }
    }
    None
}

pub fn empty_profile_cell() -> ProfileCellConfig {
    ProfileCellConfig {
        id_hash: None,
        id_hash_debug: None,
        preflight: None,
        preflight_timeout_seconds: None,
        enabled: true,
        command: String::new(),
        env: BTreeMap::new(),
        notes: String::new(),
    }
}

// E2432 P02: finite physical-file APIs. These do not activate the broad source protocol.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentFileSourcePreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SourceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picker: Option<SourceRef>,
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
