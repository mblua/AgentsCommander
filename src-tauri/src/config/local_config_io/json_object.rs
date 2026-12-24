//! Atomic local config writers: `write_file_atomic` and `update_config_json_object`.
//! Runs a read-modify-write of a JSON object file under the process lock and the sidecar lock.
//! Owns the writer error type `ConfigJsonError`.
//! Staging lives in `staging`, publishing in `publish`, and locks in `write_lock`.
//! Raw filesystem calls live in `crate::filesystem::local_config`.

use super::pair_image::PairTargetGuard;
use super::publish::publish_temp_config;
use super::staging::{acquire_fresh_config_stage, ordinary_staging_error};
use super::write_lock::{
    acquire_config_file_write_lock, lock_local_config_writes, ConfigWriterActive,
    CONFIG_LOCK_TIMEOUT,
};
use crate::filesystem::local_config::{
    ensure_local_config_parent, flush_local_config_stage, local_config_target_exists,
    read_local_config_text, remove_local_config_stage, sync_local_config_stage,
    write_local_config_stage, LocalConfigStage,
};
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Pretty JSON plus one trailing newline: the only byte shape AC writes for both files.
pub(crate) fn pretty_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Internal errors of the local config JSON writer. Each variant keeps the
/// failing io/serde error as `source()`; the text equals the earlier `format!`.
#[derive(Debug, thiserror::Error)]
pub(super) enum ConfigJsonError {
    #[error("Invalid palette JSON: {0}")]
    Palette(String),
    #[error("Palette changed before publication")]
    Changed,
    #[error("Local config {} has no parent directory", path.display())]
    NoParent { path: PathBuf },
    #[error("Failed to create {}: {source}", parent.display())]
    CreateParent {
        parent: PathBuf,
        source: std::io::Error,
    },
    #[error("Failed to read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("Failed to parse {}: {source}", path.display())]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("Local config {} must be a JSON object", path.display())]
    NotObject { path: PathBuf },
    #[error("Local config {} does not exist", path.display())]
    Missing { path: PathBuf },
    #[error("Failed to serialize {}: {source}", path.display())]
    Serialize {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("Failed to write temp config {}: {source}", tmp.display())]
    WriteStage {
        tmp: PathBuf,
        source: std::io::Error,
    },
    #[error("Failed to flush temp config {}: {source}", tmp.display())]
    FlushStage {
        tmp: PathBuf,
        source: std::io::Error,
    },
    #[error("Failed to sync temp config {}: {source}", tmp.display())]
    SyncStage {
        tmp: PathBuf,
        source: std::io::Error,
    },
}

impl From<ConfigJsonError> for String {
    fn from(error: ConfigJsonError) -> Self {
        error.to_string()
    }
}

pub(super) fn ensure_config_parent(path: &Path) -> Result<(), ConfigJsonError> {
    let parent = path.parent().ok_or_else(|| ConfigJsonError::NoParent {
        path: path.to_path_buf(),
    })?;
    ensure_local_config_parent(parent).map_err(|source| ConfigJsonError::CreateParent {
        parent: parent.to_path_buf(),
        source,
    })
}

