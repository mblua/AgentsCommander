use super::{
    AppSettings, IdentityReferenceCompleteProof, IdentityReferenceError,
    IdentityReferencePhysicalState, IdentityReferenceProtectedRevision, ProfileCellConfig,
};
use crate::config::coding_agents_catalog::publication as catalog_publication;
use crate::config::instance_artifacts::CODING_AGENTS_BASE_FILENAME;
use crate::filesystem::settings_sources;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) mod coordination;
mod identity;
pub(crate) mod inventory;
pub(crate) mod prepare;
mod proof;
pub(crate) mod publication;
mod read;

#[cfg(test)]
pub(crate) use coordination::read_own_source_journal;
#[cfg(test)]
pub(crate) use coordination::source_transition_effect_counts;
#[cfg(test)]
pub(crate) use coordination::source_transition_publication_counts;
#[cfg(test)]
pub(crate) use coordination::IdentityWriteLease;
#[cfg(test)]
pub(crate) use coordination::SourceLocalInventory;
#[cfg(test)]
pub(crate) use coordination::SourceLocalProgress;
#[cfg(test)]
pub(crate) use coordination::SourceReceipt;
#[cfg(test)]
pub(crate) use coordination::SourceWriteContext;
pub use identity::configuration_identity;
pub(crate) use identity::configuration_identity_debug;
#[cfg(test)]
pub(crate) use identity::identity_digest;
pub use identity::identity_persisted_name;
pub(crate) use identity::identity_violation_message;
pub(crate) use identity::pair_identity;
pub(crate) use identity::pair_identity_debug;
pub(crate) use identity::physical_identity_violations;
pub use identity::profile_identity;
pub use identity::refresh_agent_id_hashes;
pub(crate) use identity::refresh_pair_id_hashes;
pub(crate) use identity::refresh_physical_pair_id_hashes;
pub(crate) use identity::source_transition_digest;
pub(crate) use identity::validate_configuration_identity_delta;
pub use identity::validate_identity_snapshot;
#[cfg(test)]
pub(crate) use identity::validate_identity_snapshot_with_digest;
pub(crate) use identity::validate_physical_identity_delta;
pub use identity::IdentitySnapshotEntry;
pub use identity::IdentityValidationCode;
pub use identity::IdentityValidationError;
#[cfg(test)]
pub(crate) use inventory::source_inventory_digest;
#[cfg(test)]
pub(crate) use inventory::source_inventory_projection;
#[cfg(test)]
pub(crate) use inventory::SourceInventoryCapture;
#[cfg(test)]
pub(crate) use inventory::SourceInventoryInputs;
#[cfg(test)]
pub(crate) use inventory::SourceInventoryProof;
#[cfg(test)]
pub(crate) use prepare::prepare_settings_without_source_write;
#[cfg(test)]
pub(crate) use prepare::prepare_source_candidate;
#[cfg(test)]
pub(crate) use prepare::prepare_source_candidate_with_original_links;
#[cfg(test)]
pub(crate) use prepare::require_source_original_units;
#[cfg(test)]
pub(crate) use prepare::PreparedSourceCandidate;
#[cfg(test)]
pub(crate) use prepare::SourceOriginalProofAggregate;
#[cfg(test)]
pub(crate) use prepare::SOURCE_GENERAL_PROTECTED;
#[cfg(test)]
pub(crate) use publication::read_own_source_intent;
pub(crate) use read::decode_registered_raw;
pub(crate) use read::list_active_sources;
pub(crate) use read::read_source_snapshot;
pub(crate) use read::source_diagnostic;
pub(crate) use read::LegacyCompatibilityOrigin;
#[cfg(test)]
pub(crate) use read::LegacyOriginUnit;
pub(crate) use read::OriginInputs;
pub(crate) use read::RawSourceSnapshot;
pub(crate) use read::SourceReadContext;

