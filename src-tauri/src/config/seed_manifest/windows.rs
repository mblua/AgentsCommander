//! Windows path inspection, witness verification and owned temp cleanup.
//! On targets that are neither Unix nor Windows it holds the plain rename fallback.
//! Holds no state of its own; the guard flow lives in `guard.rs` and the native calls in
//! `crate::filesystem::seed_manifest`.

#[cfg(windows)]
use super::handles::{handle_facts, is_exact_not_found, open_regular_no_follow, OpenedRegularFile};
#[cfg(windows)]
use super::publish::stream_matches;
#[cfg(not(unix))]
use super::wire::SeedManifestError;
#[cfg(windows)]
use super::wire::{FileIdentity, WindowsPathState};
#[cfg(windows)]
use crate::filesystem::seed_manifest::{self as manifest_disk, ManifestFile as File};
#[cfg(not(unix))]
use std::path::Path;

#[cfg(windows)]
pub(crate) fn absolute_verbatim_utf16(path: &Path) -> Result<Vec<u16>, SeedManifestError> {
    use std::os::windows::ffi::OsStrExt;

    if !path.is_absolute() {
        return Err(SeedManifestError::Validation(format!(
            "Windows namespace path must be absolute: {}",
            path.display()
        )));
    }
    let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
    if units.contains(&0) {
        return Err(SeedManifestError::Validation(
            "Windows namespace path contains an interior NUL".to_string(),
        ));
    }
    let slash = u16::from(b'\\');
    let question = u16::from(b'?');
    let mut verbatim = if units.starts_with(&[slash, slash, question, slash]) {
        units
    } else if units.starts_with(&[slash, slash]) {
        let mut prefixed = "\\\\?\\UNC\\".encode_utf16().collect::<Vec<_>>();
        prefixed.extend_from_slice(&units[2..]);
        prefixed
    } else {
        let mut prefixed = "\\\\?\\".encode_utf16().collect::<Vec<_>>();
        prefixed.extend_from_slice(&units);
        prefixed
    };
    verbatim.push(0);
    Ok(verbatim)
}

#[cfg(windows)]
pub(crate) fn reopen_windows_zero_access(
    writer: &File,
    path: &Path,
) -> Result<OpenedRegularFile, SeedManifestError> {
    let file = manifest_disk::reopen_windows_zero_access(writer).map_err(|source| {
        SeedManifestError::TempFile {
            operation: "ReOpenFile zero-access witness",
            path: path.to_path_buf(),
            source,
        }
    })?;
    OpenedRegularFile::from_file(path, file)
}

#[cfg(windows)]
pub(crate) fn inspect_windows_path(
    path: &Path,
    expected_identity: FileIdentity,
    expected_bytes: &[u8],
) -> WindowsPathState {
    let file = match open_regular_no_follow(path, false, false) {
        Ok(file) => file,
        Err(error) if is_exact_not_found(&error) => return WindowsPathState::NotFound,
        Err(error) => {
            return WindowsPathState::InspectionError {
                raw_error: error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()),
            }
        }
    };
    let mut opened = match OpenedRegularFile::from_file(path, file) {
        Ok(opened) => opened,
        Err(SeedManifestError::UnsafePath { reason, .. }) => {
            return WindowsPathState::Unsafe { reason }
        }
        Err(error) => {
            return WindowsPathState::InspectionError {
                raw_error: match error {
                    SeedManifestError::Io { source, .. }
                    | SeedManifestError::TempFile { source, .. } => source
                        .raw_os_error()
                        .and_then(|raw| u32::try_from(raw).ok()),
                    _ => None,
                },
            }
        }
    };
    let bytes_match = match stream_matches(&mut opened.file, expected_bytes) {
        Ok(matches) => matches,
        Err(error) => {
            return WindowsPathState::InspectionError {
                raw_error: error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()),
            }
        }
    };
    if opened.identity == expected_identity {
        WindowsPathState::Same {
            identity: opened.identity,
            links: opened.links,
            length: opened.length,
            bytes_match,
        }
    } else {
        WindowsPathState::Different {
            identity: opened.identity,
            links: opened.links,
            length: opened.length,
            bytes_match,
        }
    }
}

#[cfg(windows)]
pub(crate) fn open_validated_windows_final(
    path: &Path,
    expected_identity: FileIdentity,
    expected_bytes: &[u8],
) -> Result<OpenedRegularFile, WindowsPathState> {
    let file = match open_regular_no_follow(path, false, false) {
        Ok(file) => file,
        Err(error) if is_exact_not_found(&error) => return Err(WindowsPathState::NotFound),
        Err(error) => {
            return Err(WindowsPathState::InspectionError {
                raw_error: error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()),
            })
        }
    };
    let mut opened = match OpenedRegularFile::from_file(path, file) {
        Ok(opened) => opened,
        Err(SeedManifestError::UnsafePath { reason, .. }) => {
            return Err(WindowsPathState::Unsafe { reason })
        }
        Err(_) => return Err(WindowsPathState::InspectionError { raw_error: None }),
    };
    let bytes_match = match stream_matches(&mut opened.file, expected_bytes) {
        Ok(matches) => matches,
        Err(error) => {
            return Err(WindowsPathState::InspectionError {
                raw_error: error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()),
            })
        }
    };
    if opened.identity != expected_identity || !bytes_match {
        return Err(WindowsPathState::Different {
            identity: opened.identity,
            links: opened.links,
            length: opened.length,
            bytes_match,
        });
    }
    Ok(opened)
}