pub(super) fn read_config_root(path: &Path, allow_create: bool) -> Result<Value, ConfigJsonError> {
    if !local_config_target_exists(path) {
        if allow_create {
            return Ok(Value::Object(Map::new()));
        }
        return Err(ConfigJsonError::Missing {
            path: path.to_path_buf(),
        });
    }
    let content = read_local_config_text(path).map_err(|source| ConfigJsonError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    parse_config_root(path, &content)
}

fn parse_config_root(path: &Path, content: &str) -> Result<Value, ConfigJsonError> {
    let parsed: Value = serde_json::from_str(content).map_err(|source| ConfigJsonError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    if !parsed.is_object() {
        return Err(ConfigJsonError::NotObject {
            path: path.to_path_buf(),
        });
    }
    Ok(parsed)
}

pub(crate) fn inspect_project_settings(path: &Path) -> Result<(), String> {
    crate::filesystem::local_config::inspect_regular_config(path)
        .map(|_| ())
        .map_err(|e| format!("Failed to inspect {}: {e}", path.display()))
}

fn color_root(path: &Path, strict: bool) -> Result<Option<Value>, ConfigJsonError> {
    let content = crate::filesystem::local_config::read_regular_config(path).map_err(|source| {
        ConfigJsonError::Read {
            path: path.to_owned(),
            source,
        }
    })?;
    let Some(text) = content else { return Ok(None) };
    if !strict {
        return parse_config_root(path, &text).map(Some);
    }
    let value = crate::path_identity::parse_json_no_duplicates(text.as_bytes())
        .map_err(ConfigJsonError::Palette)?;
    if !value.is_object() {
        return Err(ConfigJsonError::NotObject {
            path: path.to_owned(),
        });
    }
    Ok(Some(value))
}

pub(crate) fn read_optional_color_object(
    path: &Path,
    strict: bool,
) -> Result<Option<Value>, String> {
    color_root(path, strict).map_err(Into::into)
}

/// A palette must still match the validated snapshot, including absence and unknown keys.
pub(crate) fn update_project_color_object(
    path: &Path,
    strict: bool,
    expected: Option<&Value>,
    mutate: impl FnOnce(&mut Map<String, Value>) -> Result<(), String>,
) -> Result<Value, String> {
    update_color_with_publish(path, strict, expected, mutate, publish_temp_config)
}

pub(crate) fn update_color_with_publish(
    path: &Path,
    strict: bool,
    expected: Option<&Value>,
    mutate: impl FnOnce(&mut Map<String, Value>) -> Result<(), String>,
    publish: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Value, String> {
    update_object(path, true, mutate, publish, |path, _| {
        let current = color_root(path, strict)?;
        if strict && current.as_ref() != expected {
            return Err(ConfigJsonError::Changed);
        }
        Ok(current.unwrap_or_else(|| Value::Object(Map::new())))
    })
}

fn write_config_stage(
    file: &mut LocalConfigStage,
    tmp: &Path,
    bytes: &[u8],
) -> Result<(), ConfigJsonError> {
    let tmp_buf = || tmp.to_path_buf();
    write_local_config_stage(file, bytes).map_err(|source| ConfigJsonError::WriteStage {
        tmp: tmp_buf(),
        source,
    })?;
    flush_local_config_stage(file).map_err(|source| ConfigJsonError::FlushStage {
        tmp: tmp_buf(),
        source,
    })?;
    sync_local_config_stage(file).map_err(|source| ConfigJsonError::SyncStage {
        tmp: tmp_buf(),
        source,
    })
}

pub fn update_config_json_object<F>(
    path: &Path,
    allow_create: bool,
    mutate: F,
) -> Result<Value, String>
where
    F: FnOnce(&mut Map<String, Value>) -> Result<(), String>,
{
    update_config_json_object_with_publish(path, allow_create, mutate, publish_temp_config)
}

/// The publish step is a parameter so tests can force a publish failure
/// without a second copy of the read-modify-write body (mirrors
/// `write_file_atomic_with_publish`). Production callers keep using
/// `update_config_json_object`, which passes the real atomic publisher.
pub(super) fn update_config_json_object_with_publish<F, P>(
    path: &Path,
    allow_create: bool,
    mutate: F,
    publish: P,
) -> Result<Value, String>
where
    F: FnOnce(&mut Map<String, Value>) -> Result<(), String>,
    P: FnOnce(&Path, &Path) -> Result<(), String>,
{
    update_object(path, allow_create, mutate, publish, read_config_root)
}

fn update_object(
    path: &Path,
    allow_create: bool,
    mutate: impl FnOnce(&mut Map<String, Value>) -> Result<(), String>,
    publish: impl FnOnce(&Path, &Path) -> Result<(), String>,
    read_root: impl FnOnce(&Path, bool) -> Result<Value, ConfigJsonError>,
) -> Result<Value, String> {
    let _writer = ConfigWriterActive::enter("update_config_json_object")?;
    let _guard = lock_local_config_writes();

    // The parent must exist before the sidecar can be resolved, and the
    // sidecar lock must be held before the existence check, the read, the
    // mutate closure, the temp write and the publish. The whole read-modify-
    // publish cycle therefore runs under one cross-process guard; moving any of
    // it above the lock reopens the lost-update window this phase closes.
    ensure_config_parent(path)?;
    let _file_lock = acquire_config_file_write_lock(path, CONFIG_LOCK_TIMEOUT)?;

    let mut root = read_root(path, allow_create)?;

    let obj = root
        .as_object_mut()
        .ok_or_else(|| ConfigJsonError::NotObject {
            path: path.to_path_buf(),
        })?;
    mutate(obj)?;

    let mut json =
        serde_json::to_string_pretty(&root).map_err(|source| ConfigJsonError::Serialize {
            path: path.to_path_buf(),
            source,
        })?;
    json.push('\n');

    let guard = PairTargetGuard::new(&|| Ok(()));
    let (tmp_path, mut file) =
        acquire_fresh_config_stage(path, &guard).map_err(ordinary_staging_error)?;

    let write_result = write_config_stage(&mut file, &tmp_path, json.as_bytes());
    drop(file);
    if let Err(e) = write_result {
        let _ = remove_local_config_stage(&tmp_path);
        return Err(e.into());
    }

    if let Err(e) = publish(&tmp_path, path) {
        let _ = remove_local_config_stage(&tmp_path);
        return Err(e);
    }

    Ok(root)
}

pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_file_atomic_with_publish(path, bytes, publish_temp_config)
}

pub(in crate::config) fn write_file_atomic_with_publish<P>(
    path: &Path,
    bytes: &[u8],
    publish: P,
) -> Result<(), String>
where
    P: FnOnce(&Path, &Path) -> Result<(), String>,
{
    let _writer = ConfigWriterActive::enter("write_file_atomic")?;
    let _guard = lock_local_config_writes();

    ensure_config_parent(path)?;
    let guard = PairTargetGuard::new(&|| Ok(()));
    let (tmp_path, mut file) =
        acquire_fresh_config_stage(path, &guard).map_err(ordinary_staging_error)?;

    let write_result = write_config_stage(&mut file, &tmp_path, bytes);
    drop(file);
    if let Err(e) = write_result {
        let _ = remove_local_config_stage(&tmp_path);
        return Err(e.into());
    }

    if let Err(e) = publish(&tmp_path, path) {
        let _ = remove_local_config_stage(&tmp_path);
        return Err(e);
    }

    Ok(())
}
