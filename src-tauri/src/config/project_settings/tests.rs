use super::*;
use serde_json::json;

mod b4a;

fn project_with_ac_root() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(temp.path().join(".ac")).expect("create .ac");
    temp
}

// B4a: literal oracles: no test here composes either name from a
// production constant, so a rename to the wrong name cannot stay green.
fn settings_path(project: &Path) -> PathBuf {
    project.join(".ac").join("settings.50.personal.no-git.json")
}

fn legacy_settings_path(project: &Path) -> PathBuf {
    project.join(".ac").join("project-settings.json")
}

fn group(id: &str, name: &str, regex: &str) -> WorkgroupGroup {
    WorkgroupGroup {
        id: id.to_string(),
        name: name.to_string(),
        regex: regex.to_string(),
        favorite: false,
    }
}

fn config_with_groups(groups: Vec<WorkgroupGroup>) -> WorkgroupGroupsConfig {
    WorkgroupGroupsConfig {
        groups,
        show_all: true,
        show_ungrouped: true,
        non_stop: None,
    }
}

#[test]
fn legacy_group_json_defaults_favorite_false() {
    let legacy = r#"{"groups":[{"id":"bots","name":"BOTS","regex":"^(wg-9)$"}]}"#;
    let config: WorkgroupGroupsConfig = serde_json::from_str(legacy).expect("parse legacy");
    assert!(!config.groups[0].favorite);
}

#[test]
fn favorite_flag_round_trips_through_save_load() {
    let project = project_with_ac_root();
    let mut config = config_with_groups(vec![
        group("bots", "BOTS", "^(wg-9)$"),
        group("ui", "UI", "^(wg-1)$"),
    ]);
    config.groups[0].favorite = true;

    save_workgroup_groups(project.path(), config.clone()).expect("save");
    let reloaded = load_workgroup_groups(project.path()).expect("reload");

    assert_eq!(reloaded, config);
    let persisted: Value = serde_json::from_str(
        &std::fs::read_to_string(settings_path(project.path())).expect("read"),
    )
    .expect("parse");
    assert_eq!(persisted["groups"][0]["favorite"], true);
    // A NON-favorited group must still emit `false` on disk. Guard against a
    // `skip_serializing_if` creeping in later and handing the frontend `undefined`
    // where it expects a concrete boolean.
    assert_eq!(persisted["groups"][1]["favorite"], false);
}

fn populated_non_stop() -> NonStopGroupConfig {
    NonStopGroupConfig {
        show: true,
        name: "Watchers".to_string(),
        regex: "^(wg-1)$".to_string(),
        tolerance_seconds: 45,
        telegram: NonStopTelegramConfig {
            enabled: true,
            bot_id: Some("bot-7".to_string()),
        },
        sound: NonStopSoundConfig {
            enabled: true,
            seconds: 5,
        },
        // Deliberately `true`, not `false`: `false` here would be
        // indistinguishable from the serde default, so the existing round trips
        // would not actually exercise the new field.
        favorite: true,
    }
}

#[test]
fn missing_project_settings_returns_default_groups_config() {
    let project = project_with_ac_root();

    let loaded = load_workgroup_groups(project.path()).expect("load groups");

    assert_eq!(loaded, WorkgroupGroupsConfig::default());
    assert!(!settings_path(project.path()).exists());
}

#[test]
fn empty_object_deserializes_to_defaults() {
    let project = project_with_ac_root();
    std::fs::write(settings_path(project.path()), "{}").expect("write settings");

    let loaded = load_workgroup_groups(project.path()).expect("load groups");

    assert_eq!(loaded, WorkgroupGroupsConfig::default());
}

#[test]
fn partial_json_with_only_groups_defaults_toggles_true() {
    let project = project_with_ac_root();
    std::fs::write(
        settings_path(project.path()),
        r#"{"groups":[{"id":"bots","name":"BOTS","regex":"^(wg-9)$"}]}"#,
    )
    .expect("write settings");

    let loaded = load_workgroup_groups(project.path()).expect("load groups");

    assert_eq!(loaded.groups, vec![group("bots", "BOTS", "^(wg-9)$")]);
    assert!(loaded.show_all);
    assert!(loaded.show_ungrouped);
}

#[test]
fn load_both_toggles_false_normalizes_show_all_without_rewriting() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    let original = r#"{"groups":[],"showAll":false,"showUngrouped":false}"#;
    std::fs::write(&path, original).expect("write settings");

    let loaded = load_workgroup_groups(project.path()).expect("load groups");

    assert!(loaded.show_all);
    assert!(!loaded.show_ungrouped);
    assert_eq!(
        std::fs::read_to_string(path).expect("read settings"),
        original
    );
}

