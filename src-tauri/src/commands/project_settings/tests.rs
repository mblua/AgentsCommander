use super::*;
use crate::config::project_settings::WorkgroupGroup;

fn project_with_ac_root() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(temp.path().join(".ac")).expect("create .ac");
    temp
}

fn sample_config() -> WorkgroupGroupsConfig {
    WorkgroupGroupsConfig {
        groups: vec![WorkgroupGroup {
            id: "bots".to_string(),
            name: "BOTS".to_string(),
            regex: "^(wg-9)$".to_string(),
            favorite: false,
        }],
        show_all: true,
        show_ungrouped: true,
        non_stop: None,
    }
}

#[tokio::test]
async fn get_project_groups_returns_default_for_missing_file() {
    let project = project_with_ac_root();

    let loaded = get_project_groups(project.path().to_string_lossy().to_string())
        .await
        .expect("get groups");

    assert_eq!(loaded, WorkgroupGroupsConfig::default());
}

#[tokio::test]
async fn update_project_groups_round_trips_saved_config() {
    let project = project_with_ac_root();
    let path = project.path().to_string_lossy().to_string();
    let config = sample_config();

    let saved = update_project_groups_inner(&path, config.clone()).expect("update groups");
    let loaded = get_project_groups(path).await.expect("get groups");

    assert_eq!(saved, config);
    assert_eq!(loaded, config);
}

#[tokio::test]
async fn project_color_requires_exact_registration_and_round_trips() {
    use crate::config::settings::{new_settings_state, AppSettings};
    let project = project_with_ac_root();
    let path = project.path().to_string_lossy().into_owned();
    let settings = new_settings_state(AppSettings {
        project_paths: vec![path.clone()],
        ..Default::default()
    });
    let alias = format!("{path}/.");
    assert!(get_project_color_inner(&settings, &alias).await.is_err());
    assert!(set_project_color_inner(&settings, &alias, json!("blue"))
        .await
        .is_err());
    assert_eq!(
        get_project_color_inner(&settings, &path).await.unwrap(),
        None
    );
    for expected in [Some("blue".to_string()), None] {
        let saved = set_project_color_inner(&settings, &path, json!(expected))
            .await
            .unwrap();
        assert_eq!(saved, expected);
        assert_eq!(
            get_project_color_inner(&settings, &path).await.unwrap(),
            expected
        );
        assert_eq!(
            project_color_updated_payload(&path, &saved),
            json!({"projectPath": path, "color": expected})
        );
    }
}
