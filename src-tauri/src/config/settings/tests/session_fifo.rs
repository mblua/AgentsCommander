use super::local_overlay_1737::{base_fixture, seed};
use super::project_paths_and_watchers::real_ac_project_path;
use super::{load_settings_from_path, save_settings_to_path_preserving_project_paths, AppSettings};
use serde_json::{json, Value};

#[test]
fn session_fifo_settings_legacy_and_partial_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let mut base = base_fixture();
    let path = seed(temp.path(), Some(&base), None);
    let defaults = load_settings_from_path(&path).session_fifo;
    for action in [defaults.message, defaults.close, defaults.purge] {
        assert_eq!(action.queue_timeout_seconds, 0);
        assert_eq!(action.inactivity_required_time, 0);
    }
    assert_eq!(defaults.handoff.queue_timeout_seconds, 0);
    assert_eq!(defaults.handoff.inactivity_required_time, 30);
    base["sessionFifo"] = json!({"message": {"inactivityRequiredTime": 4}});
    seed(temp.path(), Some(&base), None);
    let mut expected = defaults;
    expected.message.inactivity_required_time = 4;
    assert_eq!(load_settings_from_path(&path).session_fifo, expected);
    base["sessionFifo"]["handoff"] = json!({"queueTimeoutSeconds": 12});
    seed(temp.path(), Some(&base), None);
    expected.handoff.queue_timeout_seconds = 12;
    assert_eq!(load_settings_from_path(&path).session_fifo, expected);
}

#[test]
fn session_fifo_settings_preserve_values_and_paths() {
    let temp = tempfile::tempdir().unwrap();
    let mut base = base_fixture();
    let project = real_ac_project_path(temp.path(), "project");
    base["projectPaths"] = json!([project]);
    base["projectPath"] = json!(project);
    base["typingHoldSeconds"] = json!(7);
    let path = seed(temp.path(), Some(&base), None);
    let mut settings = load_settings_from_path(&path);
    assert!(!settings.project_paths.is_empty());
    assert_eq!(settings.project_path.as_deref(), Some(project.as_str()));
    assert_eq!(settings.project_paths, [project]);
    for block in [
        json!({
            "message": {"queueTimeoutSeconds": 1, "inactivityRequiredTime": 2},
            "handoff": {"queueTimeoutSeconds": 3, "inactivityRequiredTime": 0},
            "close": {"queueTimeoutSeconds": 4, "inactivityRequiredTime": 5},
            "purge": {"queueTimeoutSeconds": 6, "inactivityRequiredTime": u32::MAX},
        }),
        json!({"handoff": {"inactivityRequiredTime": 0}}),
    ] {
        settings.session_fifo = serde_json::from_value(block.clone()).unwrap();
        let written = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
        let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        if block.get("message").is_some() {
            assert_eq!(raw["sessionFifo"], block);
        }
        let reloaded = load_settings_from_path(&path);
        assert_eq!(reloaded.session_fifo.handoff.inactivity_required_time, 0);
        for actual in [written, reloaded] {
            assert_eq!(actual.session_fifo, settings.session_fifo);
            assert_eq!(actual.typing_hold_seconds, 7);
            assert_eq!(actual.default_shell, "test-shell");
            assert_eq!(actual.project_paths, settings.project_paths);
            assert_eq!(actual.project_path, settings.project_path);
        }
    }
}

#[test]
fn session_fifo_settings_invalid_values_fail_before_save() {
    let mut base = base_fixture();
    for action in ["message", "handoff", "close", "purge"] {
        for key in ["queueTimeoutSeconds", "inactivityRequiredTime"] {
            for bad in [
                json!(-1),
                json!(0.5),
                Value::Null,
                json!(4294967296_u64),
                json!("1"),
            ] {
                base["sessionFifo"] = json!({(action): {(key): bad}});
                assert!(serde_json::from_value::<AppSettings>(base.clone()).is_err());
                let temp = tempfile::tempdir().unwrap();
                let path = seed(temp.path(), Some(&base), None);
                let before = std::fs::read(&path).unwrap();
                let loaded = load_settings_from_path(&path);
                assert_eq!(std::fs::read(&path).unwrap(), before);
                assert!(loaded.project_skill_seeding.saved().is_none());
            }
        }
    }
}
