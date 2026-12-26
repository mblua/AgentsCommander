//! #6158 `autoHideGroupRail`: on by default, also for files saved before the key existed.

use super::*;
use serde_json::{json, Map, Value};
use std::path::Path;

const KEY: &str = "autoHideGroupRail";

/// Built from the pinned defaults, not by serializing `AppSettings`, so a key that
/// stops being written is missing only from the saved file. Every top-level switch
/// holds the opposite of its default, so a key that is lost and then filled with its
/// default shows up as a change. Agents and project paths are left out: a save moves
/// them to files of their own.
fn file_from_before_the_key() -> Map<String, Value> {
    let mut file: Map<String, Value> =
        serde_json::from_str(include_str!("fixtures/app_settings_default_4766.json")).unwrap();
    assert_eq!(file.remove(KEY), Some(json!(true)));
    let moved = [FIELD_PROJECT_PATH, FIELD_PROJECT_PATHS, FIELD_ARCHIVED];
    for key in super::super::AGENTS_INSTANCE_KEYS.iter().chain(&moved) {
        assert!(file.remove(*key).is_some(), "{key}");
    }
    for value in file.values_mut() {
        if let Value::Bool(on) = value {
            *on = !*on;
        }
    }
    file.insert("defaultShell".into(), json!("test-shell"));
    file.insert("defaultShellArgs".into(), json!([]));
    file.insert("webServerPort".into(), json!(8123));
    file.insert("apiServerPort".into(), json!(8124));
    file.insert("rootToken".into(), json!("fixed-token"));
    file.insert("mainZoom".into(), json!(1.25));
    file
}

fn write(path: &Path, file: &Map<String, Value>) {
    std::fs::write(path, serde_json::to_string_pretty(file).unwrap()).unwrap();
}

fn read(path: &Path) -> Map<String, Value> {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn a_file_without_the_key_loads_with_the_rail_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write(&path, &file_from_before_the_key());

    assert!(load_settings_from_path(&path).auto_hide_group_rail);
}

#[test]
fn loading_and_saving_an_old_file_only_adds_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut expected = file_from_before_the_key();
    write(&path, &expected);

    let loaded = load_settings_from_path(&path);
    save_settings_to_path_preserving_project_paths(&loaded, &path).unwrap();

    expected.insert(KEY.into(), json!(true));
    assert_eq!(read(&path), expected);
}

#[test]
fn turning_it_off_survives_a_save_and_a_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write(&path, &file_from_before_the_key());

    let mut settings = load_settings_from_path(&path);
    settings.auto_hide_group_rail = false;
    save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();

    assert_eq!(read(&path)[KEY], json!(false));
    assert!(!load_settings_from_path(&path).auto_hide_group_rail);
}
