//! Building blocks of the managed catalog base: constants, content hash and JSON helpers.
//! Defines file names, report codes and the managed marker; builds managed base bytes and
//! the `managed_content_sha256` revision of the shipped definitions.
//! Defines shared diagnostics and the migration journal wire format.
//! It writes no files; publishing lives in `publication`, migration in `migration`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::catalog_format::parse_strict_json;
use crate::config::coding_agents_catalog::definition::{
    active_builtin_agent_support, embedded_default_catalog, is_supported_builtin,
    CATALOG_SCHEMA_VERSION,
};
use crate::config::coding_agents_catalog::publication::catalog_dir;
use crate::config::settings::{
    CodingAgentDefinition, CodingAgentEnv, ConfigSeedConfig, IdleBurstConfig, InstallCommands,
};

// ---------------------------------------------------------------------------
// Managed base, local overrides and recoverable migration.
//
// `agents.json` becomes an AC-managed snapshot (root `managed` marker) of the
// supported shipped defaults; `<catalog>/agents.local.json` is the user-owned
// overrides layer. Ordinary reads compose the two and NEVER write. A one-shot
// migration extracts a legacy user-owned catalog into the local layer before
// publishing the managed base, through an immutable byte-exact backup plus a
// journal, so an interrupted migration is always resumable without inventing,
// overwriting or deleting user data.
// ---------------------------------------------------------------------------

/// Diagnostic codes this phase adds.
pub(crate) const REPORT_CODE_PROJECT_INVALID: &str = "projectInvalid";
pub(crate) const REPORT_CODE_LOCAL_INVALID: &str = "localInvalid";
pub(crate) const REPORT_CODE_REFRESH_FAILED: &str = "refreshFailed";
pub(crate) const REPORT_CODE_MIGRATION_CONFLICT: &str = "migrationConflict";
pub(crate) const REPORT_CODE_MANAGED_BASE_EDITED: &str = "managedBaseEdited";
pub(crate) const REPORT_CODE_PUBLICATION_UNTRACKED: &str = "publicationUntracked";

/// Diagnostic codes of the persisted-catalog report. The `code` field is a
/// plain string so P5 can add its own codes without a wire change
/// (`localInvalid`, `refreshFailed`, `migrationConflict`, `managedBaseEdited`,
/// `publicationUntracked`).
pub(crate) const REPORT_CODE_BASE_UNAVAILABLE: &str = "baseUnavailable";
pub(crate) const REPORT_CODE_BASE_INVALID: &str = "baseInvalid";
pub(crate) const REPORT_CODE_INVALID_DEFINITION: &str = "invalidDefinition";
pub(crate) const REPORT_CODE_DUPLICATE_KEY: &str = "duplicateKey";
pub(crate) const REPORT_CODE_MIGRATION_PENDING: &str = "migrationPending";

/// The authored definition fields the current schema recognizes. A legacy row
/// carrying anything else stays READABLE (serde ignores unknown fields) but its
/// unknown data emits migrationPending: P5 must not take ownership over data it
/// cannot safely migrate.
pub(crate) const KNOWN_DEFINITION_FIELDS: &[&str] = &[
    "key",
    "label",
    "description",
    "color",
    "command",
    "baseCommand",
    "instructionsFilename",
    "envs",
    "isolatedHome",
    "configSeed",
    "removable",
    "updateCommands",
    "autoUpdate",
    "idleBurst",
    "installCommands",
];
pub(crate) const KNOWN_CONFIG_SEED_FIELDS: &[&str] = &["enabled", "dest"];
pub(crate) const KNOWN_INSTALL_COMMANDS_FIELDS: &[&str] = &["default", "windows", "macos", "linux"];
pub(crate) const KNOWN_ENV_FIELDS: &[&str] = &["key", "value", "source", "enabled"];
pub(crate) const KNOWN_ROOT_FIELDS: &[&str] = &[
    "schemaVersion",
    "agents",
    "managed",
    "profileBindingVersion",
    "profilesByBaseHash",
    "profileLabelsByBaseHash",
    "profileSlots",
    "legacyProfileOrphans",
    "codingAgentProfiles",
    "profileLabels",
];