// P01: additive source-aware contracts. These are data and pure helpers;
// none of them changes the legacy selection, settings or persistence paths.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceFamily {
    Agents,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceRole {
    Catalog,
    Registered,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceScope {
    Project,
    Instance,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    CatalogBase,
    CatalogProject,
    CatalogPersonal,
    RegisteredInstance,
}

/// The first non-empty trimmed entry of `project_paths`, else the legacy
/// `project_path` (non-empty trimmed), else `None`. Single deterministic head
/// rule, mirroring the canonical `selected_head: project_paths.first()`
/// semantics (`settings.rs`). No canonicalization: a stale raw path is reported
/// as `baseUnavailable` at read time (absent file -> unavailable, absent dir ->
/// fail-soft seed skip). Archived projects are never the primary.
pub(crate) fn primary_project_root(settings: &super::AppSettings) -> Option<PathBuf> {
    for entry in &settings.project_paths {
        let trimmed = entry.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    settings
        .project_path
        .as_deref()
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn independent_catalog_path(ac_dir: &Path, kind: SourceKind) -> Option<PathBuf> {
    match kind {
        SourceKind::CatalogBase => {
            Some(catalog_publication::catalog_dir(ac_dir).join(CODING_AGENTS_BASE_FILENAME))
        }
        SourceKind::CatalogProject => Some(catalog_publication::project_catalog_path(ac_dir)),
        SourceKind::CatalogPersonal => Some(catalog_publication::local_catalog_path(ac_dir)),
        SourceKind::RegisteredInstance => None,
    }
}

/// Logical source only. A backend resolver must derive and authorize its locator
/// and capabilities; a deserialized reference grants no filesystem authority.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceRef {
    pub family: SourceFamily,
    pub role: SourceRole,
    pub scope: SourceScope,
    pub kind: SourceKind,
    pub context_root: String,
}

/// Physical absence is distinct from every byte revision, including empty bytes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum SourceRevision {
    Bytes {
        #[serde(deserialize_with = "deserialize_source_sha256")]
        sha256: String,
    },
    Absent {},
}

pub(crate) fn deserialize_source_sha256<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let sha256 = String::deserialize(deserializer)?;
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(serde::de::Error::custom(
            "sha256 must be a full lowercase SHA256 digest",
        ));
    }
    Ok(sha256)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigurationRef {
    pub version: u32,
    pub source: SourceRef,
    pub calculated_id: String,
    #[serde(default)]
    pub requested_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_calculated_id: Option<String>,
    /// Existing local key/id, never an alternate calculated identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_entry_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSelectionTicket {
    #[serde(rename = "ref")]
    pub configuration_ref: ConfigurationRef,
    pub expected_source_revision: SourceRevision,
    pub catalog_context_revision: String,
}

