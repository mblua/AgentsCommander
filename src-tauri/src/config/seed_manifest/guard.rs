//! Per-project seed-manifest guard: the locked owner of one project's manifest file.
//! Holds the lock and owner pins, verifies writes and publishes the canonical file.
//! Acquisition and upgrades live in `seed_manifest.rs`.

use super::handles::{
    classify_open_error, handle_facts, is_exact_not_found, open_regular_no_follow,
    OpenedRegularFile, PinnedDirectory, PinnedOwnerChain,
};
#[cfg(unix)]
use super::publish::atomic_publish_manifest;
#[cfg(not(windows))]
use super::publish::cleanup_current_owned_temp;
use super::publish::{stream_matches, verify_temp_path};
use super::state::{serialize_state, CanonicalSnapshot};
#[cfg(not(any(unix, windows)))]
use super::windows::atomic_publish_manifest;
#[cfg(windows)]
use super::windows::{
    absolute_verbatim_utf16, cleanup_current_owned_temp, cleanup_windows_temp_with_witness,
    inspect_windows_path, open_validated_windows_final, reopen_windows_zero_access,
    verify_windows_temp_has_only_unnamed_stream,
};
use super::wire::{
    FileIdentity, ManifestRecordOutcome, SeedManifestError, SEED_MANIFEST_FILENAME,
    SEED_MANIFEST_TEMP_PREFIX, SEED_MANIFEST_TEMP_SUFFIX,
};
#[cfg(windows)]
use super::wire::{WindowsNamespaceOperation, WindowsPathState, WindowsReplacePartial};
#[cfg(windows)]
use crate::filesystem::seed_manifest as manifest_disk;
use crate::filesystem::seed_manifest::ManifestFile as File;
use std::fmt;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Default)]
pub(crate) struct TempInventory {
    pub(crate) exact_names: Vec<String>,
    pub(crate) exact_count: u64,
    pub(crate) malformed_count: u64,
    pub(crate) malformed_native_count: u64,
    pub(crate) exact_samples: Vec<String>,
    pub(crate) malformed_samples: Vec<String>,
    pub(crate) entry_errors: u64,
    pub(crate) scan_truncated: bool,
    pub(crate) scan_error: Option<String>,
}

#[cfg(test)]
pub(crate) type TestPathHook = std::sync::Arc<dyn Fn(&Path) + Send + Sync>;

#[cfg(test)]
pub(crate) type TestTempInventoryHook = std::sync::Arc<dyn Fn(&TempInventory) + Send + Sync>;

#[cfg(all(test, windows))]
pub(crate) type TestWindowsNamespaceHook = std::sync::Arc<
    dyn Fn(WindowsNamespaceOperation, &Path, &Path) -> Result<(), u32> + Send + Sync,
>;

#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct TestFilesystemHooks {
    pub(crate) before_temp_validation: Option<TestPathHook>,
    pub(crate) before_raw_conflict_check: Option<TestPathHook>,
    pub(crate) on_prior_temp_diagnostic: Option<TestTempInventoryHook>,
    #[cfg(windows)]
    pub(crate) windows_namespace_call: Option<TestWindowsNamespaceHook>,
}

pub(crate) struct ProjectSeedManifestGuard {
    pub(crate) project: PinnedDirectory,
    pub(crate) ac_root: PinnedDirectory,
    pub(crate) lock_path: PathBuf,
    pub(crate) lock_file: File,
    pub(crate) lock_identity: FileIdentity,
    pub(crate) snapshot: CanonicalSnapshot,
    pub(crate) locked: bool,
    #[cfg(test)]
    pub(crate) hooks: TestFilesystemHooks,
}

impl fmt::Debug for ProjectSeedManifestGuard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectSeedManifestGuard")
            .field("project", &self.project.path)
            .field("ac_root", &self.ac_root.path)
            .field("lock_path", &self.lock_path)
            .field("locked", &self.locked)
            .field("snapshot", &self.snapshot)
            .finish()
    }
}

impl ProjectSeedManifestGuard {
    #[cfg(test)]
    pub(crate) fn gate_waiters_under(project_root: &Path) -> usize {
        super::publish::gate_waiters_under(project_root)
    }