#[cfg(windows)]
use crate::filesystem::seed_manifest::open_windows_delete_handle;

#[cfg(windows)]
pub(crate) fn cleanup_current_owned_temp(
    temp: &OpenedRegularFile,
    expected_bytes: Option<&[u8]>,
) -> Result<(), SeedManifestError> {
    cleanup_windows_temp_with_witness(temp, &temp.path, temp.identity, expected_bytes)
}

#[cfg(windows)]
pub(crate) fn cleanup_windows_temp_with_witness(
    witness: &OpenedRegularFile,
    path: &Path,
    expected_identity: FileIdentity,
    expected_bytes: Option<&[u8]>,
) -> Result<(), SeedManifestError> {
    let witness_facts =
        handle_facts(&witness.file).map_err(|source| SeedManifestError::TempFile {
            operation: "inspect current-owned temp witness",
            path: path.to_path_buf(),
            source,
        })?;
    if witness_facts.identity != expected_identity
        || !witness_facts.is_regular_file
        || witness_facts.is_reparse
    {
        return Err(SeedManifestError::UnsafePath {
            path: path.to_path_buf(),
            reason: "current-owned temp witness changed identity or type before cleanup"
                .to_string(),
        });
    }

    let delete_file =
        open_windows_delete_handle(path).map_err(|source| SeedManifestError::TempFile {
            operation: "open no-follow GENERIC_READ|DELETE cleanup handle",
            path: path.to_path_buf(),
            source,
        })?;
    let mut delete_opened = OpenedRegularFile::from_file(path, delete_file)?;
    if delete_opened.identity != expected_identity || delete_opened.links != 1 {
        return Err(SeedManifestError::UnsafePath {
            path: path.to_path_buf(),
            reason: "current-owned temp cleanup handle did not match the one-link witness"
                .to_string(),
        });
    }
    if let Some(bytes) = expected_bytes {
        if delete_opened.length != u64::try_from(bytes.len()).unwrap_or(u64::MAX)
            || !stream_matches(&mut delete_opened.file, bytes).map_err(|source| {
                SeedManifestError::TempFile {
                    operation: "verify current-owned temp bytes before handle deletion",
                    path: path.to_path_buf(),
                    source,
                }
            })?
        {
            return Err(SeedManifestError::UnsafePath {
                path: path.to_path_buf(),
                reason: "current-owned temp bytes changed before handle deletion".to_string(),
            });
        }
        let immediate = inspect_windows_path(path, expected_identity, bytes);
        if !immediate.is_exact_same(expected_identity, true) {
            return Err(SeedManifestError::UnsafePath {
                path: path.to_path_buf(),
                reason: format!(
                    "current-owned temp path changed before FileDispositionInfo: {immediate:?}"
                ),
            });
        }
    }

    manifest_disk::mark_windows_manifest_temp_deleted(&delete_opened.file).map_err(|source| {
        SeedManifestError::TempFile {
            operation: "SetFileInformationByHandle(FileDispositionInfo)",
            path: path.to_path_buf(),
            source,
        }
    })?;
    drop(delete_opened);
    Ok(())
}

#[cfg(windows)]
pub(crate) fn verify_windows_temp_has_only_unnamed_stream(
    path: &Path,
) -> Result<(), SeedManifestError> {
    let wide = absolute_verbatim_utf16(path)?;
    let ordinary = manifest_disk::manifest_temp_has_only_unnamed_stream(&wide).map_err(
        |error| match error {
            manifest_disk::ManifestStreamError::Io { operation, source } => {
                SeedManifestError::TempFile {
                    operation,
                    path: path.to_path_buf(),
                    source,
                }
            }
        },
    )?;
    if !ordinary {
        return Err(SeedManifestError::UnsafePath {
            path: path.to_path_buf(),
            reason: "manifest temp contains a named data stream".to_string(),
        });
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn atomic_publish_manifest(
    temp: &Path,
    canonical: &Path,
    _had_canonical: bool,
) -> Result<(), SeedManifestError> {
    crate::filesystem::seed_manifest::rename_manifest_temp(temp, canonical).map_err(|source| {
        SeedManifestError::AtomicReplace {
            operation: "rename",
            temp: temp.to_path_buf(),
            canonical: canonical.to_path_buf(),
            source,
        }
    })
}