#[test]
fn save_rejects_both_toggles_false() {
    let project = project_with_ac_root();
    let config = WorkgroupGroupsConfig {
        groups: Vec::new(),
        show_all: false,
        show_ungrouped: false,
        non_stop: None,
    };

    let err = save_workgroup_groups(project.path(), config).expect_err("reject config");

    assert!(err.contains("showAll"), "{err}");
    assert!(!settings_path(project.path()).exists());
}

#[test]
fn save_rejects_invalid_group_structure() {
    let project = project_with_ac_root();
    let oversized_id = "i".repeat(MAX_GROUP_ID_LEN + 1);
    let oversized_name = "n".repeat(MAX_GROUP_NAME_LEN + 1);
    let oversized_regex = "r".repeat(MAX_GROUP_REGEX_LEN + 1);
    let too_many_groups = (0..=MAX_WORKGROUP_GROUPS)
        .map(|idx| group(&format!("g{idx}"), &format!("G{idx}"), ".*"))
        .collect::<Vec<_>>();
    let cases = vec![
        (
            config_with_groups(vec![group(" ", "Name", ".*")]),
            "Group id cannot be blank",
        ),
        (
            config_with_groups(vec![group("dup", "One", ".*"), group("dup", "Two", ".*")]),
            "Duplicate group id",
        ),
        (
            config_with_groups(vec![group("id", " ", ".*")]),
            "Group name cannot be blank",
        ),
        (
            config_with_groups(vec![group("a", "Bots", ".*"), group("b", " bots ", ".*")]),
            "Duplicate group name",
        ),
        (
            config_with_groups(vec![group(&oversized_id, "Name", ".*")]),
            "Group id cannot exceed",
        ),
        (
            config_with_groups(vec![group("id", &oversized_name, ".*")]),
            "Group name cannot exceed",
        ),
        (
            config_with_groups(vec![group("id", "Name", &oversized_regex)]),
            "Group regex cannot exceed",
        ),
        (
            config_with_groups(too_many_groups),
            "At most 80 groups are allowed",
        ),
    ];

    for (config, expected) in cases {
        let err = save_workgroup_groups(project.path(), config).expect_err("reject config");
        assert!(err.contains(expected), "expected {expected:?}, got {err:?}");
    }
    assert!(!settings_path(project.path()).exists());
}

#[test]
fn load_rejects_invalid_group_structure_after_defaults() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    let too_many = (0..=MAX_WORKGROUP_GROUPS)
        .map(|idx| json!({"id": format!("g{idx}"), "name": format!("G{idx}"), "regex": ".*"}))
        .collect::<Vec<_>>();
    let cases = vec![
        (
            json!({"groups":[
                {"id":"dup","name":"One","regex":".*"},
                {"id":"dup","name":"Two","regex":".*"}
            ]}),
            "Duplicate group id",
        ),
        (
            json!({"groups":[
                {"id":"a","name":"Ops","regex":".*"},
                {"id":"b","name":" ops ","regex":".*"}
            ]}),
            "Duplicate group name",
        ),
        (
            json!({"groups":[{"id":"","name":"Name","regex":".*"}]}),
            "Group id cannot be blank",
        ),
        (
            json!({"groups":[{"id":"id","name":"","regex":".*"}]}),
            "Group name cannot be blank",
        ),
        (json!({"groups": too_many}), "At most 80 groups are allowed"),
        (
            json!({"groups":[{"id":"i".repeat(MAX_GROUP_ID_LEN + 1),"name":"Name","regex":".*"}]}),
            "Group id cannot exceed",
        ),
        (
            json!({"groups":[{"id":"id","name":"n".repeat(MAX_GROUP_NAME_LEN + 1),"regex":".*"}]}),
            "Group name cannot exceed",
        ),
        (
            json!({"groups":[
                {"id":"id","name":"Name","regex":"r".repeat(MAX_GROUP_REGEX_LEN + 1)}
            ]}),
            "Group regex cannot exceed",
        ),
    ];

    for (value, expected) in cases {
        std::fs::write(&path, serde_json::to_string(&value).expect("json"))
            .expect("write settings");
        let err = load_workgroup_groups(project.path()).expect_err("reject loaded config");
        assert!(err.contains(expected), "expected {expected:?}, got {err:?}");
    }
}

