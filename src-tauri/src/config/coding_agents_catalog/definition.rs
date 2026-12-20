//! Built-in coding agent catalog definitions: tested levels and per-OS
//! install commands. It owns static data only; it does not run installs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::settings::{
    parse_catalog_schema2, validate_definition, AppSettings, CodingAgentCatalogSchema2,
    CodingAgentDefinition, IdentityCatalogError, InstallCommands,
};

#[cfg(test)]
use super::load_catalog_report;
#[cfg(test)]
use crate::config::settings::{
    validate_identity_snapshot, IdentitySnapshotEntry, IdentityValidationError,
};

use super::{
    catalog_dir, load_catalog_report_for_settings_with_config_dir, parse_strict_json,
    CatalogUnavailable, BUILTIN_TESTED_LEVEL, CATALOG_MANIFEST_FILENAME, CATALOG_SCHEMA_VERSION,
    EMBEDDED_DEFAULT_CATALOG_JSON,
};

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
/// program token, then `agent_command::resolve_program` resolves it (bare name
/// through `effective_search_path` plus PATHEXT on Windows; explicit path by
/// `is_file()`). NO process is executed and nothing is cached or persisted.
pub(crate) fn command_is_present(command: &str) -> bool {
    command_is_present_with(command, crate::config::agent_command::resolve_program)
}

/// Testable twin of [`command_is_present`] with the resolver injected
/// (mirrors `resolve_command_install_probe_with`).
pub(crate) fn command_is_present_with(
    command: &str,
    resolve: impl FnOnce(&str) -> Option<PathBuf>,
) -> bool {
    match crate::config::agent_command::normalize_legacy_agent_command(command) {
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

/// The array-returning read adapter over the persisted-only report.
/// `Ok` carries the validated persisted definitions exactly as the report
/// selected them (a valid empty list is honored verbatim: the user removed all
/// built-ins); `Err` carries the report's unavailability diagnostic (code +
/// path + reason). The embedded default is NEVER substituted on this path and
/// nothing is written, seeded or created. Every report warning is logged so
/// array consumers get the same diagnostics the report IPC carries
/// structurally. `ac_dir` is the project's `.ac` directory (or, in
/// no-project mode, the legacy config dir, which yields
/// `<config_dir>/coding-agents/agents.json` through the same relative layout).
#[cfg(test)]
pub fn load_catalog(ac_dir: &Path) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_report(ac_dir).into_result()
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

/// The catalog read root for the UI/CLI read commands. With a primary project
/// root the primary project's `.ac/coding-agents` catalog is served and the
/// legacy location is NEVER consulted (a user who deletes the primary file gets
/// `baseUnavailable`, never the legacy copy or the embedded default). With NO
/// registered project the LEGACY `<config_dir>/coding-agents` catalog is served
/// when one exists (read-only, never written; pre-migration installs with zero
/// projects keep today's read behavior); an absent instance catalog is
/// `baseUnavailable`, never the embedded default.
///
/// Result adapter over `load_catalog_report_for_settings`: one
/// settings snapshot selects the root and the untouched report drives both the
/// selection and the diagnostics. P5 extends the resolver behind this
/// same adapter.
pub fn load_catalog_for_settings(
    settings: &AppSettings,
) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_for_settings_with_config_dir(settings, crate::config::config_dir())
}

/// Testable twin of [`load_catalog_for_settings`] with the resolved config dir
/// injected, mirroring `load_catalog_report_for_settings_with_config_dir`.
pub(crate) fn load_catalog_for_settings_with_config_dir(
    settings: &AppSettings,
    config_dir: Option<PathBuf>,
) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_report_for_settings_with_config_dir(settings, config_dir).into_result()
}