/// One visible report warning or unavailability record: a stable code plus the
/// affected path and an actionable reason. Reasons never echo command text or
/// environment values.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDiagnostic {
    pub code: String,
    pub path: String,
    pub reason: String,
}

pub(crate) fn catalog_diagnostic(
    code: &str,
    path: &Path,
    reason: impl Into<String>,
) -> CatalogDiagnostic {
    CatalogDiagnostic {
        code: code.to_string(),
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

/// Which surface asked for a catalog report. The wire shape never changes;
/// only the restart guidance attached to a stale managed revision differs:
/// project catalogs refresh during every startup/registration, the instance
/// catalog is initialized or refreshed at startup only when no project is
/// registered (every read stays read-only), and direct callers receive the
/// neutral wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatalogSourceContext {
    Project,
    Instance,
    #[cfg(test)]
    Direct,
}

impl CatalogSourceContext {
    /// Exact `refreshFailed` reason for this surface (reviewed wording; the
    /// tests assert all three strings verbatim).
    pub(crate) fn stale_revision_reason(self) -> &'static str {
        match self {
            Self::Project => {
                "The persisted managed catalog revision differs from this build. Current persisted \
                    entries remain usable. Restart retries project catalog refresh."
            }
            Self::Instance => {
                "The persisted instance catalog revision differs from this build. Current \
                    persisted entries remain usable. Restart retries instance catalog refresh when \
                    no project is registered."
            }
            #[cfg(test)]
            Self::Direct => {
                "The persisted managed catalog revision differs from this build. Current persisted \
                    entries remain usable. Catalog refresh runs during initialization."
            }
        }
    }
}

/// The only managed owner/version this build recognizes. Anything else never
/// grants ownership: it is readable, but neither refreshed nor migrated.
pub(crate) const MANAGED_OWNER: &str = "agentscommander";
pub(crate) const MANAGED_VERSION: u32 = 1;
pub(crate) const MANAGED_MARKER_FIELDS: &[&str] =
    &["owner", "version", "revision", "contentSha256"];

/// The local override file name and the two migration sidecars, aliased from
/// the leaf registry that also renders their git-ignore rows.
pub(crate) const LOCAL_CATALOG_FILENAME: &str =
    crate::config::instance_artifacts::CODING_AGENTS_LOCAL_FILENAME;
pub(crate) const MIGRATION_BACKUP_FILENAME: &str =
    crate::config::instance_artifacts::CODING_AGENTS_MIGRATION_BACKUP_FILENAME;
pub(crate) const MIGRATION_JOURNAL_FILENAME: &str =
    crate::config::instance_artifacts::CODING_AGENTS_MIGRATION_JOURNAL_FILENAME;
pub(crate) const CATALOG_LOCK_FILENAME: &str =
    crate::config::instance_artifacts::CODING_AGENTS_LOCK_FILENAME;

/// The create-once local stub: valid, empty, and user-owned after creation.
pub(crate) const LOCAL_STUB_BYTES: &[u8] = b"{\"schemaVersion\":1,\"agents\":[]}\n";

pub(crate) const MIGRATION_JOURNAL_VERSION: u32 = 1;

pub(crate) const MIGRATION_SOURCE_PROJECT: &str = "project";
pub(crate) const MIGRATION_SOURCE_INSTANCE: &str = "instance";

/// The immutable migration sidecar. It records the source identity, the local
/// layer identity and the COMPLETE intended managed base (with its own
/// revision/content digest), so an interrupted transaction can be recomputed
/// deterministically without consulting current embedded defaults. It is not a
/// secret store: diagnostics never print its body.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MigrationJournalWire {
    pub(crate) version: u32,
    pub(crate) source_kind: String,
    pub(crate) source_path: String,
    pub(crate) source_sha256: String,
    pub(crate) local_sha256: String,
    pub(crate) local_byte_length: u64,
    pub(crate) managed_revision: String,
    pub(crate) managed_content_sha256: String,
    pub(crate) managed_base: serde_json::Value,
}

