//! Activated project seed-manifest recorder.
//!
//! [`ManifestActivationToken::production`] is the sole production activation
//! constructor for supported publications and lifecycle cleanup. The historical
//! names in [`V1_COVERAGE_BOUNDARIES`] remain a stable compatibility vocabulary;
//! they are not a list of current publishers and do not imply recorder wiring.
//!
//! Coverage grew to v2 (`coding_agent_catalog` kind): an existing v1
//! manifest is upgraded IN PLACE on the first writer/reader acquire (see
//! [`ProjectSeedManifestGuard::try_upgrade_v1_to_v2`]). Supported rows and their
//! timestamps are preserved on disk, while legacy replica-config rows remain in
//! the held state but are omitted from canonical output. A v2 manifest written by
//! this build is NOT readable by an old build (writer strictness is a one-way
//! door; an old build preserves its bytes exactly).

#![allow(
    dead_code,
    reason = "dormant recorder surface kept for later activation phases"
)]

mod guard;
mod handles;
mod lifecycle;
mod path_identity;
mod publish;
mod state;
mod windows;
mod wire;

pub(crate) use self::guard::ProjectSeedManifestGuard;
use self::guard::TempInventory;
#[cfg(test)]
use self::guard::TestFilesystemHooks;
pub(crate) use self::handles::PinnedDirectory;
use self::handles::{
    classify_open_error, handle_facts, is_exact_not_found, open_regular_no_follow,
    OpenedRegularFile,
};
pub(crate) use self::lifecycle::{
    run_blocking_owned, ManifestActivationToken, ManifestLifecycleFilter,
};
#[cfg(test)]
pub(crate) use self::lifecycle::{
    BlockingTaskError, ProjectPublicationPermit, PublishedScopeBatch, V1CoverageBoundary,
    V1_COVERAGE_BOUNDARIES,
};
pub(crate) use self::path_identity::ManifestPathIdentity;
#[cfg(test)]
use self::path_identity::{encode_lower_hex_bytes, encode_lower_hex_u16};
#[cfg(unix)]
use self::publish::remove_prior_unix_temp_if_safe;
#[cfg(test)]
use self::publish::stream_matches;
use self::publish::{
    acquire_kernel_lock, is_exact_temp_name, native_name_has_temp_shape, open_or_create_lock_file,
};
#[cfg(test)]
use self::state::checked_add;
use self::state::CanonicalSnapshot;
use self::state::{
    classify_toml_parse_error, parse_manifest_bytes, read_bounded_file,
    sanitize_canonical_validation_error, serialize_state, ManifestState,
};
pub(crate) use self::state::{
    config_batch_base_serialized_len, exact_config_row_serialized_len, has_catalog_publication,
    PublishedManifestRow, CODING_AGENTS_CATALOG_REL_PATH,
};
#[cfg(test)]
use self::state::{exact_serialized_len, exact_serialized_len_with_limit};
#[cfg(all(test, windows))]
use self::windows::{absolute_verbatim_utf16, cleanup_current_owned_temp};
#[cfg(test)]
pub(crate) use self::wire::ManifestRecordOutcome;
use self::wire::{
    ManifestDegradedReason, SeedManifestWire, COVERAGE, COVERAGE_VERSION,
    SEED_MANIFEST_TEMP_PREFIX, SEED_MANIFEST_TEMP_SUFFIX,
};
#[cfg(test)]
use self::wire::{
    ManifestFileKind, ManifestPathEncoding, MANAGED_HEADER, RAW_COMPARE_BUFFER_BYTES,
    SCHEMA_VERSION,
};
pub(crate) use self::wire::{
    ManifestSource, ResourceBoundKind, SeedManifestError, MAX_FIELD_BYTES, MAX_MANIFEST_BYTES,
    MAX_MANIFEST_ROWS, SEED_MANIFEST_FILENAME, SEED_MANIFEST_LOCK_FILENAME,
};
#[cfg(all(test, windows))]
use self::wire::{
    WindowsNamespaceOperation, WindowsPathState, WindowsReplacePartial,
    WINDOWS_NAMESPACE_POWER_LOSS_DURABILITY_CLAIMED,
};
use crate::filesystem::seed_manifest as manifest_disk;
#[cfg(test)]
use chrono::{DateTime, Utc};
#[cfg(test)]
use std::fs::File;
#[cfg(all(test, windows))]
use std::fs::OpenOptions;
#[cfg(all(test, windows))]
use std::io;
#[cfg(all(test, windows))]
use std::io::Write;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;
#[cfg(test)]
use uuid::Uuid;

