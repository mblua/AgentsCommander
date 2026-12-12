//! Pins `AppSettings::default()` so building it from the serde field
//! defaults keeps every value the hand-written literal had.

use super::*;
use crate::config::settings::context_history::DEFAULT_SESSION_WINDOWS;
use crate::config::settings::load::{unavailable_project_settings, unknown_path_defaults};
use crate::config::settings::{
    load_settings_for_cli_from_path, load_settings_for_cli_strict_from_path,
    load_settings_from_path, ProjectSkillSeeding,
};
use serde_json::{json, Value};
use std::path::Path;

const EXPECTED_APP_SETTINGS_DEFAULT_JSON: &str =
    include_str!("fixtures/app_settings_default_4766.json");

/// Keys that depend on the platform or the test binary name, so they are
/// checked by their own tests instead of the fixture.
const UNPINNED_KEYS: [&str; 4] = [
    "defaultShell",
    "defaultShellArgs",
    "webServerPort",
    "apiServerPort",
];

fn filtered_default_value() -> Value {
    let mut value = serde_json::to_value(AppSettings::default()).expect("serialize default");
    let object = value
        .as_object_mut()
        .expect("default serializes to an object");
    for key in UNPINNED_KEYS {
        object.remove(key);
    }
    value
}

#[test]
fn app_settings_default_matches_pinned_fixture() {
    let expected: Value =
        serde_json::from_str(EXPECTED_APP_SETTINGS_DEFAULT_JSON).expect("parse fixture");
    assert_eq!(filtered_default_value(), expected);
}

#[test]
fn app_settings_default_shell_matches_platform() {
    let settings = AppSettings::default();
    if cfg!(target_os = "windows") {
        assert_eq!(settings.default_shell, "powershell.exe");
        assert_eq!(settings.default_shell_args, vec!["-NoLogo".to_string()]);
    } else {
        assert_eq!(settings.default_shell, "/bin/bash");
        assert!(settings.default_shell_args.is_empty());
    }
}

#[test]
fn app_settings_default_ports_match_profile() {
    let settings = AppSettings::default();
    assert_eq!(
        settings.web_server_port,
        crate::config::profile::web_server_port()
    );
    assert_eq!(
        settings.api_server_port,
        crate::config::profile::api_server_port()
    );
}

/// Prints the filtered default so the fixture can be checked or
/// captured. Ignored by default; it asserts nothing.
#[test]
#[ignore = "capture helper: run with --ignored to print the fixture"]
fn print_app_settings_default_4766() {
    println!(
        "{}",
        serde_json::to_string_pretty(&filtered_default_value()).unwrap()
    );
}

#[test]
fn app_settings_default_skip_serialized_fields_are_none() {
    let settings = AppSettings::default();
    assert!(settings.sidebar_geometry.is_none());
    assert!(settings.terminal_geometry.is_none());
    assert!(settings.watchers_geometry.is_none());
    assert!(settings.root_token.is_none());
    assert!(settings.agent_file_source_by_menu.is_none());
    assert!(settings.legacy_start_only_coordinators.is_none());
    assert!(settings.watchers.is_empty());
    assert!(settings.quota_sources.is_empty());
}

#[test]
fn app_settings_default_overrides_differ_from_missing_keys() {
    let settings = AppSettings::default();
    assert!(settings.restore_coordinator_wake_state);
    assert!(settings.restart_resume_wake_working_agents);
    assert_eq!(
        settings.context_history_color_sessions,
        DEFAULT_SESSION_WINDOWS.last().copied()
    );
}

/// #5178 A file without `screenshotCopyPath` loads image mode; `true` round-trips.
#[test]
fn app_settings_screenshot_copy_path_defaults_off_and_round_trips() {
    let mut value = serde_json::to_value(AppSettings::default()).expect("serialize default");
    let object = value
        .as_object_mut()
        .expect("default serializes to an object");
    assert!(object.remove("screenshotCopyPath").is_some());
    let settings: AppSettings = serde_json::from_value(value).expect("load without the field");
    assert!(!settings.screenshot_copy_path);

    let settings = AppSettings {
        screenshot_copy_path: true,
        ..AppSettings::default()
    };
    let value = serde_json::to_value(&settings).expect("serialize copy-path mode");
    assert_eq!(value["screenshotCopyPath"], Value::Bool(true));
    let reloaded: AppSettings = serde_json::from_value(value).expect("reload copy-path mode");
    assert!(reloaded.screenshot_copy_path);
}

