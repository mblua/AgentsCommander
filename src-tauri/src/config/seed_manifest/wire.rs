//! Seed-manifest format, limits, errors and publication outcomes.
//! Defines `SeedManifestWire`, `SeedManifestRowWire` and the path encoding, file kind and
//! source enums, with bounded deserializers for field length and row count.
//! It does no semantic validation; that lives in `state.rs`.

use serde::de::{SeqAccess, Visitor};
use serde::{de, Deserialize, Deserializer, Serialize};
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use thiserror::Error;

pub(crate) const SEED_MANIFEST_FILENAME: &str = "seed-manifest.toml";
pub(crate) const SEED_MANIFEST_LOCK_FILENAME: &str = ".seed-manifest.lock";
pub(crate) const SEED_MANIFEST_TEMP_PREFIX: &str = ".seed-manifest.";
pub(crate) const SEED_MANIFEST_TEMP_SUFFIX: &str = ".tmp";
pub(crate) const MANAGED_HEADER: &str =
    "# Managed by AgentsCommander. Diagnostic only; never grants file ownership.\n";
pub(crate) const SCHEMA_VERSION: u32 = 1;
pub(crate) const COVERAGE_VERSION: u32 = 2;
pub(crate) const COVERAGE: [&str; 3] = [
    "project_context_templates",
    "replica_config_folders",
    "coding_agent_catalog",
];
pub(crate) const MAX_MANIFEST_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_MANIFEST_ROWS: usize = 250_000;
pub(crate) const MAX_FIELD_BYTES: usize = 256 * 1024;
pub(crate) const RAW_COMPARE_BUFFER_BYTES: usize = 64 * 1024;
pub(crate) const MAX_LOCK_POLL: Duration = Duration::from_millis(50);

#[cfg(windows)]
pub(crate) const WINDOWS_NAMESPACE_POWER_LOSS_DURABILITY_CLAIMED: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    pub(crate) volume: u64,
    pub(crate) file: u128,
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowsNamespaceOperation {
    MoveFileEx,
    ReplaceFile,
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowsReplacePartial {
    CanonicalRemovedReplacementAtTemp,
    ReplacementEnrichedOldDestinationRenamed,
}

#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WindowsPathState {
    NotFound,
    Same {
        identity: FileIdentity,
        links: u64,
        length: u64,
        bytes_match: bool,
    },
    Different {
        identity: FileIdentity,
        links: u64,
        length: u64,
        bytes_match: bool,
    },
    Unsafe {
        reason: String,
    },
    InspectionError {
        raw_error: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceBoundKind {
    InputBytes,
    Rows,
    PathBytes,
    ScopeBytes,
    OutputBytes,
    ArithmeticOverflow,
}

impl fmt::Display for ResourceBoundKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::InputBytes => "input bytes",
            Self::Rows => "rows",
            Self::PathBytes => "path bytes",
            Self::ScopeBytes => "scope bytes",
            Self::OutputBytes => "output bytes",
            Self::ArithmeticOverflow => "checked arithmetic",
        };
        formatter.write_str(label)
    }
}