const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TEMP_INVENTORY_ENTRIES: usize = 4_096;
const MAX_TEMP_DIAGNOSTIC_SAMPLES: usize = 32;

/// Stage F: soft project-gate acquisition for the automatic, fail-soft
/// context and config publishers (discovery scan, session read/self-heal,
/// explicit overwrite).
///
/// It distinguishes the three frozen degraded cases in plan sections 5.2/6.1:
/// * `Held`: the gate is owned; publish and record under it.
/// * `DegradedUntracked`: a pre-contention lock capability/I-O error left no
///   guard; the target may still publish, but unrecorded.
/// * `Unavailable`: a contention timeout, post-contention lock I/O error, or an
///   unsafe/reparse/identity path; skip the operation rather than race a
///   cooperating writer or follow a substituted path.
///
/// The classification mirrors `commands::entity_creation::acquire_lifecycle_project_gate`
/// (which keeps its `Result<Option<_>, String>` shape for the error-returning
/// deletion contract); this enum form suits the fail-soft automatic publishers.
// The `Held` variant carries the full guard, so the enum is guard-sized. This is a
// transient return value that every caller matches and destructures immediately, so
// the disparity is a single stack move (identical in cost to returning the guard
// itself); boxing it would only add an allocation on the per-spawn gate-acquire path.
#[allow(
    clippy::large_enum_variant,
    reason = "Held is matched at once; boxing would add a per-spawn allocation"
)]
pub(crate) enum SoftProjectGate {
    Held(ProjectSeedManifestGuard),
    DegradedUntracked,
    Unavailable(SeedManifestError),
}

pub(crate) fn acquire_project_gate_soft(project_root: &Path) -> SoftProjectGate {
    match ProjectSeedManifestGuard::acquire(project_root) {
        Ok(guard) => SoftProjectGate::Held(guard),
        Err(
            error @ (SeedManifestError::UnsafePath { .. }
            | SeedManifestError::BusyTimeout { .. }
            | SeedManifestError::LockIo {
                saw_contention: true,
                ..
            }),
        ) => SoftProjectGate::Unavailable(error),
        // Pre-contention capability or other lock-acquisition error: preserve the
        // existing ungated behavior as untracked degradation.
        Err(_) => SoftProjectGate::DegradedUntracked,
    }
}

impl ProjectSeedManifestGuard {
    pub(crate) fn acquire(project_root: &Path) -> Result<Self, SeedManifestError> {
        Self::acquire_with_timeout(project_root, DEFAULT_LOCK_TIMEOUT)
    }

    pub(crate) fn acquire_with_timeout(
        project_root: &Path,
        timeout: Duration,
    ) -> Result<Self, SeedManifestError> {
        #[cfg(test)]
        let hooks = TestFilesystemHooks::default();
        Self::acquire_inner(
            project_root,
            timeout,
            #[cfg(test)]
            hooks,
        )
    }

    #[cfg(test)]
    pub(crate) fn acquire_with_hooks(
        project_root: &Path,
        timeout: Duration,
        hooks: TestFilesystemHooks,
    ) -> Result<Self, SeedManifestError> {
        Self::acquire_inner(project_root, timeout, hooks)
    }

