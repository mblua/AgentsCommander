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
    let path = crate::config::projects::display_canonical(
        &project.path().canonicalize().unwrap().to_string_lossy(),
    );
    let settings = new_settings_state(AppSettings {
        project_paths: vec![path.clone()],
        ..Default::default()
    });
    let instance = tempfile::tempdir().unwrap();
    let file = crate::config::settings::settings_fixture_path(instance.path());
    std::fs::write(
        &file,
        json!({"defaultShell":"sh","defaultShellArgs":[],"projectPaths":[path]}).to_string(),
    )
    .unwrap();
    let target = Some(crate::config::settings::SettingsFileTarget::for_test_path(
        &file,
    ));
    let empty = tempfile::tempdir().unwrap();
    let empty_file = crate::config::settings::settings_fixture_path(empty.path());
    std::fs::write(
        &empty_file,
        json!({"defaultShell":"sh","defaultShellArgs":[],"projectPaths":[]}).to_string(),
    )
    .unwrap();
    let empty_target = Some(SettingsFileTarget::for_test_path(&empty_file));
    let empty_state = new_settings_state(AppSettings::default());
    for (state, isolated) in [(&settings, empty_target), (&empty_state, target.clone())] {
        assert!(get_project_color_inner(state, &path, isolated.clone())
            .await
            .is_err());
        assert!(
            set_project_color_inner(state, &path, json!("blue"), isolated)
                .await
                .is_err()
        );
    }
    let alias = format!("{path}/.");
    assert!(get_project_color_inner(&settings, &alias, target.clone())
        .await
        .is_err());
    assert!(
        set_project_color_inner(&settings, &alias, json!("blue"), target.clone())
            .await
            .is_err()
    );
    assert_eq!(
        get_project_color_inner(&settings, &path, target.clone())
            .await
            .unwrap()
            .0,
        None
    );
    for expected in [Some("blue".to_string()), None] {
        let saved = set_project_color_inner(&settings, &path, json!(expected), target.clone())
            .await
            .unwrap();
        assert_eq!(saved, expected);
        assert_eq!(
            get_project_color_inner(&settings, &path, target.clone())
                .await
                .unwrap()
                .0,
            expected
        );
        assert_eq!(
            project_color_updated_payload(&path, &saved),
            json!({"projectPath": path, "color": expected})
        );
    }
}

#[test]
fn project_color_registry_writer_serializes_with_remove_in_both_orders() {
    use crate::config::project_settings::{palette_snapshot_before_publish, PROJECT_SETTINGS_FILE};
    use crate::config::settings::AppSettings;
    use std::sync::Barrier;
    for writer_first in [true, false] {
        let project = project_with_ac_root();
        let path = project.path().to_str().unwrap().to_owned();
        std::fs::write(
            project.path().join(".ac").join(PROJECT_SETTINGS_FILE),
            br#"{"projectColor":"rose"}"#,
        )
        .unwrap();
        let instance = tempfile::tempdir().unwrap();
        let dir = instance.path();
        let file = crate::config::settings::settings_fixture_path(dir);
        let target = SettingsFileTarget::for_test_path(&file);
        let current = AppSettings::default();
        let palette = dir.join("project-colors.json");
        let before = br#"{"colors":["rose"]}"#;
        std::fs::write(&palette, before).unwrap();
        let start = Barrier::new(2);
        let attempt = Barrier::new(2);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                if !writer_first {
                    start.wait();
                    attempt.wait();
                }
                let mut tx = target.begin_project_paths(&AppSettings::default()).unwrap();
                if writer_first {
                    start.wait();
                    attempt.wait();
                } else {
                    let bytes = std::fs::read(&palette).unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Value>(&bytes).unwrap()["colors"],
                        json!([])
                    );
                }
                let mut fresh = tx.fresh_settings().clone();
                tx.refresh_raw_projects(&mut fresh).unwrap();
                fresh.project_paths.push(path.clone());
                fresh.project_path = Some(path.clone());
                crate::config::settings::resync_project_state_from_runtime(&mut fresh);
                tx.commit_project_groups(&fresh, true, true).unwrap();
            });
            if writer_first {
                start.wait();
                attempt.wait();
            }
            let result = target.with_registered_projects(&current, false, |dir, projects| {
                palette_snapshot_before_publish(
                    dir,
                    || (projects.active, projects.archived, projects.complete),
                    Some(PaletteEdit::Remove("rose")),
                    || {
                        if !writer_first {
                            let contended = scope
                                .spawn(|| target.project_lock_contended())
                                .join()
                                .unwrap();
                            start.wait();
                            attempt.wait();
                            assert!(contended, "registry lock released before publication");
                        }
                    },
                )
            });
            assert_eq!(result.is_err(), writer_first);
            writer.join().unwrap();
        });
        if writer_first {
            assert_eq!(std::fs::read(&palette).unwrap(), before);
        }
        let snap = target
            .with_registered_projects(&current, false, |dir, projects| {
                palette_snapshot(
                    dir,
                    || (projects.active, projects.archived, projects.complete),
                    None,
                )
            })
            .unwrap();
        assert!(snap.complete);
        assert_eq!(snap.colors, vec![("rose".to_string(), 1)]);
        assert_eq!(snap.changed, !writer_first);
    }
}
