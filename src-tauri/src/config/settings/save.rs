//! Entry point of settings persistence and the shared atomic JSON writer.
//! `save_settings` preserves the on-disk project fields and writes the rest;
//! `write_value_atomic` does the unique-temp, fsync, rename and read-back check.
//! `persist_loaded_settings_migrations` does the backup, write and adoption of the startup
//! migration save that the loader asks for.
//! `refresh_project_paths_from_disk` copies the project lists on disk into memory.
//! Owns the save op-id counter. Errors live in `save/error.rs`, the file lock in
//! `save/lock.rs`, narrow disk operations in `save/disk.rs`, the value builder in `save/value.rs`.

use super::agent::{normalize_agent_order, StartupAgentRows};
use super::load::write_pre_384_v1_backup;
use super::naming::settings_path;
#[cfg(test)]
use super::project_path::project_migration_error;
use super::project_path::{
    empty_project_transaction, select_project_source_locked, validate_non_project_settings,
    ProjectWriteMode, FIELD_PROJECT_PATH,
};
#[cfg(test)]
use super::reconcile_project_state_to_path;
use super::schema::AppSettings;
use crate::config::instance_artifacts::SETTINGS_FILE_NAME;
use crate::filesystem::settings_file;
use serde_json::{Map, Value};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) mod disk;
mod error;
mod lock;
mod locked;
mod value;

#[cfg(test)]
pub(crate) use disk::{
    compare_and_set_terminal_snapshots_enabled_at_path,
    read_pty_input_project_paths_strict_from_path,
    read_terminal_snapshot_security_settings_strict_from_path,
    read_terminal_snapshot_security_settings_strict_offloaded,
    refresh_and_decode_project_paths_from_path, set_main_window_placement_at_path,
    TerminalSnapshotSecuritySettings,
};
pub(crate) use error::{
    io_error_kind_as_str, json_error_category_as_str, report_settings_save_error,
    SettingsSaveCause, SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveReason,
    SettingsSaveReportSurface, SettingsSaveStage,
};
#[cfg(test)]
pub(crate) use error::{
    render_diagnostic_path, render_settings_save_diagnostic, SettingsSaveDiagnosticCapture,
    SETTINGS_LOCK_UNAVAILABLE_CODE, SETTINGS_SAVE_DIAGNOSTIC_CAPTURE,
};
pub(crate) use lock::SettingsFileLock;
#[cfg(test)]
pub(crate) use lock::{
    settings_lock_debug_lost_count, settings_lock_debug_path, settings_lock_debug_sender,
    settings_lock_debug_set_attempt, settings_lock_debug_transport,
    settings_lock_debug_transport_initialized, SettingsLockDebugAttempt, SettingsLockDebugContext,
    SettingsLockDebugTestHooks, SETTINGS_LOCK_DEBUG_CAPACITY, SETTINGS_LOCK_DEBUG_PATH_BYTES,
    SETTINGS_LOCK_DEBUG_TEST_HOOKS, SETTINGS_LOCK_DEBUG_TEST_UNLOCK_ERROR,
};
pub(crate) use locked::save_settings_value_locked_with_startup;
#[cfg(test)]
pub(crate) use value::preserve_main_window_placement_keys;
pub(crate) use value::{
    apply_registered_main_disk_fields, preflight_duplicate_agents,
    prepare_registered_main_agent_groups, save_settings_value, save_settings_value_locked,
    save_settings_value_with_startup, serialize_settings_component,
};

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

