//! Root Agent path protection, skill provisioning and role file operations.

use super::file_io::{
    cleanup_temp_role, display_path, is_link_or_reparse, paths_equivalent,
    publish_missing_role_file, replace_role_file, sync_role_dir, unique_role_temp_path,
    validate_root_agent_root_path, validate_root_agent_skills_root, write_role_file,
};
use super::skill_files::ensure_default_skill_file;
use crate::config::config_dir;
use crate::config::ROOT_AGENT_DIR_NAME;
use crate::filesystem::agent_files;
use std::path::Path;

pub(crate) struct DefaultRootSkill {
    pub(crate) dir_name: &'static str,
    pub(crate) file_name: &'static str,
    pub(crate) content: &'static str,
    /// Frozen, full-text snapshots of versions of this file that we previously shipped and
    /// now consider defective. An on-disk file whose normalized text equals one of these is a
    /// pristine stale default, safe to rewrite. Anything else is a user edit and is never touched.
    ///
    /// An empty list means "never repair this skill", which is today's behavior exactly.
    pub(crate) legacy_snapshots: &'static [&'static str],
}

pub fn root_agent_dir() -> Result<String, String> {
    let config_dir =
        config_dir().ok_or_else(|| "Could not resolve app config directory".to_string())?;
    Ok(display_path(&config_dir.join(ROOT_AGENT_DIR_NAME)))
}

pub(crate) const MINIMAL_ROOT_ROLE_MD: &str = r"# Role

You are the personal Root Agent for AgentsCommander.
";

pub fn is_root_agent_dir_name(cwd: &str) -> bool {
    Path::new(cwd)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|name| name.eq_ignore_ascii_case(ROOT_AGENT_DIR_NAME))
}

pub fn is_root_agent_path(cwd: &str) -> bool {
    let Ok(root_dir) = root_agent_dir() else {
        return false;
    };
    paths_equivalent(Path::new(cwd), Path::new(&root_dir))
}

/// Refusal-only guard: unresolved identity never permits removal.
pub(crate) fn root_agent_path_requires_protection(cwd: &str) -> bool {
    let Some(config_dir) = crate::config::config_dir() else {
        return true;
    };
    root_agent_path_requires_protection_at(cwd, &config_dir)
}

pub(crate) fn root_agent_path_requires_protection_at(cwd: &str, config_dir: &Path) -> bool {
    let (Ok(supplied), Ok(configured)) = (
        agent_files::canonical_root_agent_path(Path::new(cwd)),
        agent_files::canonical_root_agent_path(&config_dir.join(ROOT_AGENT_DIR_NAME)),
    ) else {
        return true;
    };
    match (
        crate::path_identity::verify_directory(&supplied),
        crate::path_identity::verify_directory(&configured),
    ) {
        (Ok(supplied), Ok(configured)) => supplied.object_id == configured.object_id,
        _ => true,
    }
}

/// Isolated context fixtures use the same canonical path comparison as live
/// Root routing, with an explicit configuration directory and existing roots.
#[cfg(test)]
pub(crate) fn is_root_agent_path_at(cwd: &str, config_dir: &Path) -> bool {
    let configured = config_dir.join(ROOT_AGENT_DIR_NAME);
    Path::new(cwd).is_dir() && configured.is_dir() && paths_equivalent(Path::new(cwd), &configured)
}

/// Read-only proof that `path` is the existing canonical Root Agent directory.
/// This wrapper never provisions or repairs Root state.
pub(crate) fn verify_live_root_agent_path(
    path: &Path,
) -> Result<crate::path_identity::VerifiedPathIdentity, String> {
    let configured = root_agent_dir()?;
    let configured_identity = crate::path_identity::verify_directory(Path::new(&configured))?;
    let supplied_identity = crate::path_identity::verify_directory(path)?;
    if configured_identity.object_id != supplied_identity.object_id {
        return Err("root_identity_invalid".to_string());
    }
    Ok(supplied_identity)
}