#[test]
fn save_preserves_unknown_root_keys_and_documented_agents_key() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    let original = json!({
        "agents": [
            {
                "id": "agent_1",
                "label": "Claude Code",
                "command": "codex",
                "color": "#d97706"
            }
        ],
        "tooling": {
            "custom": true
        }
    });
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&original).expect("json"),
    )
    .expect("write settings");
    let config = config_with_groups(vec![group("bots", "BOTS", "^(wg-9)$")]);

    let saved = save_workgroup_groups(project.path(), config).expect("save groups");

    assert_eq!(saved.groups[0].id, "bots");
    let persisted: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read settings"))
            .expect("parse settings");
    assert_eq!(persisted["agents"], original["agents"]);
    assert_eq!(persisted["tooling"], original["tooling"]);
    assert_eq!(persisted["groups"][0]["name"], "BOTS");
    assert_eq!(persisted["showAll"], true);
    assert_eq!(persisted["showUngrouped"], true);
}

#[test]
fn missing_ac_root_returns_error() {
    let project = tempfile::tempdir().expect("tempdir");

    let err = load_workgroup_groups(project.path()).expect_err("missing .ac");

    assert!(err.contains("Project has no .ac directory"), "{err}");
}

#[test]
fn malformed_json_returns_error_and_save_does_not_clobber_file() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    let malformed = "{ invalid";
    std::fs::write(&path, malformed).expect("write settings");

    let load_err = load_workgroup_groups(project.path()).expect_err("reject malformed load");
    assert!(load_err.contains("Failed to parse"), "{load_err}");

    let save_err = save_workgroup_groups(project.path(), WorkgroupGroupsConfig::default())
        .expect_err("reject malformed save");
    assert!(save_err.contains("Failed to parse"), "{save_err}");
    assert_eq!(
        std::fs::read_to_string(path).expect("read settings"),
        malformed
    );
}

#[test]
fn round_trip_save_load_preserves_unknown_root_keys() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    std::fs::write(&path, r#"{"identity":"keep-me","metadata":{"nested":1}}"#)
        .expect("write settings");
    let config = config_with_groups(vec![group("dev", "Dev", "wg-.*")]);

    let saved = save_workgroup_groups(project.path(), config).expect("save groups");
    let loaded = load_workgroup_groups(project.path()).expect("load groups");
    save_workgroup_groups(project.path(), loaded).expect("save loaded groups");

    assert_eq!(saved.groups[0].regex, "wg-.*");
    let persisted: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read settings"))
            .expect("parse settings");
    assert_eq!(persisted["identity"], "keep-me");
    assert_eq!(persisted["metadata"]["nested"], 1);
    assert_eq!(persisted["groups"][0]["id"], "dev");
}

#[test]
fn non_object_root_returns_clear_error() {
    let project = project_with_ac_root();
    std::fs::write(settings_path(project.path()), "[]").expect("write settings");

    let err = load_workgroup_groups(project.path()).expect_err("reject non-object root");

    assert!(err.contains("must be a JSON object"), "{err}");
}

// ---- Non-stop config (Change B) ----

#[test]
fn non_stop_defaults_none_for_legacy_json() {
    let legacy = concat!(
        r#"{"groups":[{"id":"bots","name":"BOTS","regex":"^(wg-9)$"}],"#,
        r#""showAll":true,"showUngrouped":true}"#
    );
    let config: WorkgroupGroupsConfig = serde_json::from_str(legacy).expect("parse legacy");
    assert_eq!(config.non_stop, None);
}

#[test]
fn normalize_migrates_legacy_non_stop_default_name() {
    let project = project_with_ac_root();
    let raw = json!({
        "groups": [],
        "showAll": true,
        "showUngrouped": true,
        "nonStop": {
            "show": true,
            "name": LEGACY_NON_STOP_NAME,
            "regex": "(?!)",
            "toleranceSeconds": 30,
            "telegram": {"enabled": false},
            "sound": {"enabled": false, "seconds": 3}
        }
    });
    std::fs::write(
        settings_path(project.path()),
        serde_json::to_string(&raw).expect("json"),
    )
    .expect("write settings");

    let loaded = load_workgroup_groups(project.path()).expect("load groups");
    let ns = loaded.non_stop.expect("nonStop present");

    assert_eq!(ns.name, DEFAULT_NON_STOP_NAME);
}

