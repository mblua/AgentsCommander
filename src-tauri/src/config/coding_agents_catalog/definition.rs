//! Built-in coding agent catalog definitions: tested levels and per-OS
//! install commands. It owns static data only; it does not run installs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::instructions_filename::is_safe_instructions_filename;

#[cfg(test)]
use crate::config::settings::{
    validate_identity_snapshot, IdentitySnapshotEntry, IdentityValidationError,
};

use crate::config::catalog_format::{
    parse_strict_json, validate_catalog_key, BUILTIN_AGENT_SUPPORT,
};
use crate::config::coding_agents_catalog::publication::catalog_dir;
use crate::config::instance_artifacts::CODING_AGENTS_BASE_FILENAME as CATALOG_MANIFEST_FILENAME;
use crate::config::settings::{
    parse_catalog_schema2, validate_agent_command_text, validate_config_seed_dest,
    validate_definition, validate_env_rows, validate_idle_burst_config, validate_install_commands,
    AppSettings, CodingAgentCatalogSchema2, CodingAgentDefinition, IdentityCatalogError,
    InstallCommands,
};

/// Current manifest schema version.
pub(crate) const CATALOG_SCHEMA_VERSION: u32 = 1;

/// The embedded default catalog, authored byte-equal to the
/// frontend presets. This is the single source of truth AC ships; it is written
/// to disk once (seed) and, is NEVER a runtime command donor:
/// every read resolves the persisted file through the report resolver and
/// cannot fall back to these bytes.
pub(crate) const EMBEDDED_DEFAULT_CATALOG_JSON: &str =
    include_str!("../../../resources/coding-agents/agents.default.json");

/// How thoroughly `AgentsCommander` has tested each SUPPORTED built-in.
/// CODE ONLY: never read from, and never patchable through, any catalog file.
/// One row per ENABLED row of `BUILTIN_AGENT_SUPPORT`, in the same order (a test
/// pins both). A key absent here (every user-authored key) has NO level.
pub(crate) const BUILTIN_TESTED_LEVEL: &[(&str, TestedLevel)] = &[
    ("claude", TestedLevel::High),
    ("codex", TestedLevel::High),
    ("hermes", TestedLevel::Low),
    ("cursor", TestedLevel::Low),
    ("pi", TestedLevel::High),
    ("opencode", TestedLevel::Low),
    ("antigravity", TestedLevel::Medium),
    ("grok", TestedLevel::Low),
];

/// The table in force: the shipped const, or the test override on this thread.
pub(crate) fn active_builtin_agent_support() -> &'static [(&'static str, bool)] {
    #[cfg(test)]
    if let Some(table) = BUILTIN_AGENT_SUPPORT_OVERRIDE.with(std::cell::Cell::get) {
        return table;
    }
    BUILTIN_AGENT_SUPPORT
}

#[cfg(test)]
thread_local! {
    static BUILTIN_AGENT_SUPPORT_OVERRIDE:
        std::cell::Cell<Option<&'static [(&'static str, bool)]>> =
        const { std::cell::Cell::new(None) };
}

/// Test-only: run `f` with `table` in force instead of
/// `BUILTIN_AGENT_SUPPORT` on the CURRENT THREAD; the previous value is
/// restored when `f` returns or panics. Sync closures only: never use it from
/// a multi-thread `#[tokio::test]`.
#[cfg(test)]
pub(crate) fn with_builtin_agent_support_for_test<R>(
    table: &'static [(&'static str, bool)],
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<&'static [(&'static str, bool)]>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BUILTIN_AGENT_SUPPORT_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(BUILTIN_AGENT_SUPPORT_OVERRIDE.with(|cell| cell.replace(Some(table))));
    f()
}