/// Generic companions keep the legacy pair and complete physical CAS contract
/// owned by their existing modules, without importing profiles into settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSelectionState<LegacyPair, PhysicalRevision> {
    pub legacy_pair: LegacyPair,
    #[serde(rename = "ref")]
    pub configuration_ref: Option<ConfigurationRef>,
    pub physical_revision: PhysicalRevision,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSelectionExpectation<LegacyPair, PhysicalRevision> {
    pub legacy_pair: LegacyPair,
    #[serde(rename = "ref")]
    pub configuration_ref: Option<ConfigurationRef>,
    pub physical_revision: PhysicalRevision,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSelectionDefault<LegacyPair, PhysicalRevision> {
    pub legacy_pair: LegacyPair,
    #[serde(rename = "ref")]
    pub configuration_ref: ConfigurationRef,
    pub physical_revision: PhysicalRevision,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceAvailability {
    Available,
    Absent,
    Invalid,
    IndependentFormatRequired,
    ContextUnavailable,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceCapabilities {
    pub available_read: bool,
    pub editable_create: bool,
    pub editable_save: bool,
    pub repair_by_owner: bool,
    pub publish_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceDiagnostic {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_profile: Option<String>,
}

/// The agent model is source-owned: registered entries and catalog definitions
/// need not be converted into one another to carry an independent snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSnapshot<Agent> {
    pub source: SourceRef,
    pub revision: SourceRevision,
    pub availability: SourceAvailability,
    pub capabilities: SourceCapabilities,
    pub agents: Vec<Agent>,
    pub profiles: BTreeMap<String, BTreeMap<String, ProfileCellConfig>>,
    pub diagnostics: Vec<SourceDiagnostic>,
    pub context_revision: String,
}

// P03: compiled gate; no caller-controlled activation bypass.
pub(crate) const fn source_protocol_active() -> bool {
    false
}

/// PAIR layout belongs beside the physical identity-reference facade.
pub(crate) fn identity_reference_pair_paths(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        crate::config::config_file_path(root),
        root.join(crate::config::instance_artifacts::CONFIG_STATE_TARGET_NAME),
        root.join(crate::config::instance_artifacts::CONFIG_IDENTITY_RESERVATION_NAME),
    )
}

pub(crate) fn read_identity_reference_physical(
    path: &Path,
) -> Result<IdentityReferencePhysicalState, IdentityReferenceError> {
    crate::config::local_config_io::read_config_pair_physical(path)
}

pub(crate) fn identity_reference_protected_revision(
    tuple: &[IdentityReferencePhysicalState; 2],
) -> Result<[IdentityReferenceProtectedRevision; 2], IdentityReferenceError> {
    crate::config::local_config_io::protected_config_pair_revision(tuple)
}

pub(crate) fn execute_identity_reference_pair_guarded(
    decisions: &Path,
    state: &Path,
    reservation: &Path,
    operation_id: &str,
    validate: &dyn Fn() -> Result<(), IdentityReferenceError>,
) -> Result<(), IdentityReferenceError> {
    crate::config::local_config_io::execute_reserved_config_pair_guarded(
        decisions,
        state,
        reservation,
        operation_id,
        validate,
    )
}

pub(crate) fn verify_identity_reference_pair_guarded(
    decisions: &Path,
    state: &Path,
    reservation: &Path,
    operation_id: &str,
    plan_digest: &str,
    validate: &dyn Fn() -> Result<(), IdentityReferenceError>,
) -> Result<[IdentityReferencePhysicalState; 2], IdentityReferenceError> {
    crate::config::local_config_io::verify_reserved_config_pair_guarded(
        decisions,
        state,
        reservation,
        operation_id,
        plan_digest,
        validate,
    )
}

pub(crate) fn release_identity_reference_pair_guarded(
    decisions: &Path,
    state: &Path,
    reservation: &Path,
    proof: &IdentityReferenceCompleteProof,
    validate: &dyn Fn() -> Result<(), IdentityReferenceError>,
) -> Result<[IdentityReferencePhysicalState; 2], IdentityReferenceError> {
    crate::config::local_config_io::release_reserved_config_pair_guarded(
        decisions,
        state,
        reservation,
        proof,
        validate,
    )
}

// Dormant single-editor source primitives. C serializes internal writes;
// settings owns authorization, original inventory and the local journal.
// No legacy loader, Save endpoint or transport invokes these primitives yet.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum SourceCoordinationError {
    #[error("sourceIdentityUncertain")]
    IdentityUncertain,
    #[error("sourceBusy")]
    Busy,
    #[error("sourceTransitionPending")]
    Pending,
    #[error("staleRevision")]
    Stale,
    #[error("journalInvalid")]
    Invalid,
    #[error("notFound")]
    NotFound,
    #[error("unauthorized")]
    Unauthorized,
    #[error("sourceCoordinationIo: {0}")]
    Io(String),
}
// P02: internal readers and pure preparations. No caller publishes these
// plans yet; the existing whole-settings save remains the production boundary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SourcePreparationError {
    #[error("contextUnavailable")]
    ContextUnavailable,
    #[error("contextChanged")]
    ContextChanged,
    #[error("originUnavailable")]
    OriginUnavailable,
    #[error("legacyOriginUnresolved")]
    LegacyOriginUnresolved,
    #[error("staleRevision")]
    StaleRevision,
    #[error("sourceReadOnly")]
    ReadOnly,
    // Removing this variant also requires changing source/read.rs.
    #[allow(
        dead_code,
        reason = "kept for source/read.rs; constructed after source activation"
    )]
    #[error("independentFormatRequired")]
    IndependentFormatRequired,
    #[error("invalidSourceCandidate")]
    InvalidCandidate,
    // Constructed by the general-only preparation, which is currently test-only.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "constructed by the general-only preparation, which is test-only"
        )
    )]
    #[error("protectedSettingsField")]
    ProtectedSettingsField,
    #[error("{0}")]
    Identity(IdentityValidationError),
}