    pub(crate) fn acquire_inner(
        project_root: &Path,
        timeout: Duration,
        #[cfg(test)] hooks: TestFilesystemHooks,
    ) -> Result<Self, SeedManifestError> {
        let supplied_project = PinnedDirectory::open(project_root)?;
        let canonical_project_path = manifest_disk::canonical_manifest_project(project_root)
            .map_err(|source| SeedManifestError::Io {
                operation: "canonicalize pinned project root",
                path: project_root.to_path_buf(),
                source,
            })?;
        let project = PinnedDirectory::open(&canonical_project_path)?;
        if project.identity != supplied_project.identity {
            return Err(SeedManifestError::UnsafePath {
                path: project_root.to_path_buf(),
                reason: "canonical project identity differs from the opened project handle"
                    .to_string(),
            });
        }

        let ac_path = canonical_project_path.join(crate::config::ac_root::CANONICAL_AC_ROOT_DIR);
        let ac_root = PinnedDirectory::open(&ac_path)?;
        let lock_path = ac_path.join(SEED_MANIFEST_LOCK_FILENAME);
        let started = Instant::now();
        let deadline = started.checked_add(timeout).unwrap_or(started);
        let lock_file = open_or_create_lock_file(&lock_path, deadline)?;
        let lock_identity = handle_facts(&lock_file)
            .map_err(|source| SeedManifestError::LockIo {
                path: lock_path.clone(),
                saw_contention: false,
                source,
            })?
            .identity;
        acquire_kernel_lock(&lock_file, &lock_path, started, deadline)?;

        let mut guard = Self {
            project,
            ac_root,
            lock_path,
            lock_file,
            lock_identity,
            snapshot: CanonicalSnapshot::Writable {
                raw: Vec::new(),
                state: ManifestState::default(),
                canonical: None,
            },
            locked: true,
            #[cfg(test)]
            hooks,
        };
        guard.revalidate_owner()?;
        let inventory = guard.inventory_prior_temps();
        match guard.load_canonical_snapshot() {
            Ok(snapshot) => {
                let valid_canonical = snapshot.has_valid_existing_canonical();
                guard.snapshot = snapshot;
                guard.process_prior_temp_inventory(inventory, valid_canonical);
            }
            Err(error) => {
                guard.process_prior_temp_inventory(inventory, false);
                return Err(error);
            }
        }
        // One-shot v1 -> v2 coverage upgrade. Runs after the prior-temp
        // policy evaluated the PRE-migration state, and its own temp (created
        // and renamed inside `write_canonical`, cleaned on failure) never
        // interacts with that inventory. After a successful upgrade the strict
        // parse succeeds, so the next acquire never re-enters the migration.
        guard.try_upgrade_v1_to_v2();
        Ok(guard)
    }

    pub(crate) fn load_canonical_snapshot(&self) -> Result<CanonicalSnapshot, SeedManifestError> {
        let canonical_path = self.ac_root.path.join(SEED_MANIFEST_FILENAME);
        let mut canonical = match open_regular_no_follow(&canonical_path, false, false) {
            Ok(file) => OpenedRegularFile::from_file(&canonical_path, file)?,
            Err(error) if is_exact_not_found(&error) => {
                return Ok(CanonicalSnapshot::Writable {
                    raw: Vec::new(),
                    state: ManifestState::default(),
                    canonical: None,
                });
            }
            Err(error) => {
                return Err(classify_open_error(
                    &canonical_path,
                    error,
                    "open canonical manifest",
                    false,
                ));
            }
        };

        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY;

            if canonical.attributes & FILE_ATTRIBUTE_READONLY != 0 {
                log::warn!(
                    "[seed_manifest] canonical manifest is read-only and was preserved path={}",
                    canonical_path.display()
                );
                return Ok(CanonicalSnapshot::ReadOnly {
                    reason: ManifestDegradedReason::ReadOnlyCanonical,
                    canonical: Some(canonical),
                });
            }
        }

