use super::*;

#[test]
fn open_rejects_empty_path() {
    let mut s = AppSettings::default();
    assert!(matches!(
        register_existing_project(&mut s, ""),
        Err(ProjectError::EmptyPath(_))
    ));
}

#[test]
fn open_rejects_missing_path() {
    let fix = FixtureRoot::new("proj-open-missing");
    let p = fix.path().join("does-not-exist");
    let mut s = AppSettings::default();
    let r = register_existing_project(&mut s, p.to_str().unwrap());
    assert!(matches!(r, Err(ProjectError::PathMissing(_))));
    assert!(s.project_paths.is_empty());
}

#[test]
fn open_rejects_path_without_ac_root() {
    let fix = FixtureRoot::new("proj-open-no-workspace");
    let mut s = AppSettings::default();
    let r = register_existing_project(&mut s, fix.path().to_str().unwrap());
    assert!(matches!(r, Err(ProjectError::AcRootMissing(_))));
    assert!(s.project_paths.is_empty());
}

#[test]
fn open_registers_path_with_ac() {
    let fix = FixtureRoot::new("proj-open-ok");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    let r = register_existing_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(r.registered);
    assert!(!r.created);
    assert_eq!(s.project_paths.len(), 1);
    assert_eq!(s.project_path.as_deref(), Some(r.path.as_str()));
}

#[test]
fn open_rejects_non_ac_root() {
    let fix = FixtureRoot::new("proj-open-invalid-workspace");
    std::fs::create_dir_all(fix.path().join(".workspace")).unwrap();
    let mut s = AppSettings::default();
    let r = register_existing_project(&mut s, fix.path().to_str().unwrap());
    assert!(matches!(r, Err(ProjectError::AcRootMissing(_))));
    assert!(s.project_paths.is_empty());
}

#[test]
fn open_registers_path_when_ac_exists() {
    let fix = FixtureRoot::new("proj-open-both");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    let r = register_existing_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(r.registered);
    assert_eq!(existing_ac_root(fix.path()), Some(fix.path().join(".ac")));
}

#[test]
fn open_is_idempotent_on_repeat_call() {
    let fix = FixtureRoot::new("proj-open-idem");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    let _ = register_existing_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    let r2 = register_existing_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(!r2.registered);
    assert_eq!(s.project_paths.len(), 1);
}

// Case-insensitive, slash-agnostic dedup is a Windows filesystem property.
#[cfg(windows)]
#[test]
fn open_dedup_is_case_insensitive_and_slash_agnostic() {
    let fix = FixtureRoot::new("proj-open-norm");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    // Seed an entry with the exact path
    let original = fix.path().to_string_lossy().to_string();
    let _ = register_existing_project(&mut s, &original).unwrap();
    // Re-register with mixed slash + case
    let mangled = original.replace('\\', "/").to_uppercase();
    let r2 = register_existing_project(&mut s, &mangled).unwrap();
    assert!(!r2.registered, "case+slash variant should dedup");
    assert_eq!(s.project_paths.len(), 1);
    // Original retained, NOT replaced with the mangled form.
    assert_eq!(s.project_paths[0], original);
}

#[cfg(not(windows))]
#[test]
fn open_rejects_case_variant_missing_on_unix() {
    let fix = FixtureRoot::new("proj-open-case-sensitive");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let original = fix.path().to_string_lossy().to_string();
    let mut settings = AppSettings::default();
    register_existing_project(&mut settings, &original).unwrap();
    let result = register_existing_project(&mut settings, &original.to_uppercase());
    assert!(matches!(result, Err(ProjectError::PathMissing(_))));
    assert_eq!(settings.project_paths.len(), 1);
    assert_eq!(settings.project_paths[0], original);
}

// ── register_new_project ─────────────────────────────────────────────

#[test]
fn new_creates_ac_when_missing() {
    let fix = FixtureRoot::new("proj-new-mkdir");
    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(r.created);
    assert!(r.registered);
    assert!(fix.path().join(".ac").is_dir());
    assert!(fix.path().join(".ac").join(".gitignore").is_file());
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME)
        .is_file());
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::COORDINATOR_CONTEXT_TEMPLATE_FILENAME)
        .is_file());
    assert!(!fix.path().join(".ac").join("templates").exists());
}