    pub(crate) fn ac_root(&self) -> &Path {
        &self.ac_root.path
    }

    pub(crate) fn revalidate_owner(&self) -> Result<(), SeedManifestError> {
        self.project.revalidate()?;
        self.ac_root.revalidate()?;
        let reopened = OpenedRegularFile::open_existing_lock(&self.lock_path)?;
        if reopened.identity != self.lock_identity {
            return Err(SeedManifestError::UnsafePath {
                path: self.lock_path.clone(),
                reason: "lock-file identity changed while its original handle remained locked"
                    .to_string(),
            });
        }
        Ok(())
    }

    pub(crate) fn pin_owner_chain_from_ac(
        &self,
        relative: &Path,
    ) -> Result<PinnedOwnerChain, SeedManifestError> {
        if relative.is_absolute() {
            return Err(SeedManifestError::Validation(format!(
                "owner chain must be relative to .ac: {}",
                relative.display()
            )));
        }
        self.revalidate_owner()?;
        let mut path = self.ac_root.path.clone();
        let mut directories = Vec::new();
        for component in relative.components() {
            let Component::Normal(component) = component else {
                return Err(SeedManifestError::Validation(format!(
                    "owner chain contains a non-normal component: {}",
                    relative.display()
                )));
            };
            path.push(component);
            directories.push(PinnedDirectory::open(&path)?);
        }
        let chain = PinnedOwnerChain { directories };
        self.revalidate_owner()?;
        chain.revalidate()?;
        Ok(chain)
    }

    pub(crate) fn release(mut self) {
        self.unlock_explicitly();
    }

    pub(crate) fn unlock_explicitly(&mut self) {
        if !self.locked {
            return;
        }
        if let Err(error) = File::unlock(&self.lock_file) {
            log::warn!(
                "[seed_manifest] explicit unlock failed path={} error={}",
                self.lock_path.display(),
                error
            );
        }
        self.locked = false;
    }

    pub(crate) fn persist_current_state(
        &mut self,
    ) -> Result<ManifestRecordOutcome, SeedManifestError> {
        let (bytes, current_raw, empty_absent) = match &self.snapshot {
            CanonicalSnapshot::Writable {
                raw,
                state,
                canonical,
            } => (
                serialize_state(state)?,
                raw.as_slice(),
                state.rows.is_empty() && canonical.is_none(),
            ),
            CanonicalSnapshot::ReadOnly { reason, .. } => {
                return Ok(ManifestRecordOutcome::PublishedUnrecorded(*reason));
            }
        };
        if empty_absent || bytes == current_raw {
            return Ok(ManifestRecordOutcome::Unchanged);
        }
        self.write_canonical(bytes)?;
        Ok(ManifestRecordOutcome::Recorded)
    }