/// A sanitized reason for a definition the existing validator rejects. The
/// validator's own message can embed the command text, which must never appear
/// in a diagnostic; this classifier only names the failing field category.
pub(crate) fn definition_problem_reason(def: &CodingAgentDefinition) -> String {
    if validate_catalog_key(&def.key).is_err() {
        return "its key is invalid (keys must be non-empty and match ^[a-z0-9-]+$)".to_string();
    }
    let context = format!("Coding agent '{}'", def.key);
    if validate_agent_command_text(&context, &def.command).is_err() {
        return "its command is rejected by the current coding-agent command rules".to_string();
    }
    if validate_env_rows(&def.envs, &context).is_err() {
        return "its environment rows are invalid (duplicate or unsafe keys)".to_string();
    }
    if let Some(name) = def.instructions_filename.as_deref() {
        if !is_safe_instructions_filename(name) {
            return "its instructions filename is not a safe file name".to_string();
        }
    }
    if let Some(cfg) = def.config_seed.as_ref() {
        if !cfg.dest.trim().is_empty() && validate_config_seed_dest(&cfg.dest).is_err() {
            return "its config-seed destination is not a valid folder name".to_string();
        }
    }
    if let Some(burst) = def.idle_burst.as_ref() {
        if validate_idle_burst_config(burst, "Coding agent").is_err() {
            return "its idleBurst values are invalid (numbers must be finite and >= 0)"
                .to_string();
        }
    }
    if let Some(install) = def.install_commands.as_ref() {
        if validate_install_commands(install, "Coding agent").is_err() {
            return "its installCommands values are invalid (blank or control characters)"
                .to_string();
        }
    }
    "it failed the current catalog definition validation rules".to_string()
}

/// Wire strings are `"high" | "medium" | "low"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestedLevel {
    High,
    Medium,
    Low,
}

/// The tested level of a built-in key; `None` for any other key.
pub(crate) fn tested_level_for(key: &str) -> Option<TestedLevel> {
    BUILTIN_TESTED_LEVEL
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .map(|(_, level)| *level)
}

/// The install command for THIS host: the platform key when present,
/// else `default`. `windows` for `target_os` = "windows", `macos` for "macos",
/// `linux` for "linux"; every other target uses `default`.
pub(crate) fn resolve_install_command(commands: &InstallCommands) -> &str {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    };
    install_command_for_os(commands, os)
}

pub(crate) fn install_command_for_os<'a>(commands: &'a InstallCommands, os: &str) -> &'a str {
    let platform = match os {
        "windows" => commands.windows.as_deref(),
        "macos" => commands.macos.as_deref(),
        "linux" => commands.linux.as_deref(),
        _ => None,
    };
    platform.unwrap_or(&commands.default)
}

/// Is this catalog entry's command present on this machine? PATH math
/// only: `normalize_legacy_agent_command` reduces the catalog string to its
/// program token, then `agent_path::resolve_program` resolves it (bare name
/// through `effective_search_path` plus PATHEXT on Windows; explicit path by
/// `is_file()`). NO process is executed and nothing is cached or persisted.
pub(crate) fn command_is_present(command: &str) -> bool {
    command_is_present_with(command, crate::config::agent_path::resolve_program)
}

/// Testable twin of [`command_is_present`] with the resolver injected
/// (mirrors `resolve_command_install_probe_with`).
pub(crate) fn command_is_present_with(
    command: &str,
    resolve: impl FnOnce(&str) -> Option<PathBuf>,
) -> bool {
    match crate::config::command_text::normalize_legacy_agent_command(command) {
        Ok(normalized) if !normalized.shell.is_empty() => resolve(&normalized.shell).is_some(),
        _ => false,
    }
}

/// One welcome-status row. A SEPARATE type from
/// `CodingAgentDefinition`: that struct is persisted and hashed, and a catalog
/// field would be patchable from disk.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodingAgentWelcomeStatus {
    pub key: String,
    pub installed: bool,
    pub tested_level: Option<TestedLevel>,
    pub install_command: Option<String>,
}

/// One row per effective catalog entry, in catalog order.
pub fn welcome_status_for(catalog: &[CodingAgentDefinition]) -> Vec<CodingAgentWelcomeStatus> {
    welcome_status_for_with(catalog, command_is_present)
}

pub(crate) fn welcome_status_for_with(
    catalog: &[CodingAgentDefinition],
    is_present: impl Fn(&str) -> bool,
) -> Vec<CodingAgentWelcomeStatus> {
    catalog
        .iter()
        .map(|def| CodingAgentWelcomeStatus {
            key: def.key.clone(),
            installed: is_present(&def.command),
            tested_level: tested_level_for(&def.key),
            install_command: def
                .install_commands
                .as_ref()
                .map(resolve_install_command)
                .map(str::to_string),
        })
        .collect()
}

pub(crate) fn default_catalog_schema_version() -> u32 {
    CATALOG_SCHEMA_VERSION
}