/// Save unrelated settings under the shared settings lock. Migration completes
/// first; afterward the sidecar bytes are preserved exactly and all six project
/// keys are excluded from managed settings. The returned runtime view is decoded
/// from the authoritative sidecar, never from a renderer's project draft.
pub fn save_settings(settings: &AppSettings) -> Result<AppSettings, String> {
    let dir = super::super::config_dir().ok_or("Could not determine home directory")?;
    let path = dir.join(SETTINGS_FILE_NAME);
    save_settings_to_path_preserving_project_paths(settings, &path)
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

/// Snapshot fixture/migration writer only. Production operations own a token
/// spanning fresh reads, mutation, sidecar commit, revalidation and rollback.
#[cfg(test)]
pub fn save_settings_with_project_paths(settings: &AppSettings) -> Result<(), String> {
    let dir = super::super::config_dir().ok_or("Could not determine home directory")?;
    let path = dir.join(SETTINGS_FILE_NAME);
    save_settings_with_project_paths_to_path(settings, &path)
}

#[cfg(test)]
pub(crate) fn save_settings_with_project_paths_to_path(
    settings: &AppSettings,
    path: &Path,
) -> Result<(), String> {
    reconcile_project_state_to_path(settings, path, true, true).map(|_| ())
}

/// The preserve-disk wrapper behind the default
/// `save_settings`. Preserves all six on-disk project fields (materializing a
/// group only when disk has no truth), then hands off to the hardened
/// atomic writer and returns the fresh-decoded settings.
pub(crate) fn save_settings_to_path_preserving_project_paths(
    settings: &AppSettings,
    path: &Path,
) -> Result<AppSettings, String> {
    save_settings_to_path_preserving_project_paths_typed(settings, path).map_err(|error| {
        report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
    })
}

pub(crate) fn save_settings_to_path_preserving_project_paths_typed(
    settings: &AppSettings,
    path: &Path,
) -> Result<AppSettings, SettingsSaveError> {
    save_settings_value(settings, path, ProjectWriteMode::Preserve)
}

/// Raw writer: serialize `AppSettings` verbatim (three primary project fields;
/// the companion fields are `#[serde(skip)]`, yielding a legacy-shaped file).
/// Used only for test seeding; production writes go through the preserve/
/// reconcile modes so companions are materialized.
pub(crate) fn persist_loaded_settings_migrations(
    settings: &mut AppSettings,
    path: &Path,
    legacy_profiles_detected: bool,
    legacy_profiles_contents: &Option<String>,
    startup: Option<&StartupAgentRows>,
) {
    let backup_ok = if legacy_profiles_detected {
        match legacy_profiles_contents.as_deref() {
            Some(contents) => match write_pre_384_v1_backup(path, contents) {
                Ok(()) => true,
                Err(e) => {
                    log::error!(
                        target: concat!(env!("CARGO_CRATE_NAME"), "::config::settings::load"),
                        "Failed to persist settings v2 migration backup; leaving settings.json \
                            untouched: {e}"
                    );
                    false
                }
            },
            None => true,
        }
    } else {
        true
    };
    if backup_ok {
        // P1 - the migration write is authorized, so persist explicit
        // contiguous ordinals. Finalize already ran at load; this renumber is
        // the write-side guarantee and cannot re-sort or revive stale values.
        normalize_agent_order(&mut settings.agents);
        // Route the startup root-token/migration write through PRESERVE
        // mode so it cannot erase project companions/conflicts before the
        // first snapshot, and so a present-but-invalid file is never
        // overwritten (the preserve writer's disk gate returns Err). On
        // success adopt the fresh-decoded settings so runtime/hidden agree.
        match save_settings_value_with_startup(settings, path, ProjectWriteMode::Preserve, startup)
        {
            Ok(written) => *settings = written,
            Err(error) => {
                let _ =
                    report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings);
            }
        }
    }
}

pub(crate) fn read_disk_object_for_write_typed(
    path: &Path,
    stage: SettingsSaveStage,
) -> Result<Option<Map<String, Value>>, SettingsSaveError> {
    read_disk_object_and_contents_for_write_typed(path, stage).map(|disk| disk.map(|(map, _)| map))
}