    pub(crate) fn write_canonical(&mut self, bytes: Vec<u8>) -> Result<(), SeedManifestError> {
        self.revalidate_owner()?;
        let canonical_path = self.ac_root.path.join(SEED_MANIFEST_FILENAME);
        let temp_path = self.unique_temp_path();
        let mut temp = OpenedRegularFile::create_new(&temp_path)?;
        let write_result = temp
            .file
            .write_all(&bytes)
            .and_then(|()| temp.file.flush())
            .and_then(|()| temp.file.sync_all());
        if let Err(source) = write_result {
            self.cleanup_owned_temp(&temp, None);
            return Err(SeedManifestError::TempFile {
                operation: "write-flush-sync",
                path: temp_path,
                source,
            });
        }
        if let Err(error) = temp.refresh_facts() {
            self.cleanup_owned_temp(&temp, None);
            return Err(error);
        }

        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_temp_validation {
            hook(&temp_path);
        }

        if let Err(error) = verify_temp_path(&temp_path, &temp, &bytes) {
            self.cleanup_owned_temp(&temp, Some(&bytes));
            return Err(error);
        }
        if let Err(error) = self.revalidate_owner() {
            self.cleanup_owned_temp(&temp, Some(&bytes));
            return Err(error);
        }

        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_raw_conflict_check {
            hook(&canonical_path);
        }

        if let Err(error) = self.verify_canonical_unchanged(&canonical_path) {
            self.cleanup_owned_temp(&temp, Some(&bytes));
            return Err(error);
        }

        #[cfg(windows)]
        let published = self.publish_windows_temp(temp, &canonical_path, &bytes)?;

        #[cfg(not(windows))]
        let published = {
            let had_canonical = matches!(
                self.snapshot,
                CanonicalSnapshot::Writable {
                    canonical: Some(_),
                    ..
                }
            );
            if let Err(error) = atomic_publish_manifest(&temp_path, &canonical_path, had_canonical)
            {
                self.cleanup_owned_temp(&temp, Some(&bytes));
                return Err(error);
            }

            #[cfg(unix)]
            if let Err(error) = self.ac_root.file.sync_all() {
                log::warn!(
                    "[seed_manifest] parent-directory sync failed after canonical replace root={} \
                        error={}",
                    self.ac_root.path.display(),
                    error
                );
            }

            temp.path = canonical_path.clone();
            temp.length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            temp
        };
        match &mut self.snapshot {
            CanonicalSnapshot::Writable { raw, canonical, .. } => {
                *raw = bytes;
                *canonical = Some(published);
            }
            CanonicalSnapshot::ReadOnly { .. } => {
                return Err(SeedManifestError::Validation(
                    "read-only manifest unexpectedly reached the atomic writer".to_string(),
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn verify_canonical_unchanged(
        &self,
        canonical_path: &Path,
    ) -> Result<(), SeedManifestError> {
        let (expected_raw, expected_identity) = match &self.snapshot {
            CanonicalSnapshot::Writable { raw, canonical, .. } => {
                if let Some(canonical) = canonical {
                    let facts =
                        handle_facts(&canonical.file).map_err(|source| SeedManifestError::Io {
                            operation: "reinspect retained canonical handle",
                            path: canonical_path.to_path_buf(),
                            source,
                        })?;
                    if facts.identity != canonical.identity
                        || !facts.is_regular_file
                        || facts.is_reparse
                    {
                        return Err(SeedManifestError::ExternalEditConflict {
                            path: canonical_path.to_path_buf(),
                        });
                    }
                }
                (raw.as_slice(), canonical.as_ref().map(|file| file.identity))
            }
            CanonicalSnapshot::ReadOnly { .. } => {
                return Err(SeedManifestError::Validation(
                    "read-only manifest cannot perform a raw conflict check".to_string(),
                ));
            }
        };

        match open_regular_no_follow(canonical_path, false, false) {
            Ok(file) => {
                let mut reopened = OpenedRegularFile::from_file(canonical_path, file)?;
                if expected_identity != Some(reopened.identity)
                    || !stream_matches(&mut reopened.file, expected_raw).map_err(|source| {
                        SeedManifestError::Io {
                            operation: "stream canonical conflict comparison",
                            path: canonical_path.to_path_buf(),
                            source,
                        }
                    })?
                {
                    return Err(SeedManifestError::ExternalEditConflict {
                        path: canonical_path.to_path_buf(),
                    });
                }
                Ok(())
            }
            Err(error) if is_exact_not_found(&error) && expected_identity.is_none() => Ok(()),
            Err(error) if is_exact_not_found(&error) => {
                Err(SeedManifestError::ExternalEditConflict {
                    path: canonical_path.to_path_buf(),
                })
            }
            Err(error) => Err(classify_open_error(
                canonical_path,
                error,
                "reopen canonical manifest for raw conflict comparison",
                false,
            )),
        }
    }

    pub(crate) fn unique_temp_path(&self) -> PathBuf {
        self.ac_root.path.join(format!(
            "{SEED_MANIFEST_TEMP_PREFIX}{}{SEED_MANIFEST_TEMP_SUFFIX}",
            Uuid::new_v4().hyphenated()
        ))
    }

    #[expect(
        clippy::unused_self,
        reason = "API del guard existente para cleanup con ownership; conservar interfaz y \
            flujo/diagnósticos sin rediseñar."
    )]
    pub(crate) fn cleanup_owned_temp(
        &self,
        temp: &OpenedRegularFile,
        expected_bytes: Option<&[u8]>,
    ) {
        if let Err(error) = cleanup_current_owned_temp(temp, expected_bytes) {
            log::warn!(
                "[seed_manifest] owned temp cleanup left path={} error={}",
                temp.path.display(),
                error
            );
        }
    }
}

impl Drop for ProjectSeedManifestGuard {
    fn drop(&mut self) {
        self.unlock_explicitly();
    }
}

#[cfg(windows)]
struct WindowsPublicationFailure<'a> {
    operation: WindowsNamespaceOperation,
    raw_error: u32,
    canonical_path: &'a Path,
    temp_path: std::path::PathBuf,
    source_identity: FileIdentity,
    destination_identity: Option<FileIdentity>,
    source_witness: &'a OpenedRegularFile,
    bytes: &'a [u8],
    canonical_state: WindowsPathState,
    temp_state: WindowsPathState,
}

#[cfg(windows)]
impl WindowsPublicationFailure<'_> {
    fn recover(self) -> Result<OpenedRegularFile, SeedManifestError> {
        match self.operation {
            WindowsNamespaceOperation::MoveFileEx => self.recover_move_file_ex(),
            WindowsNamespaceOperation::ReplaceFile => self.recover_replace_file(),
        }
    }

    fn recover_move_file_ex(self) -> Result<OpenedRegularFile, SeedManifestError> {
        let Self {
            operation,
            raw_error,
            canonical_path,
            temp_path,
            source_identity,
            source_witness,
            bytes,
            canonical_state,
            temp_state,
            ..
        } = self;
        if matches!(canonical_state, WindowsPathState::NotFound)
            && temp_state.is_exact_same(source_identity, true)
        {
            if let Err(cleanup_error) = cleanup_windows_temp_with_witness(
                source_witness,
                &temp_path,
                source_identity,
                Some(bytes),
            ) {
                log::warn!(
                    "[seed_manifest] Windows current-owned temp cleanup failed \
                        after MoveFileExW raw_error={} path={} cleanup_error={}",
                    raw_error,
                    temp_path.display(),
                    cleanup_error
                );
            }
            Err(SeedManifestError::WindowsNamespaceFailure {
                operation,
                raw_error,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            })
        } else {
            Err(SeedManifestError::WindowsMoveRecoveryRequired {
                raw_error,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            })
        }
    }

    fn recover_replace_file(self) -> Result<OpenedRegularFile, SeedManifestError> {
        use windows_sys::Win32::Foundation::{
            ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
            ERROR_UNABLE_TO_REMOVE_REPLACED,
        };

        let Self {
            operation,
            raw_error,
            canonical_path,
            temp_path,
            source_identity,
            destination_identity,
            source_witness,
            bytes,
            canonical_state,
            temp_state,
        } = self;
        if raw_error == ERROR_UNABLE_TO_MOVE_REPLACEMENT {
            return Err(SeedManifestError::WindowsReplacePartial {
                raw_error,
                partial: WindowsReplacePartial::CanonicalRemovedReplacementAtTemp,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            });
        }
        if raw_error == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 {
            return Err(SeedManifestError::WindowsReplacePartial {
                raw_error,
                partial: WindowsReplacePartial::ReplacementEnrichedOldDestinationRenamed,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            });
        }

        let stable_destination = destination_identity
            .is_some_and(|identity| canonical_state.is_exact_same(identity, false));
        let stable_source = temp_state.is_exact_same(source_identity, true);
        if stable_destination && stable_source {
            if let Err(cleanup_error) = cleanup_windows_temp_with_witness(
                source_witness,
                &temp_path,
                source_identity,
                Some(bytes),
            ) {
                log::warn!(
                    "[seed_manifest] Windows current-owned temp cleanup failed \
                        after ReplaceFileW raw_error={} path={} cleanup_error={}",
                    raw_error,
                    temp_path.display(),
                    cleanup_error
                );
            }
            Err(SeedManifestError::WindowsNamespaceFailure {
                operation,
                raw_error,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            })
        } else {
            if raw_error == ERROR_UNABLE_TO_REMOVE_REPLACED {
                log::warn!(
                    "[seed_manifest] ReplaceFileW error 1175 contradicted the \
                        documented stable-name state; preserving all observed names"
                );
            }
            Err(SeedManifestError::WindowsReplaceRecoveryRequired {
                raw_error,
                canonical: canonical_path.to_path_buf(),
                temp: temp_path,
                canonical_state: Box::new(canonical_state),
                temp_state: Box::new(temp_state),
            })
        }
    }
}

#[cfg(windows)]
impl ProjectSeedManifestGuard {
    pub(crate) fn publish_windows_temp(
        &self,
        temp: OpenedRegularFile,
        canonical_path: &Path,
        bytes: &[u8],
    ) -> Result<OpenedRegularFile, SeedManifestError> {
        let source_identity = temp.identity;
        let temp_path = temp.path.clone();
        let source_witness = self.windows_temp_witness(&temp, canonical_path, bytes)?;

        drop(temp);

        let final_temp_state = inspect_windows_path(&temp_path, source_identity, bytes);
        if !final_temp_state.is_exact_same(source_identity, true) {
            return Err(SeedManifestError::UnsafePath {
                path: temp_path,
                reason: format!(
                    "temp path failed the final writer-closed identity probe: {final_temp_state:?}"
                ),
            });
        }
        self.revalidate_owner()?;
        self.verify_canonical_unchanged(canonical_path)?;
        let temp_wide = absolute_verbatim_utf16(&temp_path)?;
        let canonical_wide = absolute_verbatim_utf16(canonical_path)?;

        let (operation, destination_identity, destination_raw) = match &self.snapshot {
            CanonicalSnapshot::Writable {
                raw,
                canonical: Some(canonical),
                ..
            } => (
                WindowsNamespaceOperation::ReplaceFile,
                Some(canonical.identity),
                Some(raw.as_slice()),
            ),
            CanonicalSnapshot::Writable {
                canonical: None, ..
            } => (WindowsNamespaceOperation::MoveFileEx, None, None),
            CanonicalSnapshot::ReadOnly { .. } => {
                return Err(SeedManifestError::Validation(
                    "read-only snapshot reached the Windows namespace writer".to_string(),
                ));
            }
        };

        let namespace_result = self.call_windows_namespace(
            operation,
            &temp_path,
            canonical_path,
            &temp_wide,
            &canonical_wide,
        );
        match namespace_result {
            Ok(()) => self.validate_windows_publication(
                canonical_path,
                temp_path,
                source_identity,
                bytes,
                destination_identity,
            ),
            Err(raw_error) => {
                let canonical_state = match (destination_identity, destination_raw) {
                    (Some(identity), Some(raw)) => {
                        inspect_windows_path(canonical_path, identity, raw)
                    }
                    _ => inspect_windows_path(canonical_path, source_identity, bytes),
                };
                let temp_state = inspect_windows_path(&temp_path, source_identity, bytes);
                log::warn!(
                    "[seed_manifest] Windows namespace failure operation={:?} raw_error={} \
                        raw_error_hex=0x{:08x} canonical={} temp={} backup=NULL ac_identity={:?} \
                        lock_identity={:?} source_identity={:?} destination_identity={:?} \
                        destination_handle_live={} canonical_state={:?} temp_state={:?}",
                    operation,
                    raw_error,
                    raw_error,
                    canonical_path.display(),
                    temp_path.display(),
                    self.ac_root.identity,
                    self.lock_identity,
                    source_identity,
                    destination_identity,
                    destination_identity.is_some(),
                    canonical_state,
                    temp_state
                );

                WindowsPublicationFailure {
                    operation,
                    raw_error,
                    canonical_path,
                    temp_path,
                    source_identity,
                    destination_identity,
                    source_witness: &source_witness,
                    bytes,
                    canonical_state,
                    temp_state,
                }
                .recover()
            }
        }
    }