#[derive(Debug, Error)]
pub(crate) enum SeedManifestError {
    #[error("unsafe seed-manifest path {path}: {reason}")]
    UnsafePath { path: PathBuf, reason: String },
    #[error("seed-manifest lock remained busy for {waited:?}: {path}")]
    BusyTimeout { path: PathBuf, waited: Duration },
    #[error(
        "seed-manifest lock I/O failure at {path} after contention={saw_contention}: {source}"
    )]
    LockIo {
        path: PathBuf,
        saw_contention: bool,
        #[source]
        source: io::Error,
    },
    #[error(
        "seed-manifest {kind} bound exceeded: limit={limit}, observed_at_least={observed_at_least}"
    )]
    ResourceBound {
        kind: ResourceBoundKind,
        limit: u64,
        observed_at_least: u64,
    },
    #[error("seed-manifest bounded read failed at {path}: {source}")]
    BoundedRead {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("seed-manifest TOML parse failed: {0}")]
    Parse(String),
    #[error("seed-manifest validation failed: {0}")]
    Validation(String),
    #[error("seed-manifest schema version {found} is newer than supported version {supported}")]
    FutureSchema { found: u32, supported: u32 },
    #[error("seed-manifest changed outside the held project lock: {path}")]
    ExternalEditConflict { path: PathBuf },
    #[error("seed-manifest canonical is read-only and was preserved: {path}")]
    ReadOnlyCanonical { path: PathBuf },
    #[error("seed-manifest temporary file operation '{operation}' failed at {path}: {source}")]
    TempFile {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("seed-manifest atomic {operation} failed from {temp} to {canonical}: {source}")]
    AtomicReplace {
        operation: &'static str,
        temp: PathBuf,
        canonical: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("seed-manifest serialization failed: {0}")]
    Serialize(String),
    #[error("seed-manifest serialized-size mismatch: counted={counted}, actual={actual}")]
    SerializedSizeMismatch { counted: usize, actual: usize },
    #[error("seed-manifest I/O operation '{operation}' failed at {path}: {source}")]
    Io {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[cfg(windows)]
    #[error(
        "Windows seed-manifest namespace call {operation:?} failed before publication \
            raw_error={raw_error} (0x{raw_error:08x}) canonical={canonical} temp={temp} \
            canonical_state={canonical_state:?} temp_state={temp_state:?}"
    )]
    WindowsNamespaceFailure {
        operation: WindowsNamespaceOperation,
        raw_error: u32,
        canonical: PathBuf,
        temp: PathBuf,
        canonical_state: Box<WindowsPathState>,
        temp_state: Box<WindowsPathState>,
    },
    #[cfg(windows)]
    #[error(
        "Windows seed-manifest replacement partially changed the namespace raw_error={raw_error} \
            (0x{raw_error:08x}) partial={partial:?} canonical={canonical} temp={temp} \
            canonical_state={canonical_state:?} temp_state={temp_state:?}"
    )]
    WindowsReplacePartial {
        raw_error: u32,
        partial: WindowsReplacePartial,
        canonical: PathBuf,
        temp: PathBuf,
        canonical_state: Box<WindowsPathState>,
        temp_state: Box<WindowsPathState>,
    },
    #[cfg(windows)]
    #[error(
        "Windows seed-manifest replacement requires explicit recovery raw_error={raw_error} \
            (0x{raw_error:08x}) canonical={canonical} temp={temp} \
            canonical_state={canonical_state:?} temp_state={temp_state:?}"
    )]
    WindowsReplaceRecoveryRequired {
        raw_error: u32,
        canonical: PathBuf,
        temp: PathBuf,
        canonical_state: Box<WindowsPathState>,
        temp_state: Box<WindowsPathState>,
    },
    #[cfg(windows)]
    #[error(
        "Windows seed-manifest create-only move requires explicit recovery raw_error={raw_error} \
            (0x{raw_error:08x}) canonical={canonical} temp={temp} \
            canonical_state={canonical_state:?} temp_state={temp_state:?}"
    )]
    WindowsMoveRecoveryRequired {
        raw_error: u32,
        canonical: PathBuf,
        temp: PathBuf,
        canonical_state: Box<WindowsPathState>,
        temp_state: Box<WindowsPathState>,
    },
    #[cfg(windows)]
    #[error(
        "Windows seed-manifest namespace call succeeded but final identity validation failed \
            canonical={canonical} temp={temp} expected_source={expected_source:?} \
            final_state={final_state:?} old_destination_identity={old_destination_identity:?}"
    )]
    WindowsPostPublishIdentityConflict {
        canonical: PathBuf,
        temp: PathBuf,
        expected_source: FileIdentity,
        final_state: Box<WindowsPathState>,
        old_destination_identity: Box<Option<FileIdentity>>,
    },
}

impl SeedManifestError {
    pub(crate) fn resource_bound(
        kind: ResourceBoundKind,
        limit: usize,
        observed_at_least: usize,
    ) -> Self {
        Self::ResourceBound {
            kind,
            limit: u64::try_from(limit).unwrap_or(u64::MAX),
            observed_at_least: u64::try_from(observed_at_least).unwrap_or(u64::MAX),
        }
    }