#[test]
fn new_creates_parent_directory_when_missing() {
    // Covers the `create_dir_all(&abs)` branch in register_new_project
    // for a path whose project folder does NOT yet exist on disk. The
    // existing `new_creates_ac_when_missing` test passes `fix.path()`
    // which `FixtureRoot::new` already created, so the parent-mkdir
    // branch was previously unexercised.
    let fix = FixtureRoot::new("proj-new-parent");
    let nested = fix.path().join("nested-not-yet-created");
    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, nested.to_str().unwrap()).unwrap();
    assert!(r.created, "should report created=true for fresh path");
    assert!(r.registered);
    assert!(nested.is_dir(), "project root should have been created");
    assert!(nested.join(".ac").is_dir());
    assert!(nested.join(".ac").join(".gitignore").is_file());
}

#[test]
fn new_skips_creation_when_ac_already_exists() {
    let fix = FixtureRoot::new("proj-new-existing");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(!r.created);
    assert!(r.registered);
    // gitignore swept opportunistically even though .ac pre-existed
    assert!(fix.path().join(".ac").join(".gitignore").is_file());
}

#[test]
fn new_does_not_overwrite_existing_context_templates() {
    let fix = FixtureRoot::new("proj-new-template-existing");
    let ac_root = fix.path().join(".ac");
    std::fs::create_dir_all(&ac_root).unwrap();
    let agent_template = ac_root.join("Context.AgentsCommander.md");
    let coordinator_template = ac_root.join("Context.coordinator.md");
    std::fs::write(&agent_template, "CUSTOM_AGENT").unwrap();
    std::fs::write(&coordinator_template, "CUSTOM_COORDINATOR").unwrap();

    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();

    assert!(!r.created);
    assert_eq!(
        std::fs::read_to_string(agent_template).unwrap(),
        "CUSTOM_AGENT"
    );
    assert_eq!(
        std::fs::read_to_string(coordinator_template).unwrap(),
        "CUSTOM_COORDINATOR"
    );
}

#[test]
fn new_registration_repairs_a_failed_fresh_context_seed() {
    let fix = FixtureRoot::new("proj-new-template-retry");
    let mut s = AppSettings::default();

    let first_result = prepare_new_project_impl(
        fix.path().to_str().unwrap(),
        None,
        |ac_root, _on_publication| {
            std::fs::write(
                ac_root.join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME),
                crate::config::session_context::get_default_agent_template(),
            )
            .expect("write partial agent context");
            Err("injected seed failure".to_string())
        },
    );

    assert!(matches!(
        first_result,
        Err(ProjectError::ContextTemplatesCreateFailed(_, _))
    ));
    assert!(
        fix.path().join(".ac").exists(),
        "fresh partial .ac directory must remain truthful after seed failure"
    );
    assert!(s.project_paths.is_empty());

    let retry = register_new_project(&mut s, fix.path().to_str().unwrap())
        .expect("retry register new project");

    assert!(!retry.created);
    assert!(retry.registered);
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME)
        .is_file());
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::COORDINATOR_CONTEXT_TEMPLATE_FILENAME)
        .is_file());
}

#[test]
fn new_project_contender_can_complete_on_the_same_visible_root_before_creator_gate() {
    let fix = FixtureRoot::new("proj-new-contender");
    let path = fix.path().to_string_lossy().to_string();
    let creator_path = path.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let creator = std::thread::spawn(move || {
        let prepared = prepare_new_project_impl_with_hook(
            &creator_path,
            None,
            |ac_root, _on_publication| {
                crate::config::session_context::create_default_context_templates(ac_root)
            },
            move |_, created| {
                assert!(created, "creator must own the create_dir win");
                ready_tx.send(()).expect("signal visible root");
                release_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("release creator gate acquisition");
            },
        )
        .expect("creator preparation");
        let created = prepared.created;
        prepared.release();
        created
    });

    ready_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("creator published .ac");
    let mut contender_settings = AppSettings::default();
    let contender = register_new_project(&mut contender_settings, &path)
        .expect("contender completes shared-root setup");
    assert!(!contender.created);
    assert!(contender.registered);
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME)
        .is_file());
    assert!(fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::COORDINATOR_CONTEXT_TEMPLATE_FILENAME)
        .is_file());

    release_tx.send(()).expect("release creator");
    assert!(creator.join().expect("join creator"));
    assert!(fix.path().join(".ac").is_dir());
}

