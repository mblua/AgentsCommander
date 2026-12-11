//! #5910: a stored profile set lives only while a saved row references it.
use super::*;

fn legacy(rows: &[(&str, &str)], notes: &[(&str, &str)]) -> Value {
    let agents: Vec<Value> = rows
        .iter()
        .map(|(id, cmd)| json!({"id":id,"label":id,"color":"#123456","baseCommand":cmd}))
        .collect();
    let mut cells = serde_json::Map::new();
    let mut labels = serde_json::Map::new();
    for (id, note) in notes {
        cells.insert(
            (*id).into(),
            json!({"B":{"notes":note,"additionalArguments":"--b"}}),
        );
        labels.insert((*id).into(), json!({"B":"lbl"}));
    }
    json!({"agents":agents,"codingAgentProfiles":{"schemaVersion":2,
        "profilesByAgent":cells,"profileLabelsByAgent":labels}})
}

fn sets(source: &Value, key: &str) -> serde_json::Map<String, Value> {
    source["codingAgentProfiles"][key]
        .as_object()
        .unwrap()
        .clone()
}

fn b_notes(source: &Value, id: &str) -> Value {
    view(source)["codingAgentProfiles"]["profilesByAgent"][id]["B"]["notes"].clone()
}

fn view(source: &Value) -> Value {
    project_physical_profiles(source, true).unwrap()
}

fn hash(command: &str) -> String {
    configuration_identity(command, &[])
}

fn shared() -> Value {
    canonical(&legacy(
        &[("one", "tool"), ("two", "tool")],
        &[("one", "s"), ("two", "s")],
    ))
}

/// Set `tool` stays on disk with no row; row `two` lives on `zed`.
fn orphan_before() -> Value {
    let mut before = canonical(&legacy(
        &[("one", "tool"), ("two", "zed")],
        &[("one", "orphan"), ("two", "mine")],
    ));
    before["agents"] = json!([before["agents"][1].clone()]);
    before
}

