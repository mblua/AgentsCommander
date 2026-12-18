//! Creates and repairs the Root Agent directory on disk.
//! Builds the layout, messaging and skills folders, seeds the default skills, migrates
//! `Role.md` and the Root context template, and retires the old standalone global context.

use super::provisioning::{
    atomic_write_role, create_missing_role, ensure_default_root_agent_skills_at,
    validate_root_agent_root_path, CreateMissingRole, MINIMAL_ROOT_ROLE_MD,
};
use super::{
    merge_root_agent_config, normalize_role_text, root_agent_dir, OLD_DEFERRED_MESSAGING_PARAGRAPH,
    OLD_ROOT_ROLE_MD, ROOT_CONTEXT_BEFORE_AGENCY_SKILL_MD, ROOT_CONTEXT_BEFORE_BOUNDARY_AUDIT_MD,
    ROOT_CONTEXT_BEFORE_ORCHESTRATOR_RENAME_MD, ROOT_CONTEXT_BEFORE_ROOM_RENAME_MD,
    ROOT_CONTEXT_BEFORE_TOKEN_MINIMIZATION_MD, ROOT_CONTEXT_BEFORE_WORKSPACE_PROSE_MD,
    ROOT_COORDINATION_MESSAGING_PARAGRAPH, ROOT_ROLE_MD,
};
use crate::config::entity_creation::matrices::create_agent_matrix_layout;
use crate::filesystem::agent_files;
use crate::filesystem::projects::entities::roles;
use std::path::Path;

pub fn ensure_root_agent_dir() -> Result<String, String> {
    let root_dir = root_agent_dir()?;
    ensure_root_agent_dir_at(Path::new(&root_dir))?;
    Ok(root_dir)
}

pub(crate) fn ensure_root_agent_dir_at(root_dir: &Path) -> Result<(), String> {
    validate_root_agent_root_path(root_dir)?;
    create_agent_matrix_layout(root_dir).map_err(|(sub, e)| {
        format!(
            "Failed to create root agent layout entry '{}' at {}: {}",
            sub,
            root_dir.display(),
            e
        )
    })?;
    validate_root_agent_root_path(root_dir)?;
    ensure_default_root_agent_skills_at(root_dir)?;

    let messaging_dir = root_dir.join(crate::phone::messaging::MESSAGING_DIR_NAME);
    agent_files::ensure_root_agent_directory(&messaging_dir).map_err(|e| {
        format!(
            "Failed to create root agent messaging directory at {}: {}",
            messaging_dir.display(),
            e
        )
    })?;

    let role_path = roles::role_path(root_dir);
    migrate_root_role(&role_path)?;

    merge_root_agent_config(&crate::config::config_file_path(root_dir))?;

    // BEST-EFFORT, never `?`. `ensure_root_agent_dir` is fatal at
    // commands/session.rs:2741 and :3276, so a retirement error here would make the
    // Root Agent permanently uncreatable and unrestartable while the app itself
    // starts fine (lib.rs:798-800 and :1283-1289 only log and continue). A
    // surviving stale global is inert after this change: nothing reads it. The
    // governance steps above stay fail-closed.
    match root_dir.parent() {
        Some(config_dir) => {
            if let Err(e) =
                crate::config::seeded_context_templates::retire_standalone_global_context(
                    config_dir,
                )
            {
                log::warn!(
                    target: "agentscommander_lib::config::root_agent::provisioning",
                    "[979] failed to retire standalone global context in {}: {}",
                    config_dir.display(),
                    e
                );
            }
        }
        None => log::warn!(
            target: "agentscommander_lib::config::root_agent::provisioning",
            "[979] cannot derive the config directory from root agent dir {}; skipping retirement",
            root_dir.display()
        ),
    }

    Ok(())
}

pub(crate) fn migrate_root_role(role_path: &Path) -> Result<(), String> {
    let root_dir = role_path.parent().ok_or_else(|| {
        format!(
            "Could not resolve root agent directory from {}",
            role_path.display()
        )
    })?;
    let config_dir = root_dir.parent().ok_or_else(|| {
        format!(
            "Could not resolve config directory from {}",
            role_path.display()
        )
    })?;
    // Root provisioning no longer seeds the project templates
    // (`Context.AgentsCommander.md` / `Context.coordinator.md`). Only the Root
    // supplement below is seeded. `create_default_context_templates` itself stays:
    // project discovery (`commands/ac_discovery.rs`) and project registration
    // (`config/projects.rs`) still call it, and `config_dir` is still needed here
    // for the Root supplement path.
    let context_template_path =
        config_dir.join(crate::config::instance_artifacts::ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME);

    migrate_root_context_template(&context_template_path)?;
    match create_missing_role(role_path, MINIMAL_ROOT_ROLE_MD)? {
        CreateMissingRole::Created => return Ok(()),
        CreateMissingRole::AlreadyExists => {}
    }

    let existing = agent_files::read_root_agent_role(role_path)
        .map_err(|e| format!("Failed to read {}: {}", role_path.display(), e))?;
    let existing_normalized = normalize_role_text(&existing);
    let migrated = if existing_normalized == normalize_role_text(OLD_ROOT_ROLE_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_BOUNDARY_AUDIT_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_AGENCY_SKILL_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_TOKEN_MINIMIZATION_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_WORKSPACE_PROSE_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_ORCHESTRATOR_RENAME_MD)
        || existing_normalized == normalize_role_text(ROOT_CONTEXT_BEFORE_ROOM_RENAME_MD)
        || existing_normalized == normalize_role_text(ROOT_ROLE_MD)
    {
        if existing_normalized == normalize_role_text(MINIMAL_ROOT_ROLE_MD) {
            None
        } else {
            Some(MINIMAL_ROOT_ROLE_MD.to_string())
        }
    } else if existing.contains(OLD_DEFERRED_MESSAGING_PARAGRAPH) {
        Some(existing.replace(
            OLD_DEFERRED_MESSAGING_PARAGRAPH,
            ROOT_COORDINATION_MESSAGING_PARAGRAPH,
        ))
    } else {
        None
    };

    if let Some(content) = migrated {
        atomic_write_role(role_path, &content)?;
    }

    Ok(())
}

pub(crate) fn migrate_root_context_template(context_template_path: &Path) -> Result<(), String> {
    let config_dir = context_template_path.parent().ok_or_else(|| {
        format!(
            "Could not resolve config directory from {}",
            context_template_path.display()
        )
    })?;
    crate::config::seeded_context_templates::ensure_root_context_template(config_dir)
}