#[test]
fn new_project_creator_failure_after_gate_preserves_contender_output_and_root() {
    // Plan acceptance item 14 (lines 654/765): after the contender acquires/
    // releases the same in-root gate and publishes into the unchanged identity,
    // a creator that fails AFTER acquiring its own gate must not delete the root
    // or the contender's output and must register nothing; a later registration
    // then repairs from the truthful partial state. This directly exercises the
    // plan-line-1214 no-deletion fix in the same-identity contender race
    // (creation intent is revalidation data, never recursive-deletion authority).
    let fix = FixtureRoot::new("proj-new-contender-creator-fails");
    let path = fix.path().to_string_lossy().to_string();
    let creator_path = path.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let creator = std::thread::spawn(move || {
        // The template closure runs post-acquisition (projects.rs create path),
        // so returning Err here is a deterministic "creator fails after its own
        // gate acquisition". It writes nothing, so the contender's published
        // templates must be left untouched. Reduce to a Send-safe result.
        match prepare_new_project_impl_with_hook(
            &creator_path,
            None,
            |_ac_root, _on_publication| Err("injected creator failure after gate".to_string()),
            move |_, created| {
                assert!(created, "creator must own the create_dir win");
                ready_tx.send(()).expect("signal visible root");
                release_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("release creator gate acquisition");
            },
        ) {
            Ok(prepared) => {
                prepared.release();
                Ok(())
            }
            Err(error) => Err(error),
        }
    });

    // Contender uses the same unchanged root while the creator is paused before
    // its own acquisition; it acquires/releases the in-root gate and publishes
    // both templates.
    ready_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("creator published .ac");
    let mut contender_settings = AppSettings::default();
    let contender = register_new_project(&mut contender_settings, &path)
        .expect("contender completes shared-root setup");
    assert!(!contender.created);
    assert!(contender.registered);
    let agent_template = fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME);
    let coordinator_template = fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::COORDINATOR_CONTEXT_TEMPLATE_FILENAME);
    assert!(agent_template.is_file());
    assert!(coordinator_template.is_file());
    let agent_bytes = std::fs::read(&agent_template).expect("read contender agent template");
    let coordinator_bytes =
        std::fs::read(&coordinator_template).expect("read contender coordinator template");

    // Release the creator; it acquires the now-free gate and then fails.
    release_tx.send(()).expect("release creator");
    let creator_result = creator.join().expect("join creator");
    assert!(
        matches!(
            creator_result,
            Err(ProjectError::ContextTemplatesCreateFailed(_, _))
        ),
        "creator must fail after gate acquisition, got {creator_result:?}"
    );

    // Neither the root nor the contender's output was deleted by the failed creator,
    // and the creator registered no incomplete setup.
    assert!(
        fix.path().join(".ac").is_dir(),
        "root must survive creator failure"
    );
    assert!(
        agent_template.is_file(),
        "contender agent template must survive creator failure"
    );
    assert!(
        coordinator_template.is_file(),
        "contender coordinator template must survive creator failure"
    );
    assert_eq!(
        std::fs::read(&agent_template).expect("re-read agent template"),
        agent_bytes,
        "contender agent template bytes must be untouched"
    );
    assert_eq!(
        std::fs::read(&coordinator_template).expect("re-read coordinator template"),
        coordinator_bytes,
        "contender coordinator template bytes must be untouched"
    );

    // A later registration re-runs template ensure under the gate and completes
    // from the truthful partial state (the failed creator registered nothing).
    let mut repair_settings = AppSettings::default();
    let repair = register_new_project(&mut repair_settings, &path)
        .expect("later registration repairs from truthful partial state");
    assert!(!repair.created);
    assert!(repair.registered);
}