    pub(crate) fn degraded_reason(&self) -> ManifestDegradedReason {
        match self {
            Self::BusyTimeout { .. } => ManifestDegradedReason::Busy,
            Self::LockIo { .. } => ManifestDegradedReason::LockUnavailable,
            Self::ResourceBound { kind, .. } => ManifestDegradedReason::ResourceBound(*kind),
            Self::FutureSchema { .. } => ManifestDegradedReason::FutureSchema,
            Self::Parse(_) | Self::Validation(_) | Self::BoundedRead { .. } => {
                ManifestDegradedReason::InvalidCanonical
            }
            Self::ExternalEditConflict { .. } => ManifestDegradedReason::ExternalEdit,
            Self::ReadOnlyCanonical { .. } => ManifestDegradedReason::ReadOnlyCanonical,
            Self::UnsafePath { .. } => ManifestDegradedReason::UnsafePath,
            Self::TempFile { .. }
            | Self::AtomicReplace { .. }
            | Self::Serialize(_)
            | Self::SerializedSizeMismatch { .. }
            | Self::Io { .. } => ManifestDegradedReason::PersistenceFailure,
            #[cfg(windows)]
            Self::WindowsNamespaceFailure { .. } => ManifestDegradedReason::PersistenceFailure,
            #[cfg(windows)]
            Self::WindowsReplacePartial { .. }
            | Self::WindowsReplaceRecoveryRequired { .. }
            | Self::WindowsMoveRecoveryRequired { .. } => ManifestDegradedReason::RecoveryRequired,
            #[cfg(windows)]
            Self::WindowsPostPublishIdentityConflict { .. } => {
                ManifestDegradedReason::IdentityConflict
            }
        }
    }

