//! Pre-write disk read and non-project settings validation gate.
//! Includes parsing the existing settings file and validating non-project fields before
//! overwrite; excludes file locking and atomic writes.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::agent::registered_profiles_for_read;
use super::super::field::{
    FIELD_ARCHIVED, FIELD_ARCHIVED_REL, FIELD_PROJECT_PATH, FIELD_PROJECT_PATHS,
    FIELD_PROJECT_PATHS_REL, FIELD_PROJECT_PATH_REL,
};
use super::super::naming::AGENTS_INSTANCE_KEYS;
use super::super::save_error::{
    SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveReason, SettingsSaveStage,
};
use super::super::schema::AppSettings;
use crate::filesystem::settings_file;
use serde_json::{Map, Value};
use std::path::Path;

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

/// Confirm the non-project part of a disk object still deserializes as
/// `AppSettings` (after neutralizing the six project fields), so a present file
/// with corrupt non-project settings is never silently overwritten.
pub(crate) fn validate_non_project_settings(disk: &Map<String, Value>) -> Result<(), String> {
    let mut probe = Value::Object(disk.clone());
    if let Some(root) = probe.as_object_mut() {
        root.insert(FIELD_PROJECT_PATH.to_string(), Value::Null);
        root.insert(FIELD_PROJECT_PATHS.to_string(), Value::Array(Vec::new()));
        root.insert(FIELD_ARCHIVED.to_string(), Value::Array(Vec::new()));
        root.remove(FIELD_PROJECT_PATH_REL);
        root.remove(FIELD_PROJECT_PATHS_REL);
        root.remove(FIELD_ARCHIVED_REL);
        // (B3) trap four: `agents` lives in the agents file once migrated.
        root.entry(AGENTS_INSTANCE_KEYS[0])
            .or_insert_with(|| Value::Array(Vec::new()));
    }
    serde_json::from_value::<AppSettings>(registered_profiles_for_read(&probe))
        .map(|_| ())
        .map_err(|e| {
            format!(
                "Refusing to overwrite present settings whose non-project fields are invalid: {e}"
            )
        })
}