#[test]
fn new_project_rejects_a_replaced_root_before_gate_without_touching_replacement() {
    let fix = FixtureRoot::new("proj-new-replaced-root");
    let replacement_marker = fix.path().join(".ac").join("foreign.txt");

    let result = prepare_new_project_impl_with_hook(
        fix.path().to_str().unwrap(),
        None,
        |ac_root, _on_publication| {
            crate::config::session_context::create_default_context_templates(ac_root)
        },
        |ac_root, created| {
            assert!(created);
            let detached = ac_root.with_extension("ac-detached");
            std::fs::rename(ac_root, &detached).expect("detach created root");
            std::fs::create_dir(ac_root).expect("install replacement root");
            std::fs::write(ac_root.join("foreign.txt"), b"FOREIGN")
                .expect("write replacement marker");
        },
    );

    assert!(matches!(
        result,
        Err(ProjectError::ProjectSetupChanged(_, _))
    ));
    assert_eq!(std::fs::read(&replacement_marker).unwrap(), b"FOREIGN");
    assert!(!fix
        .path()
        .join(".ac")
        .join(crate::config::session_context::GLOBAL_CONTEXT_TEMPLATE_FILENAME)
        .exists());
    assert!(!fix.path().join(".ac").join(".seed-manifest.lock").exists());
}