pub(crate) fn source_transition_digest_bytes(bytes: &[u8]) -> SourceRevision {
    source_bytes_revision(bytes)
}

pub(crate) fn source_bytes_revision(bytes: &[u8]) -> SourceRevision {
    use sha2::{Digest, Sha256};
    SourceRevision::Bytes {
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}

pub(crate) fn raw_entries(value: &Value, key_name: &str) -> BTreeMap<String, Value> {
    value
        .get("agents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            entry
                .get(key_name)
                .and_then(Value::as_str)
                .map(|key| (key.into(), entry.clone()))
        })
        .collect()
}

pub(crate) fn source_general_field_names() -> Vec<&'static str> {
    struct Fields<'a>(&'a mut Vec<&'static str>);
    impl<'de> serde::Deserializer<'de> for Fields<'_> {
        type Error = serde::de::value::Error;
        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            _: V,
        ) -> Result<V::Value, Self::Error> {
            Err(serde::de::Error::custom("field table only"))
        }
        fn deserialize_struct<V: serde::de::Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.extend_from_slice(fields);
            Err(serde::de::Error::custom("field table captured"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct
            map enum identifier ignored_any
        }
    }
    let mut names = Vec::new();
    let _ = AppSettings::deserialize(Fields(&mut names));
    names
}

/// Unknown evidence is not physical absence and is never a CAS precondition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OriginPhysicalInput {
    Absent,
    Bytes(Vec<u8>),
    Unknown,
}

impl OriginPhysicalInput {
    pub(crate) fn read(path: &Path) -> Self {
        match settings_sources::bytes(path) {
            Ok(bytes) => Self::Bytes(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::Absent,
            Err(_) => Self::Unknown,
        }
    }

    pub(crate) fn revision(&self) -> Option<SourceRevision> {
        match self {
            Self::Absent => Some(SourceRevision::Absent {}),
            Self::Bytes(bytes) => Some(source_bytes_revision(bytes)),
            Self::Unknown => None,
        }
    }

    pub(crate) fn value(&self) -> Option<Value> {
        match self {
            Self::Bytes(bytes) => serde_json::from_slice(bytes).ok(),
            Self::Absent | Self::Unknown => None,
        }
    }
}

// This is metadata only; original candidate bytes stay in the private Intent.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceIdentityMapping {
    pub(crate) entry_hint: String,
    pub(crate) old_calculated_id: Option<String>,
    pub(crate) new_calculated_id: Option<String>,
    pub(crate) profiles: BTreeMap<String, (Option<String>, Option<String>)>,
    pub(crate) unavailable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceDiscoveryWitness {
    pub(crate) registry: Vec<String>,
    pub(crate) parents: Vec<PathBuf>,
    pub(crate) slots: Vec<(PathBuf, bool)>,
    pub(crate) membership: Vec<(PathBuf, Vec<PathBuf>)>,
}

/// Private locators are frozen by the backend's complete authorized inventory.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceInventoryTarget {
    pub(crate) root: PathBuf,
    pub(crate) root_object: (u64, u64),
    pub(crate) decisions: PathBuf,
    pub(crate) state: PathBuf,
    pub(crate) reservation: PathBuf,
    pub(crate) before_protected: [IdentityReferenceProtectedRevision; 2],
    pub(crate) original_selections: Vec<ConfigurationRef>,
    #[serde(default)]
    pub(crate) original_physical: Option<[IdentityReferencePhysicalState; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceOriginalInventoryEvidence {
    pub(crate) discovery: SourceDiscoveryWitness,
    pub(crate) objects: Vec<(PathBuf, (u64, u64))>,
    pub(crate) source_before: IdentityReferencePhysicalState,
    pub(crate) expected_source: SourceRevision,
    pub(crate) after_source: SourceRevision,
    pub(crate) discovered: Vec<SourceDiscoveredTargetEvidence>,
    pub(crate) topology: SourceMembershipTopology,
    pub(crate) inventory_digest: String,
}

pub(crate) type SourceMembershipTarget = (PathBuf, (u64, u64), PathBuf, PathBuf, PathBuf);

/// Private, backend-validated topology; never a deserialized authority token.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceMembershipTopology {
    pub(crate) registry: Vec<String>,
    pub(crate) directories: Vec<(PathBuf, (u64, u64))>,
    pub(crate) slots: Vec<(PathBuf, bool)>,
    pub(crate) membership: Vec<(PathBuf, Vec<PathBuf>)>,
    pub(crate) targets: Vec<SourceMembershipTarget>,
    // Slot coordinate is structural: mutable selection values are excluded.
    pub(crate) links: Vec<(PathBuf, String, SourceRef, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceDiscoveredTargetEvidence {
    pub(crate) target: SourceInventoryTarget,
    pub(crate) slots: Vec<(SourceOriginalSlot, ConfigurationRef)>,
    pub(crate) affected: bool,
}

/// Backend semantic coordinate; history cannot manufacture matrix-default authority.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum SourceOriginalSlot {
    Decision,
    MatrixDefault,
    ReplicaDefault,
    HistoryKey(String),
    HistoryIndex(usize),
}

impl SourceOriginalSlot {
    pub(crate) fn stored<'a>(&self, target: &'a Value) -> Option<&'a Value> {
        match self {
            Self::Decision => target.pointer("/tooling/configurationRef"),
            Self::MatrixDefault | Self::ReplicaDefault => {
                target.pointer("/tooling/replicaSelectionDefault/configurationRef")
            }
            Self::HistoryKey(key) => target
                .get("tooling")?
                .get("codingAgents")?
                .as_object()?
                .get(key)?
                .get("configurationRef"),
            Self::HistoryIndex(index) => target
                .get("tooling")?
                .get("sourceReferences")?
                .as_array()?
                .get(*index)?
                .get("configurationRef"),
        }
    }

