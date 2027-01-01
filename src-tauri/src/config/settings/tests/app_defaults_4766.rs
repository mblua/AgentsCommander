//! Pins `AppSettings::default()` so building it from the serde field
//! defaults keeps every value the hand-written literal had.

use super::*;
use crate::config::settings::context_history::DEFAULT_SESSION_WINDOWS;
use crate::config::settings::schema::{unavailable_project_settings, unknown_path_defaults};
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

fn payload(mut base: AppSettings, value: Value) -> AppSettings {
    base.project_skill_seeding = serde_json::from_value(value).unwrap();
    base.project_skill_seeding.accept_save_changes();
    base
}

fn disk(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn save_skills(settings: &AppSettings, path: &Path) -> AppSettings {
    use crate::config::settings::{save_settings_value, ProjectWriteMode};
    save_settings_value(settings, path, ProjectWriteMode::Preserve).unwrap()
}

fn assert_skills(path: &Path, board: bool, handoff: bool) {
    assert_eq!(
        disk(path)["projectSkillSeeding"],
        json!({"questionBoard": board, "selfHandoff": handoff})
    );
    for saved in each_loader(path) {
        assert_eq!(saved, Some(ProjectSkillSeeding::new(board, handoff)));
    }
}

#[test]
fn save_changes_is_input_only() {
    let switch: ProjectSkillSeeding = serde_json::from_value(json!({
        "questionBoard": true, "selfHandoff": true, "saveChanges": {"questionBoard": false}
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(&switch).unwrap(),
        json!({"questionBoard": true, "selfHandoff": true})
    );
}

#[test]
fn value_for_save_uses_disk_plus_named_flags() {
    let mut switch = ProjectSkillSeeding::new(true, true);
    switch.accept_save_changes();
    let saved = json!({"questionBoard": false});
    assert_eq!(
        switch.value_for_save(None),
        json!({"questionBoard": true, "selfHandoff": true})
    );
    assert_eq!(
        switch.value_for_save(Some(&saved)),
        json!({"questionBoard": false, "selfHandoff": true})
    );
    let edit = payload(
        AppSettings::default(),
        json!({"saveChanges": {"selfHandoff": false}}),
    )
    .project_skill_seeding;
    assert_eq!(
        edit.value_for_save(Some(&saved)),
        json!({"questionBoard": false, "selfHandoff": false})
    );
    let invalid = json!({"questionBoard": "no"});
    assert_eq!(edit.value_for_save(Some(&invalid)), invalid);
}

#[test]
fn stale_payload_cannot_undo_a_saved_opt_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut file = valid();
    file["projectSkillSeeding"] = json!({"questionBoard": false});
    std::fs::write(&path, file.to_string()).unwrap();
    let mut input = json!({"questionBoard": true, "selfHandoff": true});
    let stale = payload(load_settings_from_path(&path), input.clone());
    let written = save_skills(&stale, &path);
    assert_eq!(
        written.project_skill_seeding.saved(),
        Some(&ProjectSkillSeeding::new(false, true))
    );
    assert_skills(&path, false, true);
    input["saveChanges"] = json!({"selfHandoff": false});
    save_skills(&payload(written, input), &path);
    assert_skills(&path, false, false);
}

#[test]
fn two_windows_keep_each_others_flags() {
    for order in ["BA", "AB", "concurrent"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, valid().to_string()).unwrap();
        let base = load_settings_from_path(&path);
        let mut input = json!({"questionBoard": true, "selfHandoff": true});
        input["saveChanges"] = json!({"selfHandoff": false});
        let mut a = payload(base.clone(), input.clone());
        a.team_idle_beep_enabled = !a.team_idle_beep_enabled;
        input["saveChanges"] = json!({"questionBoard": false});
        let b = payload(base, input);
        match order {
            "BA" => {
                save_skills(&b, &path);
                save_skills(&a, &path);
                assert_eq!(disk(&path)["teamIdleBeepEnabled"], a.team_idle_beep_enabled);
            }
            "AB" => {
                save_skills(&a, &path);
                save_skills(&b, &path);
            }
            _ => {
                let start = std::sync::Barrier::new(2);
                std::thread::scope(|scope| {
                    for window in [&a, &b] {
                        let (start, path) = (&start, &path);
                        scope.spawn(move || {
                            start.wait();
                            save_skills(window, path);
                        });
                    }
                });
            }
        }
        assert_skills(&path, false, false);
    }
}

#[test]
fn overlay_cannot_make_save_lie() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let overlay = dir.path().join("settings.50.personal.no-git.json");
    std::fs::write(&path, valid().to_string()).unwrap();
    let bytes = br#"{"projectSkillSeeding":{"selfHandoff":false}}"#;
    std::fs::write(&overlay, bytes).unwrap();
    let edit = payload(
        load_settings_from_path(&path),
        json!({"saveChanges":{"questionBoard":false}}),
    );
    save_skills(&edit, &path);
    assert_eq!(std::fs::read(&overlay).unwrap(), bytes);
    assert_skills(&path, false, true);

    std::fs::write(
        &overlay,
        br#"{"projectSkillSeeding":{"questionBoard":true}}"#,
    )
    .unwrap();
    let mut base = load_settings_from_path(&path);
    base.team_idle_beep_enabled = !base.team_idle_beep_enabled;
    save_skills(&base, &path);
    assert_skills(&path, false, true);
}

#[test]
fn unknown_preference_after_fallback_and_recovery() {
    use crate::config::settings::{save_settings_value, ProjectWriteMode};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut file = valid();
    file["projectSkillSeeding"] = json!({"questionBoard": false});
    file["defaultShellArgs"] = json!(5);
    let bytes = file.to_string();
    std::fs::write(&path, &bytes).unwrap();
    let mut base = load_settings_from_path(&path);
    assert!(base.project_skill_seeding.saved().is_none());
    assert!(save_settings_value(&base, &path, ProjectWriteMode::Preserve).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
    file["defaultShellArgs"] = json!([]);
    std::fs::write(&path, file.to_string()).unwrap();
    base.team_idle_beep_enabled = !base.team_idle_beep_enabled;
    let written = save_skills(&base, &path);
    assert_eq!(
        written.project_skill_seeding.saved(),
        Some(&ProjectSkillSeeding::new(false, true))
    );
    assert_skills(&path, false, true);
}

#[test]
fn disk_save_changes_is_never_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut file = valid();
    assert!(file.get("rootToken").is_none());
    file["projectSkillSeeding"] = json!({
        "questionBoard": false, "saveChanges": {"questionBoard": true}
    });
    let bytes = file.to_string();
    std::fs::write(&path, &bytes).unwrap();
    let loaded = load_settings_from_path(&path);
    assert!(disk(&path)["rootToken"].is_string());
    assert_eq!(
        loaded.project_skill_seeding.saved(),
        Some(&ProjectSkillSeeding::new(false, true))
    );
    assert_skills(&path, false, true);

    std::fs::write(&path, &bytes).unwrap();
    let mut base: AppSettings = serde_json::from_value(file).unwrap();
    save_skills(&base, &path);
    assert_skills(&path, false, true);
    std::fs::write(&path, bytes).unwrap();
    base.project_skill_seeding.accept_save_changes();
    save_skills(&base, &path);
    assert_skills(&path, true, true);
}