pub(crate) fn ensure_default_root_skill_file(
    root_dir: &Path,
    skills_root: &Path,
    skill: &DefaultRootSkill,
) -> Result<(), String> {
    validate_root_agent_root_path(root_dir)?;
    validate_root_agent_skills_root(skills_root)?;
    let skill_dir = skills_root.join(skill.dir_name);
    match agent_files::inspect_root_agent_entry(&skill_dir) {
        Ok(metadata) => {
            if is_link_or_reparse(&metadata) || !metadata.is_dir() {
                return Err(format!(
                    "Root agent default skill path {} exists but is not a regular directory",
                    skill_dir.display()
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match agent_files::create_root_agent_skill_directory(&skill_dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(format!(
                        "Failed to create root agent default skill directory {}: {}",
                        skill_dir.display(),
                        e
                    ));
                }
            }
        }
        Err(e) => {
            return Err(format!(
                "Failed to inspect root agent default skill directory {}: {}",
                skill_dir.display(),
                e
            ));
        }
    }

    validate_root_agent_root_path(root_dir)?;
    validate_root_agent_skills_root(skills_root)?;
    let metadata = agent_files::inspect_root_agent_entry(&skill_dir).map_err(|e| {
        format!(
            "Failed to inspect root agent default skill directory {} after create: {}",
            skill_dir.display(),
            e
        )
    })?;
    if is_link_or_reparse(&metadata) || !metadata.is_dir() {
        return Err(format!(
            "Root agent default skill path {} exists but is not a regular directory",
            skill_dir.display()
        ));
    }

    let skill_path = skill_dir.join(skill.file_name);
    ensure_default_skill_file(
        root_dir,
        skills_root,
        &skill_path,
        skill.content,
        skill.legacy_snapshots,
    )
}

pub(crate) fn atomic_write_role(role_path: &Path, content: &str) -> Result<(), String> {
    let parent = role_path.parent().ok_or_else(|| {
        format!(
            "Could not resolve parent directory for {}",
            role_path.display()
        )
    })?;
    let temp_path = unique_role_temp_path(role_path);
    let mut file = match agent_files::create_root_agent_stage(&temp_path) {
        Ok(file) => file,
        Err(e) => {
            return Err(format!(
                "Failed to create temporary role file {}: {}",
                temp_path.display(),
                e
            ))
        }
    };

    if let Err(e) = write_role_file(&mut file, role_path, content) {
        drop(file);
        cleanup_temp_role(&temp_path);
        return Err(e);
    }
    drop(file);

    if let Err(e) = replace_role_file(&temp_path, role_path) {
        cleanup_temp_role(&temp_path);
        return Err(e);
    }

    if let Ok(dir) = agent_files::open_root_agent_directory(parent) {
        if let Err(e) = agent_files::sync_root_agent_directory(&dir) {
            log::warn!(
                "Failed to sync root agent role directory {}: {}",
                parent.display(),
                e
            );
        }
    }

    Ok(())
}

pub(crate) enum CreateMissingRole {
    Created,
    AlreadyExists,
}

pub(crate) fn create_missing_role(
    role_path: &Path,
    content: &str,
) -> Result<CreateMissingRole, String> {
    let parent = role_path.parent().ok_or_else(|| {
        format!(
            "Could not resolve parent directory for {}",
            role_path.display()
        )
    })?;
    let temp_path = unique_role_temp_path(role_path);
    let mut file = match agent_files::create_root_agent_stage(&temp_path) {
        Ok(file) => file,
        Err(e) => {
            return Err(format!(
                "Failed to create temporary role file {}: {}",
                temp_path.display(),
                e
            ))
        }
    };

    if let Err(e) = write_role_file(&mut file, role_path, content) {
        drop(file);
        cleanup_temp_role(&temp_path);
        return Err(e);
    }
    drop(file);

    let published = match publish_missing_role_file(&temp_path, role_path) {
        Ok(published) => published,
        Err(e) => {
            cleanup_temp_role(&temp_path);
            return Err(e);
        }
    };

    cleanup_temp_role(&temp_path);

    if published {
        sync_role_dir(parent);
        Ok(CreateMissingRole::Created)
    } else {
        Ok(CreateMissingRole::AlreadyExists)
    }
}