        let raw = match read_bounded_file(
            &mut canonical.file,
            canonical.length,
            MAX_MANIFEST_BYTES,
            &canonical_path,
        ) {
            Ok(raw) => raw,
            Err(SeedManifestError::ResourceBound { .. }) => {
                return Ok(CanonicalSnapshot::ReadOnly {
                    reason: ManifestDegradedReason::ResourceBound(ResourceBoundKind::InputBytes),
                    canonical: Some(canonical),
                });
            }
            Err(error) => return Err(error),
        };
        let reopened = OpenedRegularFile::open_existing(&canonical_path, false)?;
        if reopened.identity != canonical.identity {
            return Err(SeedManifestError::UnsafePath {
                path: canonical_path,
                reason: "canonical identity changed during its bounded read".to_string(),
            });
        }
        match parse_manifest_bytes(&raw) {
            Ok(state) => Ok(CanonicalSnapshot::Writable {
                raw,
                state,
                canonical: Some(canonical),
            }),
            Err(error) => {
                let reason = error.degraded_reason();
                log::warn!(
                    "[seed_manifest] canonical manifest is preserved read-only path={} reason={:?} \
                        diagnostic_kind={}",
                    canonical_path.display(),
                    reason,
                    error.diagnostic_kind()
                );
                Ok(CanonicalSnapshot::ReadOnly {
                    reason,
                    canonical: Some(canonical),
                })
            }
        }
    }

    /// One-shot v1 -> v2 coverage upgrade, run under the held lock on
    /// the first acquire of an exact-shape v1 manifest. Deterministic and
    /// strict: the v2 state is built by SUBSTITUTION from the parsed v1 wire
    /// (`coverage_version` and the coverage list only), so every existing row
    /// check and bound runs verbatim and no timestamp is invented. Canonical
    /// output preserves supported rows and retains legacy replica-config rows
    /// only in the held state. The atomic write goes through
    /// [`Self::write_canonical`] DIRECTLY (not
    /// `persist_current_state`, whose `Unchanged` fast path and `Recorded`
    /// classification are publication semantics, not migration semantics):
    /// `verify_canonical_unchanged` stream-compares the CURRENT disk file
    /// against the retained v1 bytes under the lock, so a concurrent external
    /// edit between the re-read and the write fails the raw-conflict check.
    ///
    /// Only a `ReadOnly { reason: InvalidCanonical, canonical: Some(..) }`
    /// snapshot is migratable; every other degraded reason (`ResourceBound`,
    /// `FutureSchema`, `ExternalEdit`, `ReadOnlyCanonical`, `UnsafePath`,
    /// `PersistenceFailure`) is preserved as-is. Detection keys ONLY on the wire
    /// pre-parse, never on the sanitized message string.
    pub(crate) fn try_upgrade_v1_to_v2(&mut self) {
        let snapshot = std::mem::replace(
            &mut self.snapshot,
            CanonicalSnapshot::ReadOnly {
                reason: ManifestDegradedReason::InvalidCanonical,
                canonical: None,
            },
        );
        let mut canonical = match snapshot {
            CanonicalSnapshot::ReadOnly {
                reason: ManifestDegradedReason::InvalidCanonical,
                canonical: Some(canonical),
            } => canonical,
            other => {
                self.snapshot = other;
                return;
            }
        };
        let canonical_path = canonical.path.clone();
        let restore = |guard: &mut Self, canonical: OpenedRegularFile| {
            guard.snapshot = CanonicalSnapshot::ReadOnly {
                reason: ManifestDegradedReason::InvalidCanonical,
                canonical: Some(canonical),
            };
        };

        // b. Re-read the raw bytes from the retained handle (the ReadOnly
        // snapshot holds no raw copy; the handle stays valid under the lock).
        let raw = match read_bounded_file(
            &mut canonical.file,
            canonical.length,
            MAX_MANIFEST_BYTES,
            &canonical_path,
        ) {
            Ok(raw) => raw,
            Err(error) => {
                log::warn!(
                    "[seed_manifest] v1->v2 upgrade re-read failed path={} error={}; manifest \
                        stays preserved read-only",
                    canonical_path.display(),
                    error
                );
                restore(self, canonical);
                return;
            }
        };

        // c. Lenient pre-parse. The wire deserializers enforce the MAX_* bounds,
        // so a bound-violating v1 file fails here and stays preserved (the v2
        // strict parse would reject the same rows).
        let Some(wire) = parse_upgrade_wire(&raw, &canonical_path) else {
            restore(self, canonical);
            return;
        };

        // Exact v1 shape: schema 1, coverage 1, the exact two-item list in that
        // order, nothing else. Any other shape (including `coverage_version = 2`
        // with the old list, or a v1 file with a different list) keeps the
        // strict-invalid handling unchanged.
        const V1_COVERAGE: [&str; 2] = ["project_context_templates", "replica_config_folders"];
        if wire.schema_version != 1
            || wire.coverage_version != 1
            || wire.coverage != V1_COVERAGE.map(str::to_string).to_vec()
        {
            restore(self, canonical);
            return;
        }

        // d. Build the v2 state by SUBSTITUTION and run the existing strict
        // checks verbatim (per-row validate_row, duplicate-identity rejection,
        // mixed-source/timestamp batch checks, MAX_* bounds).
        let mut v2 = wire;
        v2.coverage_version = COVERAGE_VERSION;
        v2.coverage = COVERAGE.map(str::to_string).to_vec();
        let state = match ManifestState::from_wire(v2) {
            Ok(state) => state,
            Err(error) => {
                log::warn!(
                    "[seed_manifest] v1 manifest rows failed v2 validation path={} error={}; \
                        manifest stays preserved read-only",
                    canonical_path.display(),
                    sanitize_canonical_validation_error(error)
                );
                restore(self, canonical);
                return;
            }
        };

        // e. Serialize canonical output and write under the held lock. The held
        // state still retains every validated v1 row. `write_canonical` updates
        // the snapshot itself on success; on failure its temp is cleaned and the
        // pre-migration degraded snapshot is restored (bytes preserved exactly,
        // writer disabled, published-unrecorded).
        let bytes = match serialize_state(&state) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::warn!(
                    "[seed_manifest] v1->v2 upgrade serialize failed path={} error={}; manifest \
                        stays preserved read-only",
                    canonical_path.display(),
                    error
                );
                restore(self, canonical);
                return;
            }
        };
        self.snapshot = CanonicalSnapshot::Writable {
            raw,
            state,
            canonical: Some(canonical),
        };
        self.write_upgrade_canonical(bytes, &canonical_path);
    }

    fn write_upgrade_canonical(&mut self, bytes: Vec<u8>, canonical_path: &Path) {
        if let Err(error) = self.write_canonical(bytes) {
            log::warn!(
                "[seed_manifest] v1->v2 upgrade write failed path={} error={}; manifest stays \
                    preserved read-only",
                canonical_path.display(),
                error
            );
            self.restore_failed_upgrade_snapshot();
        }
    }

    fn restore_failed_upgrade_snapshot(&mut self) {
        let canonical = match std::mem::replace(
            &mut self.snapshot,
            CanonicalSnapshot::ReadOnly {
                reason: ManifestDegradedReason::InvalidCanonical,
                canonical: None,
            },
        ) {
            CanonicalSnapshot::Writable { canonical, .. } => canonical,
            other @ CanonicalSnapshot::ReadOnly { .. } => {
                // Unreachable: write_canonical leaves the snapshot untouched
                // on error, so it is still the Writable we just installed.
                self.snapshot = other;
                None
            }
        };
        self.snapshot = CanonicalSnapshot::ReadOnly {
            reason: ManifestDegradedReason::InvalidCanonical,
            canonical,
        };
    }

    pub(crate) fn inventory_prior_temps(&self) -> TempInventory {
        let mut inventory = TempInventory::default();
        let mut entries = match manifest_disk::manifest_temp_entries(&self.ac_root.path) {
            Ok(entries) => entries,
            Err(error) => {
                inventory.scan_truncated = true;
                inventory.scan_error = Some(error.to_string());
                return inventory;
            }
        };

        for _ in 0..MAX_TEMP_INVENTORY_ENTRIES {
            let Some(entry) = entries.next() else {
                return inventory;
            };
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    inventory.entry_errors = inventory.entry_errors.saturating_add(1);
                    continue;
                }
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                if native_name_has_temp_shape(&name) {
                    inventory.malformed_count = inventory.malformed_count.saturating_add(1);
                    inventory.malformed_native_count =
                        inventory.malformed_native_count.saturating_add(1);
                    if inventory.malformed_samples.len() < MAX_TEMP_DIAGNOSTIC_SAMPLES {
                        inventory
                            .malformed_samples
                            .push("<native-non-unicode-temp-name>".to_string());
                    }
                }
                continue;
            };
            if is_exact_temp_name(name) {
                inventory.exact_count = inventory.exact_count.saturating_add(1);
                if inventory.exact_samples.len() < MAX_TEMP_DIAGNOSTIC_SAMPLES {
                    inventory.exact_samples.push(name.to_string());
                }
                inventory.exact_names.push(name.to_string());
            } else if name.starts_with(SEED_MANIFEST_TEMP_PREFIX)
                && name.ends_with(SEED_MANIFEST_TEMP_SUFFIX)
            {
                inventory.malformed_count = inventory.malformed_count.saturating_add(1);
                if inventory.malformed_samples.len() < MAX_TEMP_DIAGNOSTIC_SAMPLES {
                    inventory.malformed_samples.push(name.to_string());
                }
            }
        }
        inventory.scan_truncated = true;
        inventory
    }

    pub(crate) fn process_prior_temp_inventory(
        &self,
        inventory: TempInventory,
        valid_canonical: bool,
    ) {
        #[cfg(not(unix))]
        let _ = valid_canonical;
        #[cfg(unix)]
        let mut removed = 0_u64;
        #[cfg(unix)]
        let mut preserved = inventory.exact_count;
        #[cfg(not(unix))]
        let removed = 0_u64;
        #[cfg(not(unix))]
        let preserved = inventory.exact_count;

        #[cfg(unix)]
        if valid_canonical
            && !inventory.scan_truncated
            && inventory.scan_error.is_none()
            && inventory.entry_errors == 0
        {
            for name in &inventory.exact_names {
                let path = self.ac_root.path.join(name);
                if remove_prior_unix_temp_if_safe(&path).is_ok() {
                    removed = removed.saturating_add(1);
                    preserved = preserved.saturating_sub(1);
                }
            }
        }

        if inventory.exact_count == 0
            && inventory.malformed_count == 0
            && inventory.entry_errors == 0
            && !inventory.scan_truncated
            && inventory.scan_error.is_none()
        {
            return;
        }

        #[cfg(windows)]
        let policy = "WindowsPriorTempRecoveryCandidate";
        #[cfg(unix)]
        let policy = if valid_canonical
            && !inventory.scan_truncated
            && inventory.scan_error.is_none()
            && inventory.entry_errors == 0
        {
            "UnixValidCanonicalIdentityProof"
        } else {
            "UnixPreserveAmbiguousPriorTemp"
        };
        #[cfg(not(any(unix, windows)))]
        let policy = "UnsupportedPlatformPreservePriorTemp";

        #[cfg(test)]
        if let Some(hook) = &self.hooks.on_prior_temp_diagnostic {
            hook(&inventory);
        }

        log::warn!(
            "[seed_manifest] bounded prior-temp inventory root={} policy={} exact={} malformed={} \
                malformed_native={} removed={} preserved={} entry_errors={} scan_truncated={} \
                scan_error={:?} exact_samples={:?} malformed_samples={:?}",
            self.ac_root.path.display(),
            policy,
            inventory.exact_count,
            inventory.malformed_count,
            inventory.malformed_native_count,
            removed,
            preserved,
            inventory.entry_errors,
            inventory.scan_truncated,
            inventory.scan_error,
            inventory.exact_samples,
            inventory.malformed_samples
        );
    }
}

/// Pre-parses upgrade bytes while preserving the read-only skip diagnostics.
fn parse_upgrade_wire(raw: &[u8], canonical_path: &Path) -> Option<SeedManifestWire> {
    let text = match std::str::from_utf8(raw) {
        Ok(text) => text,
        Err(error) => {
            log::warn!(
                "[seed_manifest] v1->v2 upgrade skipped: manifest is not UTF-8 at byte offset \
                    {} path={}; manifest stays preserved read-only",
                error.valid_up_to(),
                canonical_path.display()
            );
            return None;
        }
    };
    match toml::from_str::<SeedManifestWire>(text) {
        Ok(wire) => Some(wire),
        Err(error) => {
            log::warn!(
                "[seed_manifest] v1->v2 upgrade skipped path={} error={}; manifest stays \
                    preserved read-only",
                canonical_path.display(),
                classify_toml_parse_error(error)
            );
            None
        }
    }
}

#[cfg(test)]
mod tests;
