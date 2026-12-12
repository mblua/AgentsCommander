use crate::config::coding_agents_catalog::{
    backfill_default_project_skills as backfill, registered_project_roots,
};
use crate::config::root_agent::{
    ensure_default_project_skills, ArmedHook, QUESTION_BOARD_SKILL_CONTENT,
    SELF_HANDOFF_SKILL_CONTENT,
};
use crate::config::settings::{AppSettings, ProjectSkillSeeding};
use crate::config::shared_locations::PROJECT_SKILLS_DIR;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const QB: &str = "question-board";
const SH: &str = "self-handoff";

fn project(temp: &Path, name: &str) -> String {
    let dir = temp.join(name);
    fs::create_dir_all(dir.join(".ac")).unwrap();
    let canonical = fs::canonicalize(dir).unwrap();
    crate::config::projects::display_canonical(&canonical.to_string_lossy())
}

fn skills(root: &str) -> PathBuf {
    Path::new(root).join(".ac").join(PROJECT_SKILLS_DIR)
}

fn skill(root: &str, name: &str) -> PathBuf {
    skills(root).join(name).join("SKILL.md")
}

fn with<const N: usize>(qb: bool, sh: bool, roots: [&str; N]) -> AppSettings {
    AppSettings {
        project_skill_seeding: ProjectSkillSeeding::new(qb, sh),
        project_paths: roots.into_iter().map(String::from).collect(),
        ..AppSettings::default()
    }
}

fn check(root: &str, qb: bool, sh: bool) {
    for (name, enabled, content) in [
        (QB, qb, QUESTION_BOARD_SKILL_CONTENT),
        (SH, sh, SELF_HANDOFF_SKILL_CONTENT),
    ] {
        if enabled {
            assert_eq!(fs::read(skill(root, name)).unwrap(), content.as_bytes());
        } else {
            assert!(!skills(root).join(name).exists());
        }
    }
}

#[test]
fn backfill_adds_missing_skills_to_registered_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let a = project(tmp.path(), "a");
    let b = project(tmp.path(), "b");
    for _ in 0..2 {
        backfill(&with(true, true, [&a, &b]));
        check(&a, true, true);
        check(&b, true, true);
    }
}

#[test]
fn backfill_never_overwrites_user_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let a = project(tmp.path(), "a");
    for name in [QB, SH] {
        fs::create_dir_all(skills(&a).join(name)).unwrap();
        fs::write(skill(&a, name), "mine\n").unwrap();
    }
    backfill(&with(true, true, [&a]));
    for name in [QB, SH] {
        assert_eq!(fs::read(skill(&a, name)).unwrap(), b"mine\n");
    }
}

#[test]
fn off_skill_is_not_created() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, qb, sh) in [("a", false, true), ("b", true, false)] {
        let root = project(tmp.path(), name);
        backfill(&with(qb, sh, [&root]));
        check(&root, qb, sh);
    }
}

#[test]
fn off_skill_existing_copy_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let a = project(tmp.path(), "a");
    fs::create_dir_all(skills(&a).join(QB)).unwrap();
    fs::write(skill(&a, QB), "mine\n").unwrap();
    backfill(&with(false, false, [&a]));
    assert_eq!(fs::read(skill(&a, QB)).unwrap(), b"mine\n");
}

#[test]
fn unknown_saved_switch_skips_all_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let a = project(tmp.path(), "a");
    let mut settings = with(true, true, [&a]);
    settings.project_skill_seeding.mark_unreadable();
    backfill(&settings);
    assert!(!skills(&a).exists());
    fs::create_dir(skills(&a)).unwrap();
    ensure_default_project_skills(&Path::new(&a).join(".ac"), None);
    check(&a, false, false);
}

#[test]
fn one_failing_project_or_skill_does_not_stop_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let a = project(tmp.path(), "a");
    let b = project(tmp.path(), "b");
    fs::create_dir(skills(&b)).unwrap();
    let occupied = [skills(&a), skills(&b).join(SH)];
    for path in &occupied {
        fs::write(path, "mine").unwrap();
    }
    backfill(&with(true, true, [&a, &b]));
    for path in &occupied {
        assert_eq!(fs::read(path).unwrap(), b"mine");
    }
    assert_eq!(
        fs::read(skill(&b, QB)).unwrap(),
        QUESTION_BOARD_SKILL_CONTENT.as_bytes()
    );
}

#[test]
fn relative_and_missing_roots_are_skipped() -> std::io::Result<()> {
    let tmp = tempfile::Builder::new()
        .prefix("5914-rel-")
        .tempdir_in("target")?;
    fs::create_dir_all(tmp.path().join("proj/.ac"))?;
    let cwd = std::env::current_dir()?;
    let rel = tmp
        .path()
        .strip_prefix(&cwd)
        .unwrap_or(tmp.path())
        .join("proj");
    assert!(rel.is_relative());
    backfill(&with(true, true, [&rel.to_string_lossy()]));
    assert!(!skills(&rel.to_string_lossy()).exists());
    backfill(&with(true, true, [&cwd.join(&rel).to_string_lossy()]));
    check(&rel.to_string_lossy(), true, true);
    let gone = cwd.join(tmp.path()).join("gone");
    backfill(&with(true, true, [&gone.to_string_lossy()]));
    assert!(!gone.exists());
    Ok(())
}

#[test]
fn gate_respects_each_flag() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, qb, sh) in [("a", false, true), ("b", true, false)] {
        let root = project(tmp.path(), name);
        let ac = Path::new(&root).join(".ac");
        fs::create_dir(skills(&root)).unwrap();
        let called = Arc::new(AtomicBool::new(false));
        let flag = called.clone();
        let _hook = ArmedHook::new(
            &skill(&root, QB),
            Box::new(move |_| {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            }),
        );
        ensure_default_project_skills(&ac, Some(&ProjectSkillSeeding::new(qb, sh)));
        assert_eq!(called.load(Ordering::SeqCst), qb);
        check(&root, qb, sh);
    }
    let root = project(tmp.path(), "c");
    let ac = Path::new(&root).join(".ac");
    fs::create_dir(skills(&root)).unwrap();
    let qb = skill(&root, QB);
    let _hook = ArmedHook::new(&qb, Box::new(|_| Err("publish failure".into())));
    ensure_default_project_skills(&ac, Some(&ProjectSkillSeeding::new(true, false)));
    assert!(!qb.exists());
    assert!(fs::read_dir(skills(&root).join(QB))
        .unwrap()
        .next()
        .is_none());
}

#[test]
fn boot_step_uses_loaded_settings_and_registered_roots() {
    for readable in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|name| project(tmp.path(), name));
        let path = tmp.path().join("settings.json");
        let mut data = serde_json::json!({
            "defaultShell": "bash", "defaultShellArgs": [], "agents": [],
            "projectPaths": [a, b], "archivedProjectPaths": [c],
            "projectSkillSeeding": {"questionBoard": false}
        });
        if !readable {
            data["defaultShellArgs"] = serde_json::json!(5);
        }
        fs::write(&path, data.to_string()).unwrap();
        let loaded = crate::config::settings::load_settings_for_cli_from_path(&path);
        if readable {
            assert_eq!(
                registered_project_roots(&loaded),
                [PathBuf::from(&a), PathBuf::from(&b)]
            );
        } else {
            assert!(loaded.project_skill_seeding.saved().is_none());
        }
        backfill(&loaded);
        for root in [&a, &b] {
            if readable {
                check(root, false, true);
            } else {
                assert!(!skills(root).exists());
            }
        }
        assert!(!skills(&c).exists());
    }
}