// #5914 projectSkillSeeding

fn valid() -> Value {
    json!({"defaultShell": "bash", "defaultShellArgs": [], "agents": []})
}

fn each_loader(path: &Path) -> [Option<ProjectSkillSeeding>; 3] {
    [
        load_settings_from_path(path)
            .project_skill_seeding
            .saved()
            .cloned(),
        load_settings_for_cli_from_path(path)
            .project_skill_seeding
            .saved()
            .cloned(),
        load_settings_for_cli_strict_from_path(Some(path))
            .ok()
            .and_then(|settings| settings.project_skill_seeding.saved().cloned()),
    ]
}

fn assert_missing_base_loads_all_on(path: &Path) {
    for load in [load_settings_for_cli_from_path, load_settings_from_path] {
        assert!(!path.try_exists().unwrap());
        let settings = load(path);
        assert_eq!(
            settings.project_skill_seeding.saved(),
            Some(&ProjectSkillSeeding::default())
        );
    }
}

#[test]
fn missing_field_loads_all_on() {
    let decoded: crate::config::settings::AppSettings = serde_json::from_value(valid()).unwrap();
    for settings in [decoded, crate::config::settings::AppSettings::default()] {
        assert_eq!(
            settings.project_skill_seeding,
            ProjectSkillSeeding::default()
        );
        assert!(settings.project_skill_seeding.question_board);
        assert!(settings.project_skill_seeding.self_handoff);
    }
}

#[test]
fn partial_object_defaults_missing_skill_on() {
    for (value, expected) in [
        (
            json!({"questionBoard": false}),
            ProjectSkillSeeding::new(false, true),
        ),
        (json!({}), ProjectSkillSeeding::default()),
    ] {
        let mut document = valid();
        document["projectSkillSeeding"] = value;
        let settings: crate::config::settings::AppSettings =
            serde_json::from_value(document).unwrap();
        assert_eq!(settings.project_skill_seeding, expected);
    }
}

#[test]
fn round_trips_camel_case() {
    let settings = crate::config::settings::AppSettings {
        project_skill_seeding: ProjectSkillSeeding::new(true, false),
        ..crate::config::settings::AppSettings::default()
    };
    let serialized = serde_json::to_value(&settings).unwrap();
    assert_eq!(
        serialized["projectSkillSeeding"],
        json!({"questionBoard": true, "selfHandoff": false})
    );
    let decoded: crate::config::settings::AppSettings = serde_json::from_value(serialized).unwrap();
    assert_eq!(
        decoded.project_skill_seeding,
        settings.project_skill_seeding
    );
}

#[test]
fn wrong_type_is_rejected() {
    assert!(serde_json::from_value::<ProjectSkillSeeding>(json!({"questionBoard": "no"})).is_err());
}

#[test]
fn decoded_files_give_a_known_switch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    assert_missing_base_loads_all_on(&path);

    let mut document = valid();
    document["projectSkillSeeding"] = json!({"questionBoard": false});
    std::fs::write(&path, document.to_string()).unwrap();
    assert_eq!(
        each_loader(&path),
        std::array::from_fn(|_| Some(ProjectSkillSeeding::new(false, true)))
    );

    std::fs::write(&path, valid().to_string()).unwrap();
    assert_eq!(
        each_loader(&path),
        std::array::from_fn(|_| Some(ProjectSkillSeeding::default()))
    );
}