/// Same read and gates as `read_disk_object_for_write_typed`, plus the raw file
/// contents, so a Preserve save can back up a legacy-shaped file verbatim.
#[allow(
    clippy::type_complexity,
    reason = "returns parsed object plus raw text; used once, alias not worth it"
)]
pub(crate) fn read_disk_object_and_contents_for_write_typed(
    path: &Path,
    stage: SettingsSaveStage,
) -> Result<Option<(Map<String, Value>, String)>, SettingsSaveError> {
    match settings_file::read_settings_text(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => {
            let outward = format!(
                "Failed to read {} for a project-preserving save (aborting to avoid dropping a \
                    project): {source}",
                path.display()
            );
            Err(SettingsSaveError::io(
                stage,
                path,
                None,
                source,
                SettingsSaveLegacyOutward::DiskRead(outward),
            ))
        }
        Ok(contents) => {
            let value: Value = serde_json::from_str(&contents).map_err(|source| {
                let outward = format!(
                    "Refusing to overwrite {}: the existing settings file is not valid JSON \
                        ({source})",
                    path.display()
                );
                SettingsSaveError::json(
                    stage,
                    path,
                    None,
                    source,
                    SettingsSaveLegacyOutward::DiskJson(outward),
                )
            })?;
            match value {
                Value::Object(map) => {
                    if let Err(outward) = validate_non_project_settings(&map) {
                        return Err(SettingsSaveError::semantic(
                            stage,
                            path,
                            None,
                            SettingsSaveReason::DiskSettingsValidationRejected,
                            SettingsSaveLegacyOutward::DiskValidation(outward),
                        ));
                    }
                    Ok(Some((map, contents)))
                }
                _ => {
                    let outward = format!(
                        "Refusing to overwrite {}: the existing settings root is not a JSON object",
                        path.display()
                    );
                    Err(SettingsSaveError::semantic(
                        stage,
                        path,
                        None,
                        SettingsSaveReason::DiskJsonNotObject,
                        SettingsSaveLegacyOutward::DiskJsonNotObject(outward),
                    ))
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn save_settings_to_path(
    settings: &AppSettings,
    path: &Path,
) -> Result<(), SettingsSaveError> {
    let value = serde_json::to_value(settings).map_err(|source| {
        let outward = format!("Failed to serialize settings: {source}");
        SettingsSaveError::json(
            SettingsSaveStage::Serialize,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::Serialize(outward),
        )
    })?;
    write_value_atomic(&value, path).map(|_| ())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiskProjectLists {
    pub project_paths: Vec<String>,
    pub project_path: Option<String>,
    pub archived_project_paths: Option<Vec<String>>,
}

pub(crate) fn read_project_paths_from_disk(
    path: &Path,
) -> Result<Option<DiskProjectLists>, String> {
    let transaction =
        empty_project_transaction(path, "read_project_paths_from_disk").map_err(|error| {
            report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
        })?;
    let selected = select_project_source_locked(&transaction).map_err(|error| {
        report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
    })?;
    if selected.legacy.is_none() && selected.destination.is_none() {
        return Ok(None);
    }
    project_lists_from_projection(&selected.projection)
}

pub(crate) fn project_lists_from_projection(
    projection: &Map<String, Value>,
) -> Result<Option<DiskProjectLists>, String> {
    let value = Value::Object(projection.clone());
    let path = Path::new(crate::config::instance_artifacts::PROJECT_PATHS_FILE_NAME);
    let project_paths = match value.get("projectPaths") {
        None | Some(serde_json::Value::Null) => value
            .get(FIELD_PROJECT_PATH)
            .and_then(Value::as_str)
            .map(str::to_string)
            .into_iter()
            .collect(),
        // Non-string elements are dropped here, but rejected in the
        // archivedProjectPaths arm below. Deliberate. `projectPaths` only feeds
        // discovery; `archivedProjectPaths` feeds session retention, where a
        // silently-emptied list deletes sessions. Tightening this one is
        // a separate decision.
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect::<Vec<_>>(),
        Some(other) => {
            return Err(format!(
                "{}: projectPaths is {}, not an array (aborting save)",
                path.display(),
                other
            ));
        }
    };
    let project_path = value
        .get("projectPath")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let archived_project_paths = match value.get("archivedProjectPaths") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Array(arr)) => {
            // R2-G5: a non-string element is corruption, not an entry to
            // skip. The `projectPaths` arm above silently drops non-strings;
            // do not copy that here. `[123]` would read as `Some(vec![])`,
            // meaning disk authoritatively says nothing is archived.
            let mut archived = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(archived_path) = item.as_str() else {
                    return Err(format!(
                        "{}: archivedProjectPaths contains {}, not a string (aborting save)",
                        path.display(),
                        item
                    ));
                };
                archived.push(archived_path.to_string());
            }
            Some(archived)
        }
        Some(other) => {
            return Err(format!(
                "{}: archivedProjectPaths is {}, not an array (aborting save)",
                path.display(),
                other
            ));
        }
    };
    Ok(Some(DiskProjectLists {
        project_paths,
        project_path,
        archived_project_paths,
    }))
}

/// Overwrite `settings`' in-memory project lists with the
/// disk-authoritative ones. The deliberate list mutators
/// (`open_project`/`new_project`/`remove_project`)
/// call this under the `SettingsState` write lock BEFORE they add/remove, so a
/// concurrent CLI append is reconciled into the list rather than clobbered by the
/// following verbatim write. Aborts (propagates `Err`) on a non-`NotFound` read
/// error per G2; a missing home dir is a no-op (the following save surfaces it).
pub fn refresh_project_paths_from_disk(settings: &mut AppSettings) -> Result<(), String> {
    let Some(path) = settings_path() else {
        return Ok(());
    };
    refresh_project_paths_from_path(settings, &path)
}

pub(crate) fn refresh_project_paths_from_path(
    settings: &mut AppSettings,
    path: &Path,
) -> Result<(), String> {
    let lists = read_project_paths_from_disk(path).inspect_err(|error| {
        settings.project_paths_persistence_error = Some(error.clone());
    })?;
    if let Some(lists) = lists {
        settings.project_paths = lists.project_paths;
        settings.project_path = lists.project_path;
        settings.archived_project_paths = lists.archived_project_paths.unwrap_or_default();
    }
    settings.project_paths_persistence_error = None;
    Ok(())
}

/// Whether the current hidden project state carries structural corruption, which
/// must block any explicit project-list mutation (§4.2).
pub(crate) fn project_state_has_structural(settings: &AppSettings) -> bool {
    settings.project_paths_persistence_error.is_some()
        || settings.project_path_state.has_structural()
}