    pub(crate) fn coordinate(&self) -> String {
        match self {
            Self::Decision => "decision/configurationRef".into(),
            Self::MatrixDefault | Self::ReplicaDefault => {
                "decision/replicaSelectionDefault/configurationRef".into()
            }
            Self::HistoryKey(key) => format!(
                "state/codingAgents/{}/configurationRef",
                key.replace('~', "~0").replace('/', "~1")
            ),
            Self::HistoryIndex(index) => format!("state/sourceReferences/{index}/configurationRef"),
        }
    }
}
#[cfg(test)]
thread_local! {
    pub(crate) static SOURCE_FACTORY_GUARD_CUT: std::cell::Cell<(usize, Option<usize>)> =
        const { std::cell::Cell::new((0, None)) };
}

#[cfg(test)]
pub(crate) fn configure_source_factory_guard_cut(fail_at: Option<usize>) {
    SOURCE_FACTORY_GUARD_CUT.with(|state| state.set((0, fail_at)));
}

#[cfg(test)]
pub(crate) fn source_factory_guard_calls() -> usize {
    SOURCE_FACTORY_GUARD_CUT.with(|state| state.get().0)
}

#[cfg(test)]
pub(crate) fn source_factory_guard_cut() -> Result<(), IdentityReferenceError> {
    SOURCE_FACTORY_GUARD_CUT.with(|state| {
        let (count, fail_at) = state.get();
        let count = count + 1;
        if fail_at == Some(count) {
            state.set((count, None));
            return Err(IdentityReferenceError::Conflict);
        }
        state.set((count, fail_at));
        Ok(())
    })
}

#[cfg(test)]
pub(crate) fn source_factory_guard_cut_armed() -> bool {
    SOURCE_FACTORY_GUARD_CUT.with(|state| state.get().1.is_some())
}

#[cfg(test)]
pub(crate) fn source_transition_test_root() -> tempfile::TempDir {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/i2897-p03");
    std::fs::create_dir_all(&scratch).unwrap();
    tempfile::Builder::new()
        .prefix("source-transition-")
        .tempdir_in(scratch)
        .unwrap()
}

#[cfg(test)]
pub(crate) fn source_transition_test_locator(
    context: &SourceReadContext,
    source: &SourceRef,
) -> Result<PathBuf, SourcePreparationError> {
    context.locator(source)
}