    fn windows_temp_witness(
        &self,
        temp: &OpenedRegularFile,
        canonical_path: &Path,
        bytes: &[u8],
    ) -> Result<OpenedRegularFile, SeedManifestError> {
        if temp.identity.volume != self.ac_root.identity.volume
            || temp.path.parent() != Some(self.ac_root.path.as_path())
            || canonical_path.parent() != Some(self.ac_root.path.as_path())
        {
            self.cleanup_owned_temp(temp, Some(bytes));
            return Err(SeedManifestError::UnsafePath {
                path: temp.path.clone(),
                reason: "manifest temp and canonical must share the pinned .ac parent and volume"
                    .to_string(),
            });
        }
        verify_windows_temp_has_only_unnamed_stream(&temp.path)?;

        let source_witness = match reopen_windows_zero_access(&temp.file, &temp.path) {
            Ok(witness) => witness,
            Err(error) => {
                self.cleanup_owned_temp(temp, Some(bytes));
                return Err(error);
            }
        };
        if source_witness.identity != temp.identity
            || source_witness.length != temp.length
            || source_witness.links != 1
        {
            self.cleanup_owned_temp(temp, Some(bytes));
            return Err(SeedManifestError::UnsafePath {
                path: temp.path.clone(),
                reason: "zero-access ReOpenFile witness does not match the flushed temp"
                    .to_string(),
            });
        }

        Ok(source_witness)
    }