#[test]
fn save_persists_non_stop_and_preserves_unknown_keys() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    std::fs::write(
        &path,
        r#"{"agents":[{"id":"a1"}],"tooling":{"custom":true}}"#,
    )
    .expect("write settings");
    let config = WorkgroupGroupsConfig {
        groups: vec![group("bots", "BOTS", "^(wg-9)$")],
        show_all: true,
        show_ungrouped: true,
        non_stop: Some(populated_non_stop()),
    };

    save_workgroup_groups(project.path(), config).expect("save groups");
    let reloaded = load_workgroup_groups(project.path()).expect("reload groups");

    assert_eq!(reloaded.non_stop, Some(populated_non_stop()));
    let persisted: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read settings"))
            .expect("parse settings");
    assert_eq!(persisted["agents"][0]["id"], "a1");
    assert_eq!(persisted["tooling"]["custom"], true);
    assert_eq!(persisted["nonStop"]["name"], "Watchers");
    assert_eq!(persisted["nonStop"]["toleranceSeconds"], 45);
    assert_eq!(persisted["nonStop"]["telegram"]["botId"], "bot-7");
    assert_eq!(persisted["nonStop"]["sound"]["seconds"], 5);
}

#[test]
fn save_none_removes_stale_non_stop_key() {
    let project = project_with_ac_root();
    let path = settings_path(project.path());
    let with_ns = WorkgroupGroupsConfig {
        groups: Vec::new(),
        show_all: true,
        show_ungrouped: true,
        non_stop: Some(populated_non_stop()),
    };
    save_workgroup_groups(project.path(), with_ns).expect("save with nonStop");
    // Sanity: the key is on disk before removal.
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
    assert!(before.get("nonStop").is_some());

    let without_ns = WorkgroupGroupsConfig {
        groups: Vec::new(),
        show_all: true,
        show_ungrouped: true,
        non_stop: None,
    };
    save_workgroup_groups(project.path(), without_ns).expect("save without nonStop");

    let after: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
    assert!(
        after.get("nonStop").is_none(),
        "stale nonStop key must be removed, got {after}"
    );
    let reloaded = load_workgroup_groups(project.path()).expect("reload");
    assert_eq!(reloaded.non_stop, None);
}

#[test]
fn non_stop_round_trips() {
    let project = project_with_ac_root();
    let config = WorkgroupGroupsConfig {
        groups: vec![group("dev", "Dev", "wg-.*")],
        show_all: true,
        show_ungrouped: false,
        non_stop: Some(populated_non_stop()),
    };

    save_workgroup_groups(project.path(), config.clone()).expect("save");
    let reloaded = load_workgroup_groups(project.path()).expect("reload");

    assert_eq!(reloaded, config);
}

#[test]
fn legacy_non_stop_json_defaults_favorite_false() {
    let legacy = concat!(
        r#"{"groups":[],"nonStop":{"show":true,"name":"Watchers","regex":"^(wg-1)$","#,
        r#""toleranceSeconds":30,"telegram":{"enabled":false},"#,
        r#""sound":{"enabled":false,"seconds":3}}}"#
    );
    let config: WorkgroupGroupsConfig = serde_json::from_str(legacy).expect("parse legacy");
    assert!(!config.non_stop.expect("nonStop present").favorite);
}

#[test]
fn non_stop_favorite_round_trips_and_emits_false_when_unset() {
    let project = project_with_ac_root();
    let config = WorkgroupGroupsConfig {
        groups: Vec::new(),
        show_all: true,
        show_ungrouped: true,
        non_stop: Some(populated_non_stop()), // favorite: true
    };

    save_workgroup_groups(project.path(), config.clone()).expect("save");
    let reloaded = load_workgroup_groups(project.path()).expect("reload");
    assert_eq!(reloaded, config);
    let persisted: Value = serde_json::from_str(
        &std::fs::read_to_string(settings_path(project.path())).expect("read"),
    )
    .expect("parse");
    assert_eq!(persisted["nonStop"]["favorite"], true);

    // A NON-favorited Non-stop must still emit an
    // explicit `false` on disk, or a later `skip_serializing_if` would hand the
    // frontend `undefined` where it expects a concrete boolean.
    let mut off = config;
    off.non_stop.as_mut().expect("nonStop").favorite = false;
    save_workgroup_groups(project.path(), off).expect("save non-favorite");
    let persisted: Value = serde_json::from_str(
        &std::fs::read_to_string(settings_path(project.path())).expect("read"),
    )
    .expect("parse");
    assert_eq!(persisted["nonStop"]["favorite"], false);
}