pub(crate) fn parse_migration_journal(bytes: &[u8]) -> Result<MigrationJournalWire, String> {
    let value = parse_strict_json(bytes)
        .map_err(|reason| format!("the migration journal is not valid JSON ({reason})"))?;
    let journal: MigrationJournalWire = serde_json::from_value(value)
        .map_err(|error| format!("the migration journal does not match the v1 shape ({error})"))?;
    if journal.version != MIGRATION_JOURNAL_VERSION {
        return Err(format!(
            "unsupported migration journal version {}; only version 1 is recognized",
            journal.version
        ));
    }
    if journal.source_kind != MIGRATION_SOURCE_PROJECT
        && journal.source_kind != MIGRATION_SOURCE_INSTANCE
    {
        return Err("the migration journal carries an unrecognized sourceKind".to_string());
    }
    Ok(journal)
}

#[derive(Clone, Copy)]
pub(crate) enum LayerDescription {
    Project,
    Local,
}

impl LayerDescription {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Local => "local",
        }
    }
    pub(crate) fn invalid_code(self) -> &'static str {
        match self {
            Self::Project => REPORT_CODE_PROJECT_INVALID,
            Self::Local => REPORT_CODE_LOCAL_INVALID,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatalogReadScope {
    Project,
    Instance,
}

pub(crate) fn migration_journal_path(ac_dir: &Path) -> PathBuf {
    catalog_dir(ac_dir).join(MIGRATION_JOURNAL_FILENAME)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// The revision/content identity of a supported shipped definition array: the
/// SHA-256 of its DETERMINISTIC COMPACT UTF-8 serialization. The struct's own
/// field order is the serialization order, every authored field is emitted, and
/// `updateCommands` is always explicit (including `[]`), so formatting-free
/// round trips reproduce the hash and a whitespace-only edit does not count as
/// a data edit. `serde_json::Value` map iteration and raw bytes are never
/// consulted.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LegacyDefinitionHash<'a> {
    pub(crate) key: &'a String,
    pub(crate) label: &'a String,
    pub(crate) description: &'a String,
    pub(crate) color: &'a String,
    pub(crate) command: &'a String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) instructions_filename: &'a Option<String>,
    #[serde(default)]
    pub(crate) envs: &'a Vec<CodingAgentEnv>,
    #[serde(default)]
    pub(crate) isolated_home: &'a bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) config_seed: &'a Option<ConfigSeedConfig>,
    #[serde(default = "default_true")]
    pub(crate) removable: &'a bool,
    #[serde(default)]
    pub(crate) update_commands: &'a Vec<String>,
    #[serde(default)]
    pub(crate) auto_update: &'a bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) idle_burst: &'a Option<IdleBurstConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) install_commands: &'a Option<InstallCommands>,
}

impl<'a> From<&'a CodingAgentDefinition> for LegacyDefinitionHash<'a> {
    fn from(value: &'a CodingAgentDefinition) -> Self {
        Self {
            key: &value.key,
            label: &value.label,
            description: &value.description,
            color: &value.color,
            command: &value.command,
            instructions_filename: &value.instructions_filename,
            envs: &value.envs,
            isolated_home: &value.isolated_home,
            config_seed: &value.config_seed,
            removable: &value.removable,
            update_commands: &value.update_commands,
            auto_update: &value.auto_update,
            idle_burst: &value.idle_burst,
            install_commands: &value.install_commands,
        }
    }
}

pub(crate) fn managed_content_sha256(definitions: &[CodingAgentDefinition]) -> String {
    let historical: Vec<_> = definitions.iter().map(LegacyDefinitionHash::from).collect();
    match serde_json::to_vec(&historical) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(error) => {
            log::error!(
                "[coding-agents] failed to serialize catalog definitions for the managed revision \
                    hash ({error})"
            );
            String::new()
        }
    }
}