    fn validate_windows_publication(
        &self,
        canonical_path: &Path,
        temp_path: std::path::PathBuf,
        source_identity: FileIdentity,
        bytes: &[u8],
        destination_identity: Option<FileIdentity>,
    ) -> Result<OpenedRegularFile, SeedManifestError> {
        let final_file = match open_validated_windows_final(canonical_path, source_identity, bytes)
        {
            Ok(file) => file,
            Err(final_state) => {
                return Err(SeedManifestError::WindowsPostPublishIdentityConflict {
                    canonical: canonical_path.to_path_buf(),
                    temp: temp_path,
                    expected_source: source_identity,
                    final_state: Box::new(final_state),
                    old_destination_identity: Box::new(destination_identity),
                });
            }
        };

        if let Some(expected_destination) = destination_identity {
            let destination_facts_result = match &self.snapshot {
                CanonicalSnapshot::Writable {
                    canonical: Some(canonical),
                    ..
                } => handle_facts(&canonical.file),
                _ => {
                    return Err(SeedManifestError::WindowsPostPublishIdentityConflict {
                        canonical: canonical_path.to_path_buf(),
                        temp: temp_path,
                        expected_source: source_identity,
                        final_state: Box::new(WindowsPathState::Same {
                            identity: final_file.identity,
                            links: final_file.links,
                            length: final_file.length,
                            bytes_match: true,
                        }),
                        old_destination_identity: Box::new(Some(expected_destination)),
                    })
                }
            };
            let destination_facts = destination_facts_result.map_err(|_| {
                SeedManifestError::WindowsPostPublishIdentityConflict {
                    canonical: canonical_path.to_path_buf(),
                    temp: temp_path.clone(),
                    expected_source: source_identity,
                    final_state: Box::new(WindowsPathState::Same {
                        identity: final_file.identity,
                        links: final_file.links,
                        length: final_file.length,
                        bytes_match: true,
                    }),
                    old_destination_identity: Box::new(Some(expected_destination)),
                }
            })?;
            if destination_facts.identity != expected_destination
                || !destination_facts.is_regular_file
                || destination_facts.is_reparse
            {
                return Err(SeedManifestError::WindowsPostPublishIdentityConflict {
                    canonical: canonical_path.to_path_buf(),
                    temp: temp_path,
                    expected_source: source_identity,
                    final_state: Box::new(WindowsPathState::Same {
                        identity: final_file.identity,
                        links: final_file.links,
                        length: final_file.length,
                        bytes_match: true,
                    }),
                    old_destination_identity: Box::new(Some(expected_destination)),
                });
            }
        }
        Ok(final_file)
    }

    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "self ofrece hook Windows compilación de pruebas; preservar misma llamada \
                nativa en producción."
        )
    )]
    pub(crate) fn call_windows_namespace(
        &self,
        operation: WindowsNamespaceOperation,
        _temp: &Path,
        _canonical: &Path,
        temp_wide: &[u16],
        canonical_wide: &[u16],
    ) -> Result<(), u32> {
        #[cfg(test)]
        if let Some(hook) = &self.hooks.windows_namespace_call {
            return hook(operation, _temp, _canonical);
        }

        manifest_disk::publish_windows_manifest_namespace(
            matches!(operation, WindowsNamespaceOperation::ReplaceFile),
            temp_wide,
            canonical_wide,
        )
    }
}