    pub(crate) fn diagnostic_kind(&self) -> &'static str {
        match self {
            Self::UnsafePath { .. } => "unsafe_path",
            Self::BusyTimeout { .. } => "busy_timeout",
            Self::LockIo { .. } => "lock_io",
            Self::ResourceBound { .. } => "resource_bound",
            Self::BoundedRead { .. } => "bounded_read",
            Self::Parse(_) => "parse",
            Self::Validation(_) => "validation",
            Self::FutureSchema { .. } => "future_schema",
            Self::ExternalEditConflict { .. } => "external_edit_conflict",
            Self::ReadOnlyCanonical { .. } => "read_only_canonical",
            Self::TempFile { .. } => "temp_file",
            Self::AtomicReplace { .. } => "atomic_replace",
            Self::Serialize(_) => "serialize",
            Self::SerializedSizeMismatch { .. } => "serialized_size_mismatch",
            Self::Io { .. } => "io",
            #[cfg(windows)]
            Self::WindowsNamespaceFailure { .. } => "windows_namespace_failure",
            #[cfg(windows)]
            Self::WindowsReplacePartial { .. } => "windows_replace_partial",
            #[cfg(windows)]
            Self::WindowsReplaceRecoveryRequired { .. } => "windows_replace_recovery_required",
            #[cfg(windows)]
            Self::WindowsMoveRecoveryRequired { .. } => "windows_move_recovery_required",
            #[cfg(windows)]
            Self::WindowsPostPublishIdentityConflict { .. } => {
                "windows_post_publish_identity_conflict"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManifestDegradedReason {
    Busy,
    LockUnavailable,
    InvalidCanonical,
    FutureSchema,
    ResourceBound(ResourceBoundKind),
    ExternalEdit,
    ReadOnlyCanonical,
    UnsafePath,
    PersistenceFailure,
    RecoveryRequired,
    IdentityConflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManifestRecordOutcome {
    Recorded,
    Unchanged,
    PublishedUnrecorded(ManifestDegradedReason),
}

#[cfg(windows)]
impl WindowsPathState {
    pub(crate) fn is_exact_same(&self, identity: FileIdentity, require_one_link: bool) -> bool {
        matches!(
            self,
            Self::Same {
                identity: observed,
                links,
                bytes_match: true,
                ..
            } if *observed == identity && (!require_one_link || *links == 1)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ManifestPathEncoding {
    UnixBytesHex,
    Utf8,
    WindowsUtf16Hex,
}

impl ManifestPathEncoding {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::UnixBytesHex => "unix_bytes_hex",
            Self::Utf8 => "utf8",
            Self::WindowsUtf16Hex => "windows_utf16_hex",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ManifestFileKind {
    ProjectContextTemplate,
    ReplicaConfigFile,
    /// The coding-agent catalog manifest published per project at
    /// `.ac/coding-agents/agents.json` (scope `catalog:coding-agents`).
    CodingAgentCatalog,
}

impl ManifestFileKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ProjectContextTemplate => "project_context_template",
            Self::ReplicaConfigFile => "replica_config_file",
            Self::CodingAgentCatalog => "coding_agent_catalog",
        }
    }

    pub(crate) fn is_canonical_output(self) -> bool {
        match self {
            Self::ProjectContextTemplate => true,
            Self::ReplicaConfigFile => false,
            Self::CodingAgentCatalog => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ManifestSource {
    Builtin,
    WorkspaceProfile,
    WorkspaceBase,
    MatrixProfile,
    MatrixBase,
    CatalogDefault,
}

impl ManifestSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::WorkspaceProfile => "workspace_profile",
            Self::WorkspaceBase => "workspace_base",
            Self::MatrixProfile => "matrix_profile",
            Self::MatrixBase => "matrix_base",
            Self::CatalogDefault => "catalog_default",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeedManifestWire {
    pub(crate) schema_version: u32,
    pub(crate) coverage_version: u32,
    pub(crate) coverage: Vec<String>,
    #[serde(deserialize_with = "deserialize_rows")]
    pub(crate) files: Vec<SeedManifestRowWire>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeedManifestRowWire {
    #[serde(deserialize_with = "deserialize_path_string")]
    pub(crate) path: String,
    pub(crate) path_encoding: ManifestPathEncoding,
    pub(crate) kind: ManifestFileKind,
    #[serde(deserialize_with = "deserialize_scope_string")]
    pub(crate) scope: String,
    pub(crate) source: ManifestSource,
    pub(crate) last_seeded_at: String,
}

pub(crate) fn deserialize_path_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_string(LimitedStringVisitor {
        label: "path",
        bound: ResourceBoundKind::PathBytes,
    })
}

pub(crate) fn deserialize_scope_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_string(LimitedStringVisitor {
        label: "scope",
        bound: ResourceBoundKind::ScopeBytes,
    })
}

pub(crate) struct LimitedStringVisitor {
    pub(crate) label: &'static str,
    pub(crate) bound: ResourceBoundKind,
}

impl Visitor<'_> for LimitedStringVisitor {
    type Value = String;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a {} string no longer than {} UTF-8 bytes",
            self.label, MAX_FIELD_BYTES
        )
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if value.len() > MAX_FIELD_BYTES {
            return Err(E::custom(format!(
                "{} {} bound exceeded: limit={}, observed_at_least={}",
                self.label,
                self.bound,
                MAX_FIELD_BYTES,
                value.len()
            )));
        }
        Ok(value.to_string())
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if value.len() > MAX_FIELD_BYTES {
            return Err(E::custom(format!(
                "{} {} bound exceeded: limit={}, observed_at_least={}",
                self.label,
                self.bound,
                MAX_FIELD_BYTES,
                value.len()
            )));
        }
        Ok(value)
    }
}

pub(crate) fn deserialize_rows<'de, D>(
    deserializer: D,
) -> Result<Vec<SeedManifestRowWire>, D::Error>
where
    D: Deserializer<'de>,
{
    struct RowsVisitor;

    impl<'de> Visitor<'de> for RowsVisitor {
        type Value = Vec<SeedManifestRowWire>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "at most {MAX_MANIFEST_ROWS} seed-manifest rows")
        }

        fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let capacity = sequence.size_hint().unwrap_or(0).min(MAX_MANIFEST_ROWS);
            let mut rows = Vec::with_capacity(capacity);
            while let Some(row) = sequence.next_element()? {
                if rows.len() == MAX_MANIFEST_ROWS {
                    return Err(de::Error::custom(format!(
                        "rows {} bound exceeded: limit={}, observed_at_least={}",
                        ResourceBoundKind::Rows,
                        MAX_MANIFEST_ROWS,
                        MAX_MANIFEST_ROWS + 1
                    )));
                }
                rows.push(row);
            }
            Ok(rows)
        }
    }

    deserializer.deserialize_seq(RowsVisitor)
}