#[test]
fn non_stop_favorite_survives_deserialization_from_frontend_json() {
    let project = project_with_ac_root();
    // The shape `update_project_groups` receives from the store, favorite included.
    let incoming = concat!(
        r#"{"groups":[],"showAll":true,"showUngrouped":true,"#,
        r#""nonStop":{"show":true,"name":"Watchers","regex":"^(wg-1)$","#,
        r#""toleranceSeconds":30,"telegram":{"enabled":false},"#,
        r#""sound":{"enabled":false,"seconds":3},"favorite":true}}"#
    );
    let config: WorkgroupGroupsConfig = serde_json::from_str(incoming).expect("parse incoming");
    assert!(config.non_stop.as_ref().expect("nonStop present").favorite);

    save_workgroup_groups(project.path(), config).expect("save");
    let reloaded = load_workgroup_groups(project.path()).expect("reload");
    assert!(reloaded.non_stop.expect("nonStop present").favorite);
}

#[test]
fn normalize_clamps_out_of_range_non_stop_and_keeps_groups() {
    let project = project_with_ac_root();
    // 2 valid groups + a nonStop with tolerance 0 and sound.seconds 999.
    let raw = json!({
        "groups": [
            {"id":"a","name":"Alpha","regex":"^(wg-1)$"},
            {"id":"b","name":"Beta","regex":"^(wg-2)$"}
        ],
        "showAll": true,
        "showUngrouped": true,
        "nonStop": {
            "show": true,
            "name": "Watch",
            "regex": "^(wg-1)$",
            "toleranceSeconds": 0,
            "telegram": {"enabled": false},
            "sound": {"enabled": true, "seconds": 999}
        }
    });
    std::fs::write(
        settings_path(project.path()),
        serde_json::to_string(&raw).expect("json"),
    )
    .expect("write settings");

    let loaded = load_workgroup_groups(project.path()).expect("load must not error");

    assert_eq!(loaded.groups.len(), 2, "groups must survive a bad nonStop");
    let ns = loaded.non_stop.expect("nonStop present");
    assert_eq!(ns.tolerance_seconds, 1, "tolerance clamped up to 1");
    assert_eq!(ns.sound.seconds, 60, "sound seconds clamped down to 60");
}

/// B4a E5: the three-way layer-50 chain. Deliberately absent from
/// `live_names_are_the_target_names` (`config/instance_gitignore.rs`): naming
/// `project_settings` there would widen the frozen super-reference table of
/// `tests/instance_gitignore_layering.rs`, which keeps that module at arm's
/// length from `project_settings`, a neighbour of the cycle through
/// `web::commands`.
#[test]
fn project_settings_file_is_the_layer_50_settings_name() {
    use crate::config::instance_artifacts::{
        PROJECT_SETTINGS_TARGET_NAME, SETTINGS_LOCAL_TARGET_NAME,
    };
    assert_eq!(PROJECT_SETTINGS_FILE, PROJECT_SETTINGS_TARGET_NAME);
    assert_eq!(PROJECT_SETTINGS_TARGET_NAME, SETTINGS_LOCAL_TARGET_NAME);
    assert_eq!(PROJECT_SETTINGS_FILE, "settings.50.personal.no-git.json");
}

#[test]
fn issue_3361_settings_ignore_rows_preserve_prefix_and_errors() {
    for prefix in [None, Some("sentinel\n"), Some("sentinel")] {
        let temp = project_with_ac_root();
        let ac_root = temp.path().join(".ac");
        let path = ac_root.join(".gitignore");
        if let Some(prefix) = prefix {
            std::fs::write(&path, prefix).unwrap();
        }
        ensure_project_settings_ignore_rows(&ac_root).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let expected_prefix = if prefix.is_some() { "sentinel\n" } else { "" };
        assert!(
            content.starts_with(expected_prefix),
            "prefix lost: {content:?}"
        );
        for (row, _) in naming_migration::project_settings_ignore_rows() {
            assert!(content.lines().any(|line| line == row));
        }
        ensure_project_settings_ignore_rows(&ac_root).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }
    let temp = project_with_ac_root();
    let ac_root = temp.path().join(".ac");
    let path = ac_root.join(".gitignore");
    std::fs::create_dir(&path).unwrap();
    let refusal = ensure_project_settings_ignore_rows(&ac_root).unwrap_err();
    match refusal {
        naming_migration::Refusal::Io(message) => {
            assert!(message.starts_with(&format!("failed to read {}:", path.display())));
        }
        other @ naming_migration::Refusal::LockUnavailable => {
            panic!("unexpected refusal: {other:?}")
        }
    }
    assert!(path.is_dir());
    assert!(!settings_path(temp.path()).exists());
}

