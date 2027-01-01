mod agent_template;
mod builders;
mod context_parts;
mod default_context;
mod default_context_values;
mod legacy_detection;
mod materialize;
mod repos;
mod skill_index;
mod skill_sections;
pub(crate) mod templates;

#[cfg(test)]
use self::agent_template::{
    render_agent_context_template_inner, render_default_agent_context, resolve_agent_context,
    resolve_agent_context_with_activation, resolve_captured_context, SessionParts,
    TEMP_ROOM_COORDINATOR_CONTEXT, TEMP_ROOM_GRANT,
};
pub use self::builders::build_replica_context;
use self::builders::ensure_captured_context;
#[cfg(test)]
use self::builders::{
    build_root_agent_context_at, build_root_agent_context_with_auto, render_root_skills_list,
    render_root_template_text, root_conditions, root_runtime_values, verify_root_context_identity,
    write_combined_context_file,
};
#[cfg(test)]
use self::default_context::{
    host_platform_rules_default, host_platform_rules_filename, render_integrity_rules_block,
    render_inter_agent_messaging_block, render_root_runtime_prologue_inner,
    render_write_restrictions_block, restrictions_for, DefaultContextDynamicValues,
    WorkspaceRestrictions, CORE_CONCEPTS_SECTION, DEFAULT_CLI_CONTEXT,
    DEFAULT_DELEGATED_TASK_REPORTING, DEFAULT_SESSION_CREDENTIALS, DIRECT_MATRIX_GIT_SCOPE,
    ROOT_AUTHORITY_SECTION, ROOT_GIT_SCOPE, ROOT_PROJECT_SCOPE_ENTRY,
    SELF_MAINTENANCE_AUTO_SECTION, WINDOWS_SHELL_ROUTING,
};
#[cfg(test)]
use self::default_context_values::{
    default_context, default_context_as_root, default_context_dynamic_values, WORKGROUP_GIT_SCOPE,
};
#[cfg(test)]
use self::legacy_detection::{
    classify_legacy_rendered_default_context, count_context_occurrences,
    current_legacy_rendered_default_context, is_known_legacy_default_heading,
    legacy_rendered_default_context_for_compat, looks_like_generated_legacy_default_context,
    normalize_context_for_compat, pre_1072_legacy_rendered_default_context_for_compat,
    LegacyRenderedDefaultContext, LEGACY_GIT_SCOPE_WITHOUT_MATRIX_BEFORE_1072,
    LEGACY_GIT_SCOPE_WITH_MATRIX_BEFORE_1072, WORKGROUP_GIT_SCOPE_BEFORE_ROOM_RENAME,
};
#[cfg(test)]
use self::materialize::{
    is_generated_context_filename, is_link_or_reparse, resolve_session_context_content,
    resolve_session_context_content_with_activation, MANAGED_CONTEXT_FILENAMES,
};
pub use self::materialize::{
    materialize_agent_context_file, materialize_agent_context_file_with_filename,
    sweep_context_cache_at_startup, sweep_context_cache_dir,
};
pub(crate) use self::materialize::{
    materialize_agent_context_file_with_filename_activated, InstructionsTarget, MaterializedContext,
};
pub use self::repos::git_ceiling_directories_for_session_root;
#[cfg(test)]
use self::repos::{
    agent_repos_header, canonical_or_original, display_path, ensure_replica_shared_locations,
    render_agent_repos_string, replica_shared_roots, simple_hash,
};
pub(crate) use self::repos::{is_canonical_agent_matrix_dir, is_replica_agent_dir};
#[cfg(test)]
use self::skill_index::{
    discover_skill_index, resolve_skill_owner_root, sanitize_skill_metadata_for_context,
    SkillIndex, SkillMetadata, GENERATED_SKILLS_SECTION_INTRO,
    GENERATED_SKILLS_SECTION_REPLICA_LINE,
    GENERATED_SKILLS_SECTION_REPLICA_LINE_BEFORE_ROOM_RENAME,
    LEGACY_GENERATED_SKILLS_SECTION_INTRO, ROLE_MD_FILENAME, SKILLS_DIR_NAME,
    SKILL_FRONTMATTER_MAX_BYTES, SKILL_INDEX_TOTAL_MAX_BYTES, SKILL_MD_FILENAME,
    SKILL_TRIGGER_TEXT_MAX_CHARS,
};
#[cfg(test)]
use self::skill_sections::{
    accept_skill_team, canonical_skill_member, project_skills_for_session, render_skills_section,
    render_team_skills_section, replica_skill_team, resolve_project_skill_root, skill_trigger_text,
    team_skills_for_session,
};
pub use self::templates::create_default_context_templates;
#[cfg(test)]
use self::templates::defaults::LEGACY_AGENT_CONTEXT_TEMPLATE_FILENAME;
pub use self::templates::defaults::{
    get_default_agent_template, get_default_coordinator_template,
    COORDINATOR_CONTEXT_TEMPLATE_FILENAME, GLOBAL_CONTEXT_TEMPLATE_FILENAME,
    HOST_PLATFORM_RULES_FILENAME_LINUX, HOST_PLATFORM_RULES_FILENAME_MACOS,
    HOST_PLATFORM_RULES_FILENAME_WINDOWS, ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME,
};
#[cfg(test)]
use self::templates::publication::{
    atomically_replace_context_template, atomically_replace_context_template_with,
    read_context_template, write_template_if_missing_with, write_template_if_missing_with_clock,
    ContextTemplateWriter, CreateOnlyPublication,
};
pub(crate) use self::templates::{
    create_default_context_templates_under_settings,
    create_default_context_templates_with_publications, record_project_context_publication,
    strip_yaml_frontmatter,
};
#[cfg(test)]
use self::templates::{
    heal_stale_global_context_template_with_clock, heal_stale_global_recorded,
    mandatory_section_heading, mandatory_section_present_inline,
    migrate_legacy_agent_context_template_with, read_or_create_context_template_with_publications,
    read_or_create_context_template_with_sync, MANDATORY_GLOBAL_CONTEXT_PLACEHOLDERS,
};
#[cfg(test)]
use crate::config::{
    instance_artifacts::CONTEXT_CACHE_DIR_NAME,
    instructions_filename::{AGENTS_MD_FILE_NAME, CLAUDE_MD_FILE_NAME},
};