#[test]
fn synchronous_new_project_refreshes_and_saves_disk_authoritative_settings() {
    let fix = FixtureRoot::new("proj-new-sync-settings");
    let settings_path = fix.path().join("settings.json");
    std::fs::create_dir_all(fix.path().join("disk-only/.ac")).unwrap();
    let disk_only = fix.path().join("disk-only").to_string_lossy().to_string();
    let mut disk_settings = AppSettings {
        project_paths: vec![disk_only.clone()],
        project_path: Some(disk_only.clone()),
        ..AppSettings::default()
    };
    crate::config::settings::save_settings_with_project_paths_to_path(
        &disk_settings,
        &settings_path,
    )
    .expect("seed disk settings");
    let sidecar = settings_path.with_file_name("project-paths.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    raw["unknown"] = serde_json::json!({"keep": [1, null, "sentinel"]});
    std::fs::write(&sidecar, serde_json::to_vec(&raw).unwrap()).unwrap();
    disk_settings.project_paths = vec!["stale-memory".to_string()];
    disk_settings.project_path = Some("stale-memory".to_string());
    let project = fix.path().join("new-project");

    let result = register_new_project_with_settings_path(
        &mut disk_settings,
        project.to_str().unwrap(),
        &settings_path,
        None,
    )
    .expect("gated synchronous registration");

    assert!(result.registered);
    let expected_disk_only = super::display_canonical(
        std::fs::canonicalize(&disk_only)
            .unwrap()
            .to_string_lossy()
            .as_ref(),
    );
    let expected_new_project = super::display_canonical(
        std::fs::canonicalize(&result.path)
            .unwrap()
            .to_string_lossy()
            .as_ref(),
    );
    assert_eq!(
        disk_settings.project_paths,
        vec![expected_disk_only, expected_new_project]
    );
    // B3: the file no longer decodes as a whole `AppSettings` (its
    // `agents` moved to the agents file), so the written key is read raw.
    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(settings_path.with_file_name("project-paths.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["unknown"], raw["unknown"]);
    assert_eq!(
        saved["projectPaths"],
        serde_json::json!([disk_only, result.path])
    );
}

#[test]
fn new_backfills_templates_when_ac_already_exists() {
    let fix = FixtureRoot::new("proj-new-template-no-backfill");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();

    let r = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();

    assert!(!r.created);
    assert!(fix
        .path()
        .join(".ac")
        .join("Context.AgentsCommander.md")
        .exists());
    assert!(fix
        .path()
        .join(".ac")
        .join("Context.coordinator.md")
        .exists());
    assert!(!fix.path().join(".ac").join("templates").exists());
}

#[test]
fn new_skips_creation_when_ac_already_exists_via_ac_root_lookup() {
    let fix = FixtureRoot::new("proj-new-existing-lookup");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(!r.created);
    assert!(r.registered);
    assert!(fix.path().join(".ac").is_dir());
}

#[test]
fn new_is_idempotent_for_registration() {
    let fix = FixtureRoot::new("proj-new-idem");
    let mut s = AppSettings::default();
    let _ = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    let r2 = register_new_project(&mut s, fix.path().to_str().unwrap()).unwrap();
    assert!(!r2.created);
    assert!(!r2.registered);
    assert_eq!(s.project_paths.len(), 1);
}

// Stage E clone/no-backfill registration sentinel (plan section 10.3
// item 7, section 12 item 10, acceptance item 28/38): a cloned project
// arrives with its `.ac` already present; registration never recreates it,
// and re-discovery from a fresh settings snapshot neither backfills nor
// duplicates the registration.
#[test]
fn stage_e_registering_a_cloned_project_preserves_ac_and_does_not_duplicate() {
    let fix = FixtureRoot::new("proj-stage-e-clone");
    std::fs::create_dir_all(fix.path().join(".ac")).unwrap();
    let mut settings = AppSettings::default();
    let first = register_new_project(&mut settings, fix.path().to_str().unwrap()).unwrap();
    assert!(!first.created, "an existing .ac is never recreated");
    assert!(first.registered);
    assert!(
        fix.path().join(".ac").is_dir(),
        "the cloned .ac is preserved"
    );

    let mut fresh = AppSettings::default();
    let rediscovered = register_new_project(&mut fresh, fix.path().to_str().unwrap()).unwrap();
    assert!(!rediscovered.created);
    assert_eq!(
        fresh.project_paths.len(),
        1,
        "re-discovering a clone must not duplicate the registration"
    );
    assert!(fix.path().join(".ac").is_dir());
}

#[test]
fn new_rejects_when_path_is_a_regular_file() {
    let fix = FixtureRoot::new("proj-new-file");
    let f = fix.path().join("file.txt");
    std::fs::write(&f, b"x").unwrap();
    let mut s = AppSettings::default();
    let r = register_new_project(&mut s, f.to_str().unwrap());
    assert!(matches!(r, Err(ProjectError::NotADirectory(_))));
    assert!(s.project_paths.is_empty());
}

// ── upsert keeps legacy projectPath in lockstep ───────────────────────

#[test]
fn synchronous_project_checkpoint_compensates_without_reencoding_raw_fields() {
    let fix = FixtureRoot::new("proj-new-sync-checkpoint");
    let path = fix.path().join("legacy-settings.json");
    std::fs::write(&path, b"{}").unwrap();
    let sidecar = path.with_file_name("project-paths.json");
    let raw = serde_json::json!({
        "projectPaths": [], "archivedProjectPaths": {"malformed": true},
        "projectPath": 17, "unknown": {"keep": [null, "sentinel"]}
    });
    std::fs::write(&sidecar, serde_json::to_vec(&raw).unwrap()).unwrap();
    let store = NewProjectSettingsStore::Path(path);
    let mut transaction = store.begin(&AppSettings::default()).unwrap().unwrap();
    let checkpoint = transaction.checkpoint().unwrap();
    let mut replacement = raw.clone();
    replacement["projectPath"] = serde_json::Value::Null;
    replacement["archivedProjectPaths"] = serde_json::json!([]);
    std::fs::write(&sidecar, serde_json::to_vec(&replacement).unwrap()).unwrap();
    transaction.restore_checkpoint(&checkpoint).unwrap();
    let restored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    assert_eq!(restored, raw);
}

// ── #5339: duplicate project folder names ─────────────────────────────

/// Creates `<root>/<rel>/.ac` and returns the project path as text.
fn ac_project_text(root: &Path, rel: &str) -> String {
    create_ac_project(&root.join(rel));
    root.join(rel).to_string_lossy().into_owned()
}

fn settings_with(active: &[&str], archived: &[&str]) -> AppSettings {
    let mut s = AppSettings {
        project_paths: active.iter().map(ToString::to_string).collect(),
        archived_project_paths: archived.iter().map(ToString::to_string).collect(),
        ..AppSettings::default()
    };
    s.project_path = s.project_paths.first().cloned();
    s
}

fn assert_lists(s: &AppSettings, active: &[&str], archived: &[&str]) {
    assert_eq!(s.project_paths, active);
    assert_eq!(s.archived_project_paths, archived);
}

#[test]
fn open_rejects_folder_name_used_by_active_project_ignoring_case() {
    let fix = FixtureRoot::new("proj-dup-active");
    let a = ac_project_text(fix.path(), "a/Foo");
    let b = ac_project_text(fix.path(), "b/foo");
    let mut s = settings_with(&[&a], &[]);
    let err = register_existing_project(&mut s, &b).unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert!(err.to_string().contains(&a), "{err}");
    assert_lists(&s, &[&a], &[]);
}

#[test]
fn open_rejects_folder_name_used_by_archived_project() {
    let fix = FixtureRoot::new("proj-dup-archived");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = ac_project_text(fix.path(), "b/FOO");
    let mut s = settings_with(&[], &[&a]);
    let err = register_existing_project(&mut s, &b).unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert_lists(&s, &[], &[&a]);
}

#[test]
fn reopen_of_active_path_skips_name_check_with_existing_duplicates() {
    let fix = FixtureRoot::new("proj-dup-reopen");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = ac_project_text(fix.path(), "b/foo");
    let mut s = settings_with(&[&a, &b], &[]);
    let r = register_existing_project(&mut s, &a).expect("re-open");
    assert!(!r.registered);
    assert_lists(&s, &[&a, &b], &[]);
}

#[test]
fn unarchive_rejects_name_used_by_other_project() {
    let fix = FixtureRoot::new("proj-dup-unarchive");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = ac_project_text(fix.path(), "b/Foo");
    let mut s = settings_with(&[&a], &[&b]);
    let err = register_existing_project(&mut s, &b).unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert_lists(&s, &[&a], &[&b]);
}

#[test]
fn unarchive_with_unique_name_restores() {
    let fix = FixtureRoot::new("proj-dup-restore");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = ac_project_text(fix.path(), "b/bar");
    let mut s = settings_with(&[&b], &[&a]);
    let r = register_existing_project(&mut s, &a).expect("restore");
    assert!(r.registered);
    assert!(s.archived_project_paths.is_empty());
}

#[test]
fn new_rejects_duplicate_name_without_creating_files() {
    let fix = FixtureRoot::new("proj-dup-new");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = fix.path().join("b/Foo");
    let settings_path = fix.path().join("settings.json");
    let mut s = settings_with(&[&a], &[]);
    let err =
        register_new_project_with_settings_path(&mut s, b.to_str().unwrap(), &settings_path, None)
            .unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert!(!b.exists());
    assert!(!settings_path.exists());
}

#[test]
fn commit_prepared_new_project_rechecks_name() {
    let fix = FixtureRoot::new("proj-dup-commit");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = fix.path().join("b/Foo");
    let prepared = prepare_new_project_impl(b.to_str().unwrap(), None, |ac_root, _| {
        crate::config::session_context::create_default_context_templates(ac_root)
    })
    .expect("prepare");
    let mut s = settings_with(&[&a], &[]);
    let err = commit_prepared_new_project(&mut s, &prepared).unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert_lists(&s, &[&a], &[]);
    prepared.release();
}

#[cfg(unix)]
#[test]
fn reopen_through_symlink_is_same_project() {
    let fix = FixtureRoot::new("proj-dup-symlink");
    let real = ac_project_text(fix.path(), "real/foo");
    std::os::unix::fs::symlink(fix.path().join("real"), fix.path().join("link")).unwrap();
    let link = fix.path().join("link/foo").to_string_lossy().into_owned();

    let mut s = settings_with(&[&link], &[]);
    register_existing_project(&mut s, &real).expect("open real path of linked project");
    assert!(s.project_paths.contains(&link));

    let mut s = settings_with(&[&real], &[]);
    register_existing_project(&mut s, &link).expect("open linked path of real project");
    assert!(s.project_paths.contains(&real));
}

#[test]
fn reopen_with_mid_path_dotdot_is_same_project() {
    let fix = FixtureRoot::new("proj-dup-mid-dotdot");
    let a = ac_project_text(fix.path(), "a/foo");
    std::fs::create_dir_all(fix.path().join("a/x")).unwrap();
    let via = fix.path().join("a/x/../foo");
    let mut s = settings_with(&[&a], &[]);
    register_existing_project(&mut s, via.to_str().unwrap()).expect("same folder");
    assert!(s.project_paths.contains(&a));
}

#[test]
fn open_path_ending_in_dotdot_is_checked() {
    let fix = FixtureRoot::new("proj-dup-open-dotdot");
    let a = ac_project_text(fix.path(), "a/foo");
    ac_project_text(fix.path(), "b/foo");
    std::fs::create_dir_all(fix.path().join("b/foo/sub")).unwrap();
    let via = fix.path().join("b/foo/sub/..");
    let mut s = settings_with(&[&a], &[]);
    let err = register_existing_project(&mut s, via.to_str().unwrap()).unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert_lists(&s, &[&a], &[]);
}

#[test]
fn stored_entry_ending_in_dotdot_is_compared() {
    let fix = FixtureRoot::new("proj-dup-stored-dotdot");
    std::fs::create_dir_all(fix.path().join("b/foo/sub")).unwrap();
    let stored = fix
        .path()
        .join("b/foo/sub/..")
        .to_string_lossy()
        .into_owned();
    let a = ac_project_text(fix.path(), "a/Foo");
    let mut s = settings_with(&[&stored], &[]);
    match register_existing_project(&mut s, &a) {
        Err(ProjectError::DuplicateProjectName { existing_name, .. }) => {
            assert_eq!(existing_name, "foo");
        }
        other => panic!("expected DuplicateProjectName, got {other:?}"),
    }
}

#[test]
fn new_with_path_ending_in_dotdot_is_checked() {
    let fix = FixtureRoot::new("proj-dup-new-dotdot");
    let a = ac_project_text(fix.path(), "a/foo");
    std::fs::create_dir_all(fix.path().join("b/foo/sub")).unwrap();
    let via = fix.path().join("b/foo/sub/..");
    let settings_path = fix.path().join("settings.json");
    let mut s = settings_with(&[&a], &[]);
    let err = register_new_project_with_settings_path(
        &mut s,
        via.to_str().unwrap(),
        &settings_path,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert!(!fix.path().join("b/foo/.ac").exists());
    assert!(!settings_path.exists());
}

#[test]
fn new_with_dotdot_over_missing_folder_is_checked() {
    let fix = FixtureRoot::new("proj-dup-new-missing-dotdot");
    let a = ac_project_text(fix.path(), "a/foo");
    std::fs::create_dir_all(fix.path().join("b/foo")).unwrap();
    let via = fix.path().join("b/foo/sub/..");
    let settings_path = fix.path().join("settings.json");
    let mut s = settings_with(&[&a], &[]);
    let err = register_new_project_with_settings_path(
        &mut s,
        via.to_str().unwrap(),
        &settings_path,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(err, ProjectError::DuplicateProjectName { .. }),
        "{err}"
    );
    assert!(!fix.path().join("b/foo/.ac").exists());
    assert!(!settings_path.exists());
}

#[test]
fn reopen_via_dotdot_with_existing_duplicates_passes() {
    let fix = FixtureRoot::new("proj-dup-dotdot-dups");
    let a = ac_project_text(fix.path(), "a/foo");
    let b = ac_project_text(fix.path(), "b/foo");
    std::fs::create_dir_all(fix.path().join("a/x")).unwrap();
    let via = fix.path().join("a/x/../foo");
    let mut s = settings_with(&[&a, &b], &[]);
    register_existing_project(&mut s, via.to_str().unwrap()).expect("same folder");
}