fn color_inventory(dir: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(color_inventory(&path));
            entries.insert(path, None);
        } else {
            entries.insert(path.clone(), Some(std::fs::read(path).unwrap()));
        }
    }
    entries
}

#[test]
fn archived_color_reads_never_migrate_or_create_files() {
    let temp = project_with_ac_root();
    let project = temp.path();
    let journal = project.join("journal");
    std::fs::create_dir(&journal).unwrap();
    let current = settings_path(project);
    let legacy = legacy_settings_path(project);
    for (path, expected) in [(&legacy, None), (&current, Some("rose"))] {
        std::fs::write(path, r#"{"projectColor":"rose"}"#).unwrap();
        let before = color_inventory(project);
        assert_eq!(
            load_project_color_in(project, Some(&journal))
                .unwrap()
                .as_deref(),
            expected
        );
        assert_eq!(color_inventory(project), before);
    }
}

#[test]
fn project_color_palette_reset_and_path_isolation() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a/project");
    let b = temp.path().join("b/project");
    let journal = Some(temp.path());
    for project in [&a, &b] {
        std::fs::create_dir_all(project.join(".ac")).unwrap();
        assert_eq!(load_project_color(project).unwrap(), None);
    }
    let before = color_inventory(temp.path());
    assert!(save_project_color_in(&a, Some("Blue"), journal).is_err());
    assert_eq!(color_inventory(temp.path()), before);
    for name in [
        "indigo", "blue", "teal", "green", "amber", "orange", "rose", "violet",
    ] {
        save_project_color_in(&a, Some(name), journal).unwrap();
        assert_eq!(load_project_color(&a).unwrap().as_deref(), Some(name));
        assert_eq!(load_project_color(&b).unwrap(), None);
    }
    save_project_color_in(&a, None, journal).unwrap();
    assert_eq!(load_project_color(&a).unwrap(), None);
    for unknown in [json!("purple"), json!(1), Value::Null] {
        let object = json!({"projectColor": unknown});
        std::fs::write(settings_path(&a), object.to_string()).unwrap();
        assert_eq!(load_project_color(&a).unwrap(), None);
    }
}

