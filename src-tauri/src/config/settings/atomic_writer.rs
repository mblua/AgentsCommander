//! Low-level atomic settings file writes and op-id sequencing.
//! Includes verified temp-file publication and component JSON serialization; excludes read bounds.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

#[cfg(test)]
use super::project_path::project_migration_error;
use super::save_error::{
    SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveReason, SettingsSaveStage,
};
use crate::config::instance_artifacts::SETTINGS_FILE_NAME;
use crate::filesystem::settings_file;
use serde_json::Value;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Counter feeding the per-call unique temp filename for settings saves.
/// Combined with the PID it makes `settings.json.<pid>.<op_id>.tmp` distinct from
/// any concurrent cross-process save (GUI startup, CLI verbs, closing flush) and
/// from any leftover temp written by a prior crashed run. Mirrors
/// `sessions_persistence::SAVE_OP_ID` (`sessions_persistence.rs:47`); a separate
/// counter so the two can be reasoned about independently in diagnostics.
static SAVE_OP_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) fn next_settings_save_op_id() -> u64 {
    SAVE_OP_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    pub(crate) static PROJECT_MIGRATION_ATOMIC_FAULT: std::cell::RefCell<
        Option<(PathBuf, SettingsSaveStage)>,
    > = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn project_atomic_checkpoint(
    path: &Path,
    stage: SettingsSaveStage,
) -> Result<(), SettingsSaveError> {
    PROJECT_MIGRATION_ATOMIC_FAULT.with(|slot| {
        if slot
            .borrow()
            .as_ref()
            .is_some_and(|(target, point)| target == path && *point == stage)
        {
            Err(project_migration_error(
                path,
                stage,
                "injected migration atomic failure",
            ))
        } else {
            Ok(())
        }
    })
}

/// Atomic tmp+rename writer over an already-built JSON `Value`. Shared by
/// the raw and the project-aware writers. Preserves the unique-temp +
/// `rename_with_retry` behavior. The temp IS fsynced
/// (`temporary.sync_all()`), and the parent directory is fsynced on unix after
/// the rename. The caller owns backup rotation of the returned bytes.
pub(crate) fn write_value_atomic(value: &Value, path: &Path) -> Result<Vec<u8>, SettingsSaveError> {
    write_value_atomic_labeled(value, path, path)
}

pub(crate) fn write_value_atomic_labeled(
    value: &Value,
    path: &Path,
    label: &Path,
) -> Result<Vec<u8>, SettingsSaveError> {
    let dir = prepare_atomic_target(path)?;
    let json = serialize_settings_value(value, path)?;
    let tmp_path = atomic_temp_path(path, dir);
    let result: Result<(), SettingsSaveError> = (|| {
        write_verified_temporary(path, &tmp_path, &json)?;
        replace_and_verify_target(path, dir, &tmp_path, &json)
    })();
    if result.is_err() && settings_file::settings_path_exists(&tmp_path) {
        let _ = settings_file::remove_settings_temporary(&tmp_path);
    }
    result?;

    log::debug!("Saved settings to {label:?}");
    Ok(json)
}

fn prepare_atomic_target(path: &Path) -> Result<&Path, SettingsSaveError> {
    let dir = path.parent().ok_or_else(|| {
        SettingsSaveError::semantic(
            SettingsSaveStage::PrepareTarget,
            path,
            None,
            SettingsSaveReason::MissingParentDirectory,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    settings_file::ensure_settings_directory(dir).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::PrepareTarget,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    crate::path_identity::verify_component_chain(dir).map_err(|_| {
        SettingsSaveError::semantic(
            SettingsSaveStage::PrepareTarget,
            path,
            None,
            SettingsSaveReason::TargetIdentityRejected,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    match settings_file::settings_path_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() {
                return Err(SettingsSaveError::semantic(
                    SettingsSaveStage::PrepareTarget,
                    path,
                    None,
                    SettingsSaveReason::TargetNotRegularFile,
                    SettingsSaveLegacyOutward::SettingsSaveFailed,
                ));
            }
            crate::path_identity::verify_regular_file(path).map_err(|_| {
                SettingsSaveError::semantic(
                    SettingsSaveStage::PrepareTarget,
                    path,
                    None,
                    SettingsSaveReason::TargetIdentityRejected,
                    SettingsSaveLegacyOutward::SettingsSaveFailed,
                )
            })?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(SettingsSaveError::io(
                SettingsSaveStage::PrepareTarget,
                path,
                None,
                source,
                SettingsSaveLegacyOutward::SettingsSaveFailed,
            ));
        }
    }
    Ok(dir)
}

fn serialize_settings_value(value: &Value, path: &Path) -> Result<Vec<u8>, SettingsSaveError> {
    let json = serde_json::to_vec_pretty(value).map_err(|source| {
        SettingsSaveError::json(
            SettingsSaveStage::Serialize,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    if json.len() > 16 * 1024 * 1024 {
        return Err(SettingsSaveError::semantic(
            SettingsSaveStage::Serialize,
            path,
            None,
            SettingsSaveReason::SerializedPayloadTooLarge,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        ));
    }
    Ok(json)
}

fn atomic_temp_path(path: &Path, dir: &Path) -> std::path::PathBuf {
    let op_id = next_settings_save_op_id();
    let pid = std::process::id();
    // Settings keep their existing instance-qualified temp prefix, including
    // callers supplying a fixture path. The fixed sidecar uses its own name.
    let temp_base = match path.file_name() {
        Some(name)
            if name
                == std::ffi::OsStr::new(
                    super::super::instance_artifacts::PROJECT_PATHS_FILE_NAME,
                ) =>
        {
            name
        }
        _ => std::ffi::OsStr::new(SETTINGS_FILE_NAME),
    };
    let mut temp_name = temp_base.to_os_string();
    temp_name.push(format!(".{pid}.{op_id}.tmp"));
    dir.join(temp_name)
}

fn write_verified_temporary(
    path: &Path,
    tmp_path: &Path,
    json: &[u8],
) -> Result<(), SettingsSaveError> {
    #[cfg(test)]
    project_atomic_checkpoint(path, SettingsSaveStage::TempCreate)?;
    let mut temporary = settings_file::open_settings_temporary(tmp_path).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::TempCreate,
            path,
            Some(tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    #[cfg(test)]
    project_atomic_checkpoint(path, SettingsSaveStage::TempWrite)?;
    settings_file::write_settings_bytes(&mut temporary, json).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::TempWrite,
            path,
            Some(tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    settings_file::flush_settings_file(&mut temporary).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::TempFlush,
            path,
            Some(tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    #[cfg(test)]
    project_atomic_checkpoint(path, SettingsSaveStage::TempSync)?;
    settings_file::sync_settings_file(&temporary).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::TempSync,
            path,
            Some(tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    crate::path_identity::verify_opened_regular_file(tmp_path, &temporary, false).map_err(
        |_| {
            SettingsSaveError::semantic(
                SettingsSaveStage::TempVerify,
                path,
                Some(tmp_path),
                SettingsSaveReason::TempIdentityRejected,
                SettingsSaveLegacyOutward::SettingsSaveFailed,
            )
        },
    )?;
    drop(temporary);
    Ok(())
}

fn replace_and_verify_target(
    path: &Path,
    dir: &Path,
    tmp_path: &Path,
    json: &[u8],
) -> Result<(), SettingsSaveError> {
    #[cfg(not(unix))]
    let _ = dir;
    #[cfg(test)]
    project_atomic_checkpoint(path, SettingsSaveStage::AtomicReplace)?;
    replace_settings_file_atomic(tmp_path, path).map_err(|source| {
        SettingsSaveError::io(
            SettingsSaveStage::AtomicReplace,
            path,
            Some(tmp_path),
            source,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        )
    })?;
    #[cfg(unix)]
    {
        settings_file::set_private_settings_permissions(path).map_err(|source| {
            SettingsSaveError::io(
                SettingsSaveStage::TargetPermissions,
                path,
                Some(tmp_path),
                source,
                SettingsSaveLegacyOutward::SettingsSaveFailed,
            )
        })?;
        settings_file::sync_settings_directory(dir).map_err(|source| {
            SettingsSaveError::io(
                SettingsSaveStage::ParentDirectorySync,
                path,
                Some(tmp_path),
                source,
                SettingsSaveLegacyOutward::SettingsSaveFailed,
            )
        })?;
    }
    #[cfg(test)]
    project_atomic_checkpoint(path, SettingsSaveStage::PostWriteRead)?;
    let (written, _) =
        crate::path_identity::read_bounded_regular(path, 16 * 1024 * 1024).map_err(|_| {
            SettingsSaveError::semantic(
                SettingsSaveStage::PostWriteRead,
                path,
                Some(tmp_path),
                SettingsSaveReason::PostWriteReadRejected,
                SettingsSaveLegacyOutward::SettingsSaveFailed,
            )
        })?;
    if written != json {
        return Err(SettingsSaveError::semantic(
            SettingsSaveStage::PostWriteVerify,
            path,
            Some(tmp_path),
            SettingsSaveReason::WrittenBytesMismatch,
            SettingsSaveLegacyOutward::SettingsSaveFailed,
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn replace_settings_file_atomic_with_retry<Replace, Sleep>(
    replace: Replace,
    sleep: Sleep,
) -> std::io::Result<()>
where
    Replace: FnMut() -> std::io::Result<()>,
    Sleep: FnMut(std::time::Duration),
{
    crate::config::retry_transient_io_with(
        replace,
        sleep,
        |failed_attempt, total_attempts, error, delay| {
            if let Some(delay) = delay {
                let raw_os_error = error.raw_os_error().unwrap_or_default();
                log::warn!(
                    "Windows settings atomic replace attempt {} of {} failed with raw OS error {}; \
                        retrying in {} ms",
                    failed_attempt,
                    total_attempts,
                    raw_os_error,
                    delay.as_millis()
                );
            }
        },
    )
    .map_err(|failure| failure.error)
}

#[cfg(windows)]
pub(crate) fn replace_settings_file_atomic(
    source: &Path,
    destination: &Path,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    replace_settings_file_atomic_with_retry(
        || {
            // SAFETY: both Vecs use encode_wide().chain(Some(0)), remain live,
            // and are never mutated during replacement attempts.
            unsafe { settings_file::replace_settings_file_windows_once(&source, &destination) }
        },
        std::thread::sleep,
    )
}

#[cfg(not(windows))]
pub(crate) fn replace_settings_file_atomic(
    source: &Path,
    destination: &Path,
) -> std::io::Result<()> {
    settings_file::rename_settings_file(source, destination)
}

/// Serialize one placement component with the same error shape as the
/// whole-object serializer, so a (theoretically impossible) serialization failure
/// aborts the save instead of writing a partial pair.
pub(crate) fn serialize_settings_component<T: serde::Serialize>(
    value: &T,
    path: &Path,
) -> Result<Value, SettingsSaveError> {
    serde_json::to_value(value).map_err(|source| {
        let outward = format!("Failed to serialize settings: {source}");
        SettingsSaveError::json(
            SettingsSaveStage::Serialize,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::Serialize(outward),
        )
    })
}