pub use crate::config::instructions_filename::ManagedContextTarget;

#[cfg(test)]
pub(crate) use self::templates::defaults::{
    DEFAULT_HOST_PLATFORM_RULES_LINUX, DEFAULT_HOST_PLATFORM_RULES_MACOS,
    DEFAULT_HOST_PLATFORM_RULES_WINDOWS,
};
#[cfg(test)]
pub(crate) use super::root_agent::CONTEXT_TOKEN_GLOBAL;
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use std::{collections::HashMap, io::Write, path::PathBuf};

/// Writes a per-agent copy of AgentsCommanderContext.md with the agent's own
/// root path interpolated into the GOLDEN RULE. For WG replicas, also exposes
/// the canonical Agent Matrix scope derived from config.json "identity". Uses a
/// deterministic filename based on the `agent_root` to prevent races between
/// concurrent session launches.
pub fn ensure_session_context(agent_root: &str) -> Result<String, String> {
    ensure_session_context_with_config(agent_root, None, None, None)
}

fn ensure_session_context_with_config(
    agent_root: &str,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    activation: Option<&crate::config::seed_manifest::ManifestActivationToken>,
) -> Result<String, String> {
    ensure_captured_context(agent_root, config, repo_mounts, activation, None)
}

// Thread-local configuration injection keeps successful Root acceptance tests
// inside isolated fixtures; it is absent from production builds. Identity still
// requires the supplied directory to match the configured canonical Root path.
#[cfg(test)]
thread_local! {
    static ROOT_CONTEXT_TEST_CONFIG: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
mod tests;
