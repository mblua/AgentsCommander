//! #5910 in the directional split: rows in settings.json, sets in the
//! sidecar, and the sidecar is written first.
use super::*;

/// Rows `one` (`tool`, B "shared") and `two` (`solo`, B "solo").
fn directional() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SETTINGS_FILE_NAME);
    let mut physical = serde_json::to_value(AppSettings::default()).unwrap();
    let legacy = registered();
    physical["agents"] = legacy["agents"].clone();
    physical["agents"][1]["baseCommand"] = json!("solo");
    physical["codingAgentProfiles"] = legacy["codingAgentProfiles"].clone();
    physical["codingAgentProfiles"]["profilesByAgent"]["two"]["B"]["notes"] = json!("solo");
    physical["codingAgentProfiles"]["profileLabelsByAgent"]["two"] = json!({"B": "Solo"});
    physical["rootToken"] = json!("directional-5910");
    std::fs::write(&path, serde_json::to_vec(&physical).unwrap()).unwrap();
    let overlay = dir.path().join(SETTINGS_LOCAL_OVERRIDE_FILE_NAME);
    std::fs::write(
        &overlay,
        serde_json::to_vec(&json!({"agents":legacy["agents"]})).unwrap(),
    )
    .unwrap();
    let _ = load_settings_from_path(&path);
    std::fs::remove_file(&overlay).unwrap();
    let sidecar = agents_instance_path(&path);
    assert!(
        read(&sidecar).get("agents").is_none(),
        "layout is not directional"
    );
    (dir, path, sidecar)
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn notes(settings: &AppSettings, id: &str) -> Option<String> {
    let cells = settings.coding_agent_profiles.profiles_by_agent.get(id)?;
    cells.get("B").map(|cell| cell.notes.clone())
}

fn add_row(settings: &mut AppSettings, id: &str, command: &str, b_notes: Option<&str>) {
    let mut row = settings.agents[0].clone();
    row.id = id.into();
    row.label = id.into();
    row.command = command.into();
    settings.agents.push(row);
    let profiles = &mut settings.coding_agent_profiles;
    profiles.profile_labels_by_agent.remove(id);
    match b_notes {
        None => {
            profiles.profiles_by_agent.remove(id);
        }
        Some(text) => {
            let mut cells = profiles.profiles_by_agent["one"].clone();
            cells.get_mut("B").unwrap().notes = text.into();
            profiles.profiles_by_agent.insert(id.into(), cells);
        }
    }
}

fn remove_row(settings: &mut AppSettings, id: &str) {
    settings.agents.retain(|agent| agent.id != id);
    settings.coding_agent_profiles.profiles_by_agent.remove(id);
    settings
        .coding_agent_profiles
        .profile_labels_by_agent
        .remove(id);
}

#[test]
fn d1_failed_main_write_keeps_the_live_rows_profiles() {
    for delete in [true, false] {
        let (_dir, path, sidecar) = directional();
        let mut candidate = load_settings_for_cli_from_path(&path);
        if delete {
            remove_row(&mut candidate, "two");
        } else {
            candidate.agents[1].command = "after-sidecar".into();
        }
        PROJECT_MIGRATION_ATOMIC_FAULT.with(|slot| {
            *slot.borrow_mut() = Some((path.clone(), SettingsSaveStage::TempCreate));
        });
        let result = save_settings_to_path_preserving_project_paths(&candidate, &path);
        PROJECT_MIGRATION_ATOMIC_FAULT.with(|slot| *slot.borrow_mut() = None);
        assert!(result.is_err());
        assert_eq!(read(&path)["agents"][1]["baseCommand"], json!("solo"));
        let solo = configuration_identity("solo", &[]);
        assert!(read(&sidecar)["codingAgentProfiles"]["profilesByBaseHash"]
            .get(&solo)
            .is_some());
        let reloaded = load_settings_for_cli_from_path(&path);
        assert_eq!(
            notes(&reloaded, "two").as_deref(),
            Some("solo"),
            "delete={delete}"
        );
        let labels = &reloaded.coding_agent_profiles.profile_labels_by_agent["two"];
        assert_eq!(labels.get("B").map(String::as_str), Some("Solo"));
    }
}

#[test]
fn d2_new_default_row_never_adopts_a_leftover() {
    let (_dir, path, sidecar) = directional();
    let mut settings = load_settings_for_cli_from_path(&path);
    remove_row(&mut settings, "two");
    save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    let solo = configuration_identity("solo", &[]);
    // The deleted row's set stays one Save, until settings.json drops the row.
    assert!(read(&sidecar)["codingAgentProfiles"]["profilesByBaseHash"]
        .get(&solo)
        .is_some());
    let mut settings = load_settings_for_cli_from_path(&path);
    add_row(&mut settings, "six", "solo", None);
    let saved = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    assert_ne!(notes(&saved, "six").as_deref(), Some("solo"));
    let set = &read(&sidecar)["codingAgentProfiles"]["profilesByBaseHash"][&solo];
    assert_ne!(set["B"]["notes"], json!("solo"));
}

#[test]
fn d3_two_saves_import_over_a_deleted_row_keeps_the_import() {
    let (_dir, path, _sidecar) = directional();
    let mut settings = load_settings_for_cli_from_path(&path);
    remove_row(&mut settings, "two");
    save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    let mut settings = load_settings_for_cli_from_path(&path);
    add_row(&mut settings, "six", "solo", Some("imported"));
    save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    let reloaded = load_settings_for_cli_from_path(&path);
    assert_eq!(notes(&reloaded, "six").as_deref(), Some("imported"));
    save_settings_to_path_preserving_project_paths(&reloaded, &path).unwrap();
    let again = load_settings_for_cli_from_path(&path);
    assert_eq!(notes(&again, "six").as_deref(), Some("imported"));
}

#[test]
fn d4_one_save_delete_and_readd_is_limited_in_this_layout() {
    // Pinned limit: the deleted row is still in settings.json until this
    // Save lands, so its set cannot be replaced in the same Save.
    let (_dir, path, sidecar) = directional();
    let before = std::fs::read(&sidecar).unwrap();
    let mut settings = load_settings_for_cli_from_path(&path);
    remove_row(&mut settings, "two");
    add_row(&mut settings, "six", "solo", Some("imported"));
    let error = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap_err();
    assert!(error.contains("sourceProfileConflict"), "{error}");
    assert_eq!(std::fs::read(&sidecar).unwrap(), before);
    let mut settings = load_settings_for_cli_from_path(&path);
    remove_row(&mut settings, "two");
    add_row(&mut settings, "six", "solo", None);
    let saved = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    assert_eq!(notes(&saved, "six").as_deref(), Some("solo"));
}
