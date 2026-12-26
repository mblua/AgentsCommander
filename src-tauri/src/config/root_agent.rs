//! Root Agent directory, its default files and its default skills.
//! Defines Root Agent names and selects the default skills.
//! Re-exports directory resolution, file operations and context snapshots.
//! It does not run the Root Agent session or send messages.

mod context_snapshot_temp_rooms;
mod context_snapshots;
mod file_io;
mod legacy_contexts;
mod provisioning;
mod skill_files;
mod skill_snapshots;
pub(crate) mod startup;

#[cfg(all(test, windows))]
use self::file_io::display_path;
pub use self::file_io::read_last_coding_agent;
pub(crate) use self::file_io::{
    atomic_replace_existing, merge_root_agent_config, CONTEXT_TOKEN_GLOBAL,
};
#[cfg(test)]
use self::file_io::{
    create_default_skill_temp_file_with, paths_equivalent, publish_missing_default_skill_file,
    publish_missing_default_skill_file_with, validate_default_skill_directory,
    validate_default_skill_file, FAIL_ROOT_ROLE_WRITE_MARKER, ROOT_AGENT_DEFAULT_CONTEXT,
};
use self::file_io::{
    normalize_role_text, validate_root_agent_root_path, validate_root_agent_skills_root,
};
#[cfg(test)]
pub(crate) use self::provisioning::is_root_agent_path_at;
pub(crate) use self::provisioning::root_agent_path_requires_protection;
pub(crate) use self::provisioning::verify_live_root_agent_path;
#[cfg(test)]
use self::provisioning::MINIMAL_ROOT_ROLE_MD;
use self::provisioning::{ensure_default_root_skill_file, DefaultRootSkill};
pub use self::provisioning::{is_root_agent_dir_name, is_root_agent_path, root_agent_dir};
#[cfg(test)]
pub(crate) use self::skill_files::ArmedHook;
#[cfg(test)]
use self::skill_files::{
    max_migratable_len, migrate_default_skill_file, SkillMigration, SkipReason,
};
use crate::config::shared_locations::SKILL_MD_FILENAME;
pub use crate::config::ROOT_AGENT_DIR_NAME;
use crate::filesystem::agent_files;
#[cfg(test)]
pub(crate) use context_snapshots::frozen_root_context_snapshots;
#[cfg(test)]
use context_snapshots::ROOT_CONTEXT_BEFORE_REPORTING_SCOPE_MD;
use context_snapshots::ROOT_CONTEXT_BEFORE_ROOM_RENAME_MD;
pub(crate) use context_snapshots::{
    default_root_context_template, is_known_generated_root_context_template,
};
#[cfg(test)]
use legacy_contexts::OLD_ROOT_CONTEXT_WITH_COORDINATION_MD;
#[cfg(test)]
use legacy_contexts::ROOT_COORDINATION_MESSAGING_PARAGRAPH_BEFORE_ROOM_RENAME;
use legacy_contexts::{
    OLD_DEFERRED_MESSAGING_PARAGRAPH, OLD_ROOT_ROLE_MD, ROOT_CONTEXT_BEFORE_AGENCY_SKILL_MD,
    ROOT_CONTEXT_BEFORE_BOUNDARY_AUDIT_MD, ROOT_CONTEXT_BEFORE_ORCHESTRATOR_RENAME_MD,
    ROOT_CONTEXT_BEFORE_TOKEN_MINIMIZATION_MD, ROOT_CONTEXT_BEFORE_WORKSPACE_PROSE_MD,
    ROOT_COORDINATION_MESSAGING_PARAGRAPH, ROOT_ROLE_MD,
};
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
pub(crate) use skill_snapshots::{agency_pre_yaml_fix_snapshot, default_root_skill_dir_names};
use skill_snapshots::{
    AGENCY_AGENTS_ROLES_BEFORE_TOKEN_MINIMIZATION, AGENCY_AGENTS_ROLES_SKILL_PRE_YAML_FIX,
    ROLE_SKILL_BOUNDARY_AUDIT_BEFORE_TOKEN_MINIMIZATION,
};
#[cfg(test)]
pub(crate) use startup::{ensure_root_agent_dir, ensure_root_agent_dir_at};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

pub const ROOT_AGENT_SESSION_NAME: &str = "Root Agent";
pub const ROOT_AGENT_SENDER: &str = "agentscommander://root-agent";
pub const ROOT_AGENT_SHORT_NAME: &str = "root";
const ROOT_AGENT_SKILLS_DIR: &str = "skills";

pub(crate) const SELF_HANDOFF_SKILL_CONTENT: &str =
    include_str!("default_skills/self-handoff/SKILL.md");

const SELF_HANDOFF_DEFAULT_SKILL: DefaultRootSkill = DefaultRootSkill {
    dir_name: "self-handoff",
    file_name: SKILL_MD_FILENAME,
    content: SELF_HANDOFF_SKILL_CONTENT,
    // First shipped version: future versions freeze their predecessors here.
    legacy_snapshots: &[],
};