/// The shipped definitions the support table in force allows, in shipped order.
pub(crate) fn supported_shipped_definitions() -> Vec<CodingAgentDefinition> {
    let table = active_builtin_agent_support();
    embedded_default_catalog()
        .agents
        .into_iter()
        .filter(|definition| is_supported_builtin(&definition.key, table))
        .collect()
}

/// The complete managed base bytes for `definitions`: pretty JSON, one trailing
/// LF, schemaVersion 1, the definitions, and the ownership marker whose
/// `revision` and `contentSha256` are the same content identity. No timestamp
/// is part of the content identity.
pub(crate) fn build_managed_base_bytes(definitions: &[CodingAgentDefinition]) -> Vec<u8> {
    build_managed_base_bytes_with_original(definitions, None)
}

pub(crate) fn original_catalog_command<'a>(
    original: Option<&'a serde_json::Value>,
    key: &str,
) -> Option<&'a serde_json::Value> {
    original?
        .get("agents")?
        .as_array()?
        .iter()
        .find(|row| row.get("key").and_then(serde_json::Value::as_str) == Some(key))?
        .get("command")
}

pub(crate) fn build_managed_base_bytes_with_original(
    definitions: &[CodingAgentDefinition],
    original: Option<&serde_json::Value>,
) -> Vec<u8> {
    let revision = managed_content_sha256(definitions);
    #[derive(Serialize)]
    struct DefinitionWire<'a> {
        #[serde(flatten)]
        definition: &'a CodingAgentDefinition,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<&'a serde_json::Value>,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ManagedBaseWire<'a> {
        schema_version: u32,
        agents: Vec<DefinitionWire<'a>>,
        managed: ManagedCatalogMarker,
    }
    let root = ManagedBaseWire {
        schema_version: CATALOG_SCHEMA_VERSION,
        agents: definitions
            .iter()
            .map(|definition| DefinitionWire {
                definition,
                command: original_catalog_command(original, &definition.key),
            })
            .collect(),
        managed: ManagedCatalogMarker {
            owner: MANAGED_OWNER.to_string(),
            version: MANAGED_VERSION,
            revision: revision.clone(),
            content_sha256: revision,
        },
    };
    let mut bytes = match serde_json::to_vec_pretty(&root) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::error!("[coding-agents] failed to serialize the managed catalog base ({error})");
            Vec::new()
        }
    };
    bytes.push(b'\n');
    bytes
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedCatalogMarker {
    pub(crate) owner: String,
    pub(crate) version: u32,
    pub(crate) revision: String,
    pub(crate) content_sha256: String,
}

/// The unknown field NAMES of `keys` relative to `known`, joined for a reason
/// string; `None` when every field is known. Values are never read here.
pub(crate) fn unknown_field_names<'a>(
    keys: impl Iterator<Item = &'a String>,
    known: &[&str],
) -> Option<String> {
    let names: Vec<&str> = keys
        .map(String::as_str)
        .filter(|name| !known.contains(name))
        .collect();
    if names.is_empty() {
        None
    } else {
        Some(names.join(", "))
    }
}

pub(crate) fn expect_json_object<'a>(
    value: &'a serde_json::Value,
    context: &str,
) -> Result<&'a serde_json::Map<String, serde_json::Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{context} must be a JSON object"))
}

pub(crate) fn expect_json_string<'a>(
    object: &'a serde_json::Map<String, serde_json::Value>,
    field: &str,
    context: &str,
) -> Result<&'a str, String> {
    match object.get(field) {
        Some(serde_json::Value::String(value)) => Ok(value),
        Some(_) => Err(format!("{context}: '{field}' must be a string")),
        None => Err(format!("{context}: '{field}' is required")),
    }
}

pub(crate) fn reject_unknown_json_fields(
    object: &serde_json::Map<String, serde_json::Value>,
    allowed: &[&str],
    context: &str,
) -> Result<(), String> {
    if let Some(names) = unknown_field_names(object.keys(), allowed) {
        return Err(format!("{context}: unknown field(s) ({names})"));
    }
    Ok(())
}