/// The manifest file shape: a schema version plus the ordered agent list.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingAgentCatalog {
    #[serde(default = "default_catalog_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub agents: Vec<CodingAgentDefinition>,
}

#[cfg(test)]
impl CodingAgentCatalogSchema2 {
    /// Explicit editor template only; not a seed, migration or reader fallback.
    pub fn empty() -> Self {
        Self {
            schema_version: 2,
            agents: Vec::new(),
            coding_agent_profiles: std::collections::BTreeMap::new(),
            profile_labels: std::collections::BTreeMap::new(),
        }
    }

    /// Kept separate from decoding: historical identities may be diagnosed
    /// without losing a structurally valid file or treating it as absent.
    pub fn validate_identities(&self) -> Result<(), IdentityValidationError> {
        let entries: Vec<_> = self
            .agents
            .iter()
            .map(|agent| IdentitySnapshotEntry {
                key: &agent.key,
                name: &agent.label,
                command: &agent.command,
                envs: &agent.envs,
                profiles: self.coding_agent_profiles.get(&agent.key),
            })
            .collect();
        validate_identity_snapshot(&entries)
    }
}

/// Source-local decoding. Schema1 is a complete base only; project and
/// personal patches cannot donate commands or inherit another source's fields.
#[allow(dead_code, reason = "P02 reader; production activation is a later cut")]
pub(crate) fn parse_independent_catalog(
    bytes: &[u8],
    base: bool,
) -> Result<CodingAgentCatalogSchema2, IdentityCatalogError> {
    let value = parse_strict_json(bytes).map_err(IdentityCatalogError::InvalidFormat)?;
    if value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        == Some(2)
    {
        return parse_catalog_schema2(bytes);
    }
    if !base
        || value
            .get("schemaVersion")
            .and_then(serde_json::Value::as_u64)
            != Some(1)
    {
        return Err(IdentityCatalogError::IndependentFormatRequired);
    }
    let catalog: CodingAgentCatalog = serde_json::from_value(value)
        .map_err(|e| IdentityCatalogError::InvalidFormat(e.to_string()))?;
    let mut keys = HashSet::new();
    for agent in &catalog.agents {
        if agent.command.trim().is_empty() || !keys.insert(&agent.key) {
            return Err(IdentityCatalogError::InvalidFormat(
                "incomplete or duplicate base entry".into(),
            ));
        }
        validate_definition(agent).map_err(IdentityCatalogError::InvalidFormat)?;
    }
    Ok(CodingAgentCatalogSchema2 {
        schema_version: 2,
        agents: catalog.agents,
        coding_agent_profiles: Default::default(),
        profile_labels: Default::default(),
    })
}

pub(crate) fn manifest_path(ac_dir: &Path) -> PathBuf {
    catalog_dir(ac_dir).join(CATALOG_MANIFEST_FILENAME)
}

/// Parse the compiled-in default catalog. The content is authored valid and a
/// unit test guards it, so the error branch is unreachable in practice; it logs
/// and returns an empty catalog rather than panicking (this runs on the boot and
/// IPC paths). RAW and UNGATED by design: seed material and test expectations
/// only; every consumer-facing read goes through the persisted-only report
/// resolver.
pub(crate) fn embedded_default_catalog() -> CodingAgentCatalog {
    serde_json::from_str(EMBEDDED_DEFAULT_CATALOG_JSON).unwrap_or_else(|e| {
        log::error!("[coding-agents] embedded default catalog failed to parse: {e}");
        CodingAgentCatalog {
            schema_version: CATALOG_SCHEMA_VERSION,
            agents: Vec::new(),
        }
    })
}

/// `false` only for a key present in `table` with a `false` row.
pub(crate) fn is_supported_builtin(key: &str, table: &[(&str, bool)]) -> bool {
    !table.iter().any(|(k, on)| *k == key && !*on)
}

/// Every non-empty trimmed `project_paths` entry (order preserved); when the
/// list is empty, the legacy `project_path` alone (non-empty). Archived projects
/// are never seeded.
pub(crate) fn registered_project_roots(settings: &AppSettings) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = settings
        .project_paths
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect();
    if roots.is_empty() {
        if let Some(path) = settings
            .project_path
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            roots.push(PathBuf::from(path));
        }
    }
    roots
}