#[test]
fn color_and_groups_preserve_each_others_fields_after_migration() {
    let temp = project_with_ac_root();
    let project = temp.path();
    let dir = tempfile::tempdir().unwrap();
    let journal = Some(dir.path());
    std::fs::write(legacy_settings_path(project), r#"{"other":[42]}"#).unwrap();
    save_project_color_in(project, Some("blue"), journal).unwrap();
    assert!(!legacy_settings_path(project).exists());
    let mut groups = config_with_groups(vec![group("id", "Group", ".*")]);
    groups.non_stop = Some(populated_non_stop());
    save_workgroup_groups_in(project, groups.clone(), journal).unwrap();
    assert_eq!(
        load_project_color(project).unwrap().as_deref(),
        Some("blue")
    );
    for color in [Some("green"), None] {
        save_project_color_in(project, color, journal).unwrap();
        assert_eq!(load_workgroup_groups_in(project, journal).unwrap(), groups);
        let data = std::fs::read(settings_path(project)).unwrap();
        let object: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(object["other"], json!([42]));
        assert_eq!(object.get("projectColor"), color.map(Value::from).as_ref());
    }
}

#[test]
fn color_refuses_invalid_documents_without_replacing_them() {
    let temp = project_with_ac_root();
    let project = temp.path();
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(project);
    for bytes in [b"[".as_slice(), b"[]", b"null", b"\xff"] {
        std::fs::write(&path, bytes).unwrap();
        assert!(load_project_color(project).is_err());
        assert!(save_project_color_in(project, Some("blue"), Some(dir.path())).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn color_rejects_directories_and_simulated_links() {
    use crate::filesystem::local_config::validate_config_type;
    assert!(validate_config_type(true, true, false).is_err());
    assert!(validate_config_type(true, false, true).is_err());
    let temp = project_with_ac_root();
    let project = temp.path();
    let dir = tempfile::tempdir().unwrap();
    for path in [settings_path(project), legacy_settings_path(project)] {
        std::fs::create_dir(&path).unwrap();
        let before = color_inventory(project);
        if path == settings_path(project) {
            assert!(load_project_color(project).is_err());
        }
        assert!(save_project_color_in(project, Some("blue"), Some(dir.path())).is_err());
        assert_eq!(color_inventory(project), before);
        std::fs::remove_dir(path).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn color_fifo_refusal_releases_both_locks() {
    use crate::config::local_config_io::update_project_color_object;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;

    let temp = project_with_ac_root();
    let project = temp.path();
    let other = project_with_ac_root();
    let dir = tempfile::tempdir().unwrap();
    let journal = Some(dir.path());
    project_settings_path_in(project, journal).unwrap();
    let path = settings_path(project);
    let fifo = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: fifo owns the NUL-terminated path for the duration of the call.
    let result = unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    drop(palette_lock(dir.path()).unwrap());
    let before = color_inventory(dir.path());
    assert!(load_project_color(project).is_err());
    assert!(save_project_color_in(project, Some("rose"), journal).is_err());
    assert!(
        update_project_color_object(&path, false, None, |_| panic!("unexpected mutation")).is_err()
    );
    assert!(std::fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_fifo());
    assert_eq!(color_inventory(dir.path()), before);
    save_project_color_in(other.path(), Some("green"), journal).unwrap();
    std::fs::remove_file(path).unwrap();
    save_project_color_in(project, Some("rose"), journal).unwrap();
    assert_eq!(
        load_project_color(project).unwrap().as_deref(),
        Some("rose")
    );
}

#[test]
fn color_write_lock_failure_preserves_original_bytes() {
    let temp = project_with_ac_root();
    let project = temp.path();
    let dir = tempfile::tempdir().unwrap();
    let journal = Some(dir.path());
    save_project_color_in(project, Some("rose"), journal).unwrap();
    let path = settings_path(project);
    let bytes = std::fs::read(&path).unwrap();
    let lock = path.with_file_name(format!(".{PROJECT_SETTINGS_FILE}.lock"));
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(lock).unwrap();
    assert!(save_project_color_in(project, None, journal).is_err());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

fn empty_registry() -> (Vec<PathBuf>, Vec<PathBuf>, bool) {
    (vec![], vec![], true)
}

#[test]
fn project_color_palette_empty_restart_and_canonical_values() {
    use PaletteEdit::{Add, Remove};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let file = dir.join("project-colors.json");
    let query = |edit| palette_snapshot(dir, empty_registry, edit);
    assert_eq!(query(None).unwrap().colors.len(), 8);
    assert!(!file.exists());
    assert!(query(Some(Add("#4338CA"))).is_err());
    std::fs::write(&file, r#"{"colors":[],"other":3}"#).unwrap();
    assert_eq!(
        query(Some(Add("#4338CA"))).unwrap().colors,
        [("indigo".into(), 0)]
    );
    assert!(query(Some(Add("green"))).is_err());
    assert!(query(Some(Remove("blue"))).is_err());
    query(Some(Remove("indigo"))).unwrap();
    query(Some(Add("#ABCDef"))).unwrap();
    assert_eq!(Palette::read(dir).unwrap().colors, ["#abcdef"]);
    query(Some(Remove("#abcdef"))).unwrap();
    assert!(Palette::read(dir).unwrap().colors.is_empty());
    assert_eq!(
        Palette::read(dir).unwrap().original,
        Some(json!({"other":3,"colors":[]}))
    );
}

#[test]
fn project_color_palette_invalid_and_changed_under_writer() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let file = dir.join("project-colors.json");
    let project = project_with_ac_root();
    std::fs::write(
        settings_path(project.path()),
        r##"{"projectColor":"#112233"}"##,
    )
    .unwrap();
    let registry = || (vec![project.path().to_owned()], vec![], true);
    let empty = r#"{"colors":[]}"#;
    let nested = r#"{"colors":[],"x":{"a":1}}"#;
    for (bad, valid) in [
        (r#"{"colors":["rose"],"colors":[]}"#, empty),
        (r#"{"colors":["rose"],"col\u006frs":[]}"#, empty),
        (r#"{"colors":[],"x":{"a":0,"a":1}}"#, nested),
        (r##"{"colors":["rose","#BE123C"]}"##, empty),
        (r#"{"colors":["__proto__"]}"#, empty),
        (r#"{"colors":["rgb(1,2,3)"]}"#, empty),
        ("{", empty),
        ("[]", empty),
        ("{}", empty),
        (r#"{"colors":null}"#, empty),
        (r#"{"colors":[3]}"#, empty),
    ] {
        std::fs::write(&file, valid).unwrap();
        let captured = Palette::read(dir).unwrap();
        std::fs::write(&file, bad).unwrap();
        assert!(captured.publish(dir).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bad.as_bytes());
        assert!(Palette::read(dir).is_err());
        for edit in [
            None,
            Some(PaletteEdit::Add("#123456")),
            Some(PaletteEdit::Remove("rose")),
        ] {
            assert!(palette_snapshot(dir, registry, edit).is_err());
            assert_eq!(std::fs::read(&file).unwrap(), bad.as_bytes());
        }
        assert_eq!(
            load_project_color(project.path()).unwrap().as_deref(),
            Some("#112233")
        );
    }
}

#[test]
fn project_color_palette_counts_and_reconciliation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let projects = [
        project_with_ac_root(),
        project_with_ac_root(),
        project_with_ac_root(),
    ];
    let [a, b, c] = projects.each_ref().map(|p| p.path().to_owned());
    assert!(save_project_color_in(&a, Some("#abcdef"), Some(dir)).is_err());
    for path in [&a, &b, &c] {
        std::fs::write(settings_path(path), r##"{"projectColor":"#ABCDEF","x":1}"##).unwrap();
    }
    let registry = || (vec![a.clone(), b.clone()], vec![a.clone(), c.clone()], true);
    let before = color_inventory(&a);
    let snapshot = palette_snapshot(dir, registry, None).unwrap();
    assert!(snapshot.complete && snapshot.changed);
    assert_eq!(snapshot.colors.last(), Some(&("#abcdef".into(), 3)));
    assert_eq!(before, color_inventory(&a));
    assert!(!palette_snapshot(dir, registry, None).unwrap().changed);
    let remove = || Some(PaletteEdit::Remove("rose"));
    assert!(palette_snapshot(dir, || (vec![], vec![], false), remove()).is_err());
    std::fs::write(settings_path(&b), "{").unwrap();
    let partial = palette_snapshot(dir, registry, None).unwrap();
    assert!(!partial.complete);
    assert_eq!(partial.colors.last().unwrap().1, 2);
    assert!(palette_snapshot(dir, registry, remove()).is_err());
    save_project_color_in(&a, None, Some(dir)).unwrap();
    assert_eq!(load_project_color(&a).unwrap(), None);
    assert!(std::fs::read_to_string(settings_path(&a))
        .unwrap()
        .contains("\"x\""));
}

#[test]
fn project_color_palette_lock_and_publication_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let lock = palette_lock(dir).unwrap();
    assert!(palette_snapshot(dir, empty_registry, None).is_err());
    drop(lock);
    let path = dir.join("project-colors.json");
    let original = r#"{"colors":[]}"#;
    std::fs::write(&path, original).unwrap();
    let palette = Palette::read(dir).unwrap();
    let result = crate::config::local_config_io::update_color_with_publish(
        &path,
        true,
        palette.original.as_ref(),
        |obj| {
            obj.insert("colors".into(), json!(["blue"]));
            Ok(())
        },
        |_, _| Err("publish failed".into()),
    );
    assert_eq!(result.unwrap_err(), "publish failed");
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn project_color_palette_set_remove_race() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let project = project_with_ac_root();
    let path = project.path();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let set = scope.spawn(|| {
            barrier.wait();
            save_project_color_in(path, Some("rose"), Some(dir))
        });
        barrier.wait();
        let removed = palette_snapshot(
            dir,
            || (vec![path.to_owned()], vec![], true),
            Some(PaletteEdit::Remove("rose")),
        )
        .is_ok();
        assert_ne!(set.join().unwrap().is_ok(), removed);
        assert_eq!(load_project_color(path).unwrap().is_none(), removed);
        assert_eq!(
            Palette::read(dir).unwrap().colors.contains(&"rose".into()),
            !removed
        );
    });
}

#[test]
fn project_color_rejected_remove_defers_reconciliation() {
    let (a, b) = (project_with_ac_root(), project_with_ac_root());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let file = dir.join("project-colors.json");
    let original = r#"{"colors":["rose"]}"#;
    let registry = || (vec![a.path().to_owned(), b.path().to_owned()], vec![], true);
    let custom = r##"{"projectColor":"#112233"}"##;
    std::fs::write(settings_path(a.path()), custom).unwrap();
    for second in ["{", r#"{"projectColor":"rose"}"#] {
        std::fs::write(settings_path(b.path()), second).unwrap();
        std::fs::write(&file, original).unwrap();
        assert!(palette_snapshot(dir, registry, Some(PaletteEdit::Remove("rose"))).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), original.as_bytes());
        assert!(palette_snapshot(dir, registry, None).unwrap().changed);
        assert!(!palette_snapshot(dir, registry, None).unwrap().changed);
        assert_eq!(Palette::read(dir).unwrap().colors, ["rose", "#112233"]);
    }
}
