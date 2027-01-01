//! #6248 `webServerSendUrlToTelegramOnStart`: on by default, including legacy files.

use super::*;
use serde_json::{json, Map, Value};
use std::path::Path;

const KEY: &str = "webServerSendUrlToTelegramOnStart";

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
fn default_is_true_and_serializes_camel_case() {
    let settings = AppSettings::default();
    assert!(settings.web_server_send_url_to_telegram_on_start);
    let value = serde_json::to_value(&settings).unwrap();
    assert_eq!(value[KEY], json!(true));
}

#[test]
fn file_without_key_loads_true() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write(&path, &file_from_before_the_key());

    assert!(load_settings_from_path(&path).web_server_send_url_to_telegram_on_start);
}

#[test]
fn loading_and_saving_old_file_only_adds_the_key() {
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
fn explicit_false_survives_save_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write(&path, &file_from_before_the_key());

    let mut settings = load_settings_from_path(&path);
    settings.web_server_send_url_to_telegram_on_start = false;
    save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();

    assert_eq!(read(&path)[KEY], json!(false));
    assert!(!load_settings_from_path(&path).web_server_send_url_to_telegram_on_start);
}

#[test]
fn debug_includes_web_server_send_url_to_telegram_on_start() {
    let mut settings = AppSettings::default();
    let on = format!("{settings:?}");
    assert!(on.contains("web_server_send_url_to_telegram_on_start: true"));

    settings.web_server_send_url_to_telegram_on_start = false;
    let off = format!("{settings:?}");
    assert!(off.contains("web_server_send_url_to_telegram_on_start: false"));
}