/// Reuse the existing create-only publisher and pristine-version repair for projects.
pub(crate) fn ensure_project_self_handoff_skill_at(ac_root: &Path) -> Result<(), String> {
    let skills_root = ac_root.join(crate::config::shared_locations::PROJECT_SKILLS_DIR);
    ensure_default_root_skill_file(ac_root, &skills_root, &SELF_HANDOFF_DEFAULT_SKILL)
}

pub(crate) const QUESTION_BOARD_SKILL_CONTENT: &str =
    include_str!("default_skills/question-board/SKILL.md");

const QUESTION_BOARD_DEFAULT_SKILL: DefaultRootSkill = DefaultRootSkill {
    dir_name: "question-board",
    file_name: SKILL_MD_FILENAME,
    content: QUESTION_BOARD_SKILL_CONTENT,
    // First shipped version: future versions freeze their predecessors here.
    legacy_snapshots: &[],
};

/// Same create-only publisher and pristine-version repair as the self-handoff skill.
pub(crate) fn ensure_project_question_board_skill_at(ac_root: &Path) -> Result<(), String> {
    let skills_root = ac_root.join(crate::config::shared_locations::PROJECT_SKILLS_DIR);
    ensure_default_root_skill_file(ac_root, &skills_root, &QUESTION_BOARD_DEFAULT_SKILL)
}

/// #5914 Seeds each default project skill whose switch is on. `None` (saved switch unknown) and a
/// skill switched off leave the skill exactly as it is: never created, repaired or deleted.
pub(crate) fn ensure_default_project_skills(
    ac_root: &Path,
    seeding: Option<&crate::config::settings::project_skill_seeding::ProjectSkillSeeding>,
) {
    let Some(seeding) = seeding else {
        log::warn!(
            "[project-skills] saved per-skill switch unknown (settings could not be read); \
             default project skills left unchanged under {}",
            ac_root.display()
        );
        return;
    };
    type Ensure = fn(&Path) -> Result<(), String>; // keeps clippy::type_complexity < 250
    let skills: [(&str, bool, Ensure); 2] = [
        (
            "self-handoff",
            seeding.self_handoff,
            ensure_project_self_handoff_skill_at,
        ),
        (
            "question-board",
            seeding.question_board,
            ensure_project_question_board_skill_at,
        ),
    ];
    for (name, enabled, ensure) in skills {
        if enabled {
            if let Err(error) = ensure(ac_root) {
                log::warn!(
                    "[project-skills] default skill {name} unavailable under {}: {error}",
                    ac_root.display()
                );
            }
        }
    }
}

/// #5914 Boot backfill for one project's `.ac`: ensures `project-skills/`, then runs the gate.
pub(crate) fn backfill_default_project_skills(
    ac_root: &Path,
    seeding: &crate::config::settings::project_skill_seeding::ProjectSkillSeeding,
) {
    if let Err(error) = crate::config::shared_locations::ensure_project_skills_dir(ac_root) {
        log::warn!(
            "[project-skills] unavailable under {}: {error}; skipping",
            ac_root.display()
        );
        return;
    }
    ensure_default_project_skills(ac_root, Some(seeding));
}

const DEFAULT_ROOT_SKILLS: &[DefaultRootSkill] = &[
    DefaultRootSkill {
        dir_name: "role-skill-boundary-audit",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/role-skill-boundary-audit/SKILL.md"),
        legacy_snapshots: &[ROLE_SKILL_BOUNDARY_AUDIT_BEFORE_TOKEN_MINIMIZATION],
    },
    DefaultRootSkill {
        dir_name: "agency-agents-roles",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/agency-agents-roles/SKILL.md"),
        legacy_snapshots: &[
            AGENCY_AGENTS_ROLES_SKILL_PRE_YAML_FIX,
            AGENCY_AGENTS_ROLES_BEFORE_TOKEN_MINIMIZATION,
        ],
    },
    #[cfg(windows)]
    DefaultRootSkill {
        dir_name: "rtk-install-windows",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/rtk-install-windows/SKILL.md"),
        legacy_snapshots: &[],
    },
    SELF_HANDOFF_DEFAULT_SKILL,
];

/// Returns `true` iff `target` is the canonical Root Agent reply name.
///
/// Symmetric with `ROOT_AGENT_SENDER` (the `msg.from` value the Root Agent
/// writes when it sends): any peer that received that value as `from` MUST
/// be able to round-trip it back as `--to`.
pub fn is_root_agent_target(target: &str) -> bool {
    target == ROOT_AGENT_SENDER
}

pub(crate) fn ensure_default_root_agent_skills_at(root_dir: &Path) -> Result<(), String> {
    validate_root_agent_root_path(root_dir)?;
    let skills_root = root_dir.join(ROOT_AGENT_SKILLS_DIR);
    agent_files::ensure_root_agent_directory(&skills_root).map_err(|e| {
        format!(
            "Failed to create root agent skills directory at {}: {}",
            skills_root.display(),
            e
        )
    })?;
    validate_root_agent_root_path(root_dir)?;

    validate_root_agent_skills_root(&skills_root)?;

    for skill in DEFAULT_ROOT_SKILLS {
        ensure_default_root_skill_file(root_dir, &skills_root, skill)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests;