#[test]
fn fallback_loads_give_an_unknown_switch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut document = valid();
    document["projectSkillSeeding"] = json!({"questionBoard": false});
    document["defaultShellArgs"] = json!(5);
    std::fs::write(&path, document.to_string()).unwrap();
    assert_eq!(each_loader(&path), [None, None, None]);

    let mut document = valid();
    document["projectSkillSeeding"] = json!({"questionBoard": "no"});
    std::fs::write(&path, document.to_string()).unwrap();
    assert_eq!(each_loader(&path), [None, None, None]);

    let settings =
        unavailable_project_settings(crate::config::settings::AppSettings::default(), "x".into());
    assert!(settings.project_skill_seeding.saved().is_none());
}

#[test]
fn overlay_never_owns_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let overlay = dir.path().join("settings.50.personal.no-git.json");
    let mut document = valid();
    document["projectSkillSeeding"] = json!({"questionBoard": false});
    std::fs::write(&path, document.to_string()).unwrap();
    let local = json!({"projectSkillSeeding": {"questionBoard": true, "selfHandoff": false}});
    std::fs::write(&overlay, local.to_string()).unwrap();
    assert_eq!(
        each_loader(&path),
        std::array::from_fn(|_| Some(ProjectSkillSeeding::new(false, true)))
    );
    assert!(load_settings_from_path(&path)
        .local_overlay_state
        .dropped_keys()
        .iter()
        .any(|key| key == "projectSkillSeeding"));

    std::fs::write(&path, valid().to_string()).unwrap();
    let local = json!({"projectSkillSeeding": {"questionBoard": false}, "defaultShellArgs": 5});
    std::fs::write(&overlay, local.to_string()).unwrap();
    assert_eq!(
        each_loader(&path),
        std::array::from_fn(|_| Some(ProjectSkillSeeding::default()))
    );

    std::fs::remove_file(&path).unwrap();
    std::fs::write(&overlay, json!({"defaultShellArgs": 5}).to_string()).unwrap();
    assert_missing_base_loads_all_on(&path);
}

#[test]
fn lenient_source_marks_only_unknown_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let duplicate = dir.path().join("agents.30.instance.no-git.json");
    std::fs::write(&duplicate, br#"{"agents":[],"agents":[]}"#).unwrap();
    let check = |expected: Option<ProjectSkillSeeding>| {
        assert_eq!(
            each_loader(&path),
            std::array::from_fn(|_| expected.clone())
        );
        let strict = load_settings_for_cli_strict_from_path(Some(&path)).expect("strict Ok");
        assert_eq!(strict.project_skill_seeding.saved(), expected.as_ref());
    };

    std::fs::write(&path, [0xff]).unwrap();
    check(None);

    std::fs::remove_file(&path).unwrap();
    check(Some(ProjectSkillSeeding::default()));

    let mut document = valid();
    std::fs::write(&path, document.to_string()).unwrap();
    check(Some(ProjectSkillSeeding::default()));

    document["projectSkillSeeding"] = json!({"questionBoard": false});
    std::fs::write(&path, document.to_string()).unwrap();
    check(Some(ProjectSkillSeeding::new(false, true)));

    std::fs::remove_file(duplicate).unwrap();
    std::fs::write(&path, [0xff]).unwrap();
    assert!(load_settings_for_cli_strict_from_path(Some(&path)).is_err());
    assert_eq!(each_loader(&path), [None, None, None]);
}

#[test]
fn unknown_path_is_unknown_absent_file_is_known() {
    let unknown = load_settings_for_cli_strict_from_path(None).expect("strict Ok");
    assert_eq!(unknown.project_skill_seeding.saved(), None);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    assert!(!path.try_exists().unwrap());
    let absent = load_settings_for_cli_strict_from_path(Some(&path)).expect("strict Ok");
    assert_eq!(
        absent.project_skill_seeding.saved(),
        Some(&ProjectSkillSeeding::default())
    );
    assert_missing_base_loads_all_on(&path);

    let defaults = unknown_path_defaults();
    assert_eq!(defaults.project_skill_seeding.saved(), None);
    assert_eq!(
        serde_json::to_value(defaults).unwrap(),
        serde_json::to_value(AppSettings::default()).unwrap()
    );
}