fn add_row(incoming: &mut Value, id: &str, command: &str, notes: Option<&str>) {
    incoming["agents"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":id,"label":id,"color":"#123456","baseCommand":command}));
    if let Some(notes) = notes {
        incoming["codingAgentProfiles"]["profilesByAgent"][id] = json!({"B":{"notes":notes}});
    }
}

#[test]
fn t1_deleting_the_last_rows_releases_the_set() {
    let before = shared();
    let mut incoming = view(&before);
    incoming["agents"] = json!([]);
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert!(!sets(&out, "profilesByBaseHash").contains_key(&hash("tool")));
    assert!(!sets(&out, "profileLabelsByBaseHash").contains_key(&hash("tool")));
}

#[test]
fn t2_a_remaining_row_holds_the_set() {
    let before = shared();
    let mut incoming = view(&before);
    incoming["agents"] = json!([before["agents"][0].clone()]);
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(
        sets(&out, "profilesByBaseHash"),
        sets(&before, "profilesByBaseHash")
    );
    assert_eq!(
        sets(&out, "profileLabelsByBaseHash"),
        sets(&before, "profileLabelsByBaseHash")
    );
    // A new alias with default cells joins a held set; it never replaces it.
    let before = canonical(&legacy(&[("one", "tool")], &[("one", "mine")]));
    let mut incoming = view(&before);
    add_row(&mut incoming, "zzz", "tool", None);
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(b_notes(&out, "one"), json!("mine"));
    assert_eq!(b_notes(&out, "zzz"), json!("mine"));
}

#[test]
fn t3_delete_and_import_in_one_save_keeps_the_imported_cells() {
    let before = shared();
    let mut incoming = view(&before);
    incoming["agents"] = json!([]);
    incoming["codingAgentProfiles"]["profilesByAgent"] = json!({});
    add_row(&mut incoming, "new1", "tool", Some("imported"));
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(b_notes(&out, "new1"), json!("imported"));
    assert_eq!(sets(&out, "profilesByBaseHash").len(), 1);
}

#[test]
fn t4_delete_then_import_in_two_saves() {
    let before = shared();
    let mut incoming = view(&before);
    incoming["agents"] = json!([]);
    let first = canonical_profile_source(&before, &incoming, true).unwrap();
    assert!(!sets(&first, "profilesByBaseHash").contains_key(&hash("tool")));
    let mut incoming = view(&first);
    add_row(&mut incoming, "new1", "tool", Some("imported"));
    let out = canonical_profile_source(&first, &incoming, true).unwrap();
    assert_eq!(b_notes(&out, "new1"), json!("imported"));
}

#[test]
fn t5_a_new_row_replaces_a_disk_orphan() {
    let before = orphan_before();
    assert!(sets(&before, "profilesByBaseHash").contains_key(&hash("tool")));
    let mut incoming = view(&before);
    add_row(&mut incoming, "new1", "tool", Some("imported"));
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(b_notes(&out, "new1"), json!("imported"));
    assert_eq!(b_notes(&out, "two"), json!("mine"));
}

#[test]
fn t6_an_untouched_orphan_stays() {
    let before = orphan_before();
    let mut incoming = view(&before);
    add_row(&mut incoming, "new1", "fresh", Some("new"));
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(
        sets(&out, "profilesByBaseHash")[&hash("tool")],
        sets(&before, "profilesByBaseHash")[&hash("tool")]
    );
}

#[test]
fn t7_a_moved_row_takes_its_cells_and_releases_an_unheld_old_set() {
    let before = canonical(&legacy(&[("one", "tool")], &[("one", "mine")]));
    let mut incoming = view(&before);
    incoming["agents"][0]["baseCommand"] = json!("tool --fast");
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert!(!sets(&out, "profilesByBaseHash").contains_key(&hash("tool")));
    assert!(!sets(&out, "profileLabelsByBaseHash").contains_key(&hash("tool")));
    assert_eq!(b_notes(&out, "one"), json!("mine"));
    // Another saved row on the old hash keeps it.
    let before = shared();
    let mut incoming = view(&before);
    incoming["agents"][0]["baseCommand"] = json!("tool --fast");
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert!(sets(&out, "profilesByBaseHash").contains_key(&hash("tool")));
    assert_eq!(b_notes(&out, "one"), json!("s"));
}

#[test]
fn t8_editing_a_saved_row_onto_an_orphan_saves() {
    let before = orphan_before();
    let mut incoming = view(&before);
    incoming["agents"][0]["baseCommand"] = json!("tool");
    let out = canonical_profile_source(&before, &incoming, true).unwrap();
    assert_eq!(b_notes(&out, "two"), json!("mine"));
    assert_eq!(sets(&out, "profilesByBaseHash").len(), 1);
}

#[test]
fn t9_a_new_row_on_a_held_set_with_other_cells_still_conflicts() {
    let before = canonical(&legacy(&[("one", "tool")], &[("one", "mine")]));
    let mut incoming = view(&before);
    add_row(&mut incoming, "new1", "tool", Some("other"));
    assert!(canonical_profile_source(&before, &incoming, true)
        .unwrap_err()
        .contains("sourceProfileConflict"));
}

#[test]
fn t10_save_replaces_a_disk_orphan_and_keeps_it_on_reload() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(SETTINGS_FILE_NAME);
    write_source(&path, &orphan_before());
    let mut settings = load_settings_for_cli_from_path(&path);
    let mut row = settings.agents[0].clone();
    row.id = "new1".into();
    row.command = "tool".into();
    settings.agents.push(row);
    let mut cells = settings.coding_agent_profiles.profiles_by_agent["two"].clone();
    cells.get_mut("B").unwrap().notes = "imported".into();
    settings
        .coding_agent_profiles
        .profiles_by_agent
        .insert("new1".into(), cells);
    let saved = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    assert_eq!(
        saved.coding_agent_profiles.profiles_by_agent["new1"]["B"].notes,
        "imported"
    );
    let reloaded = load_settings_for_cli_from_path(&path);
    let again = save_settings_to_path_preserving_project_paths(&reloaded, &path).unwrap();
    assert_eq!(
        again.coding_agent_profiles.profiles_by_agent["new1"]["B"].notes,
        "imported"
    );
}

#[test]
fn t11_save_edits_a_saved_row_onto_a_disk_orphan() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(SETTINGS_FILE_NAME);
    write_source(&path, &orphan_before());
    let mut settings = load_settings_for_cli_from_path(&path);
    settings.agents[0].command = "tool".into();
    let saved = save_settings_to_path_preserving_project_paths(&settings, &path).unwrap();
    assert_eq!(
        saved.coding_agent_profiles.profiles_by_agent["two"]["B"].notes,
        "mine"
    );
}

#[test]
fn t12_a_second_live_row_on_one_identity_is_still_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(SETTINGS_FILE_NAME);
    write_source(&path, &orphan_before());
    let mut settings = load_settings_for_cli_from_path(&path);
    let mut row = settings.agents[0].clone();
    row.id = "new1".into();
    settings.agents.push(row);
    assert!(
        save_settings_to_path_preserving_project_paths(&settings, &path)
            .unwrap_err()
            .contains("DuplicateConfigurationIdentity")
    );
}
