//! Coding-agent records inside `AppSettings`: `AgentConfig`, its env rows and backend.
//! Owns the tolerant decode of `order` and id-hash fields, the load-side `finalize_agent_order`
//! and write-side `normalize_agent_order`, and env, `CODEX_HOME`, image and preflight checks.
//! Re-exports the blocking-menu, command, file, help, instance and profile submodules.
//! It does not read or write files itself; that work lives in the `instance` and `file` children.

mod blocking_menu;
mod catalog;
mod command;
pub(crate) mod file;
mod help;
mod instance;
mod profile;
mod registered_profile;
pub(crate) mod response_close_helper;
mod rules;

use super::schema::AppSettings;
#[cfg(test)]
pub(crate) use crate::config::local_config_io::pretty_json_bytes;
pub(crate) use blocking_menu::{
    accept_remote_blocking_menus_response, export_blocking_menus_with_startup,
    read_remote_blocking_menus_check_stamp, write_remote_blocking_menus_cache,
    write_remote_blocking_menus_check_stamp, REMOTE_BLOCKING_MENUS_MAX_BYTES,
};
pub use blocking_menu::{
    apply_issue_1757_migration, default_blocking_menus_for_command, shipped_blocking_menus,
    BlockingMenusFile, BlockingMenusStore, BLOCKING_MENUS_SCHEMA_VERSION,
};
#[cfg(test)]
pub(crate) use blocking_menu::{
    blocking_menus_local_path, blocking_menus_remote_check_path, blocking_menus_remote_path,
    blocking_menus_shipped_path, codex_hooks_review_menu, export_blocking_menus_to_local_file,
    load_local_blocking_menus_file, load_remote_blocking_menus_file, parse_blocking_menus_file,
    refresh_shipped_blocking_menus_file, validate_remote_blocking_menus_file,
    CODEX_HOOKS_REVIEW_PATTERN, EMBEDDED_BLOCKING_MENUS_JSON, REMOTE_BLOCKING_MENUS_SOURCE_REF,
};
pub(crate) use catalog::{
    decode_physical_catalog, parse_catalog_schema2, validate_definition,
    validate_idle_burst_config, validate_install_commands, CodingAgentCatalogSchema2,
    CodingAgentDefinition, IdentityCatalogError, IdleBurstConfig, InstallCommands,
};
pub use command::validate_agent_commands;
pub(crate) use command::{
    command_executable_basename, retain_configuration_commands,
    retain_configuration_commands_with_startup, validate_agent_command_text, StartupAgentRows,
};
#[cfg(test)]
pub(crate) use command::{comparable_agent, known_agent_field};
pub(crate) use help::{
    accept_remote_agent_help_response, load_local_agent_help_file, load_remote_agent_help_file,
    read_remote_agent_help_check_stamp, write_remote_agent_help_cache,
    write_remote_agent_help_check_stamp, REMOTE_AGENT_HELP_MAX_BYTES,
};
#[cfg(test)]
pub(crate) use help::{
    agent_help_local_path, agent_help_remote_check_path, agent_help_remote_path,
    agent_help_shipped_path, parse_agent_help_file, refresh_shipped_agent_help_file,
    refresh_shipped_agent_help_file_with_publish, validate_remote_agent_help_file,
    EMBEDDED_AGENT_HELP_JSON, REMOTE_AGENT_HELP_SOURCE_REF,
};
pub use help::{
    shipped_agent_help, AgentHelpEntry, AgentHelpFile, AgentHelpLink, AgentHelpTip,
    AGENT_HELP_SCHEMA_VERSION,
};

/// The startup entry point; the only agent-help function that resolves the config dir.
pub fn refresh_shipped_agent_help_from_config_dir() {
    self::help::refresh_shipped_agent_help_at(super::naming::settings_path());
}

#[cfg(test)]
pub(crate) use instance::absent_main_overlay_comparison;
pub(crate) use instance::{
    agents_instance_groups, agents_layer_state_at, agents_layer_state_at_labeled,
    export_agents_to_instance_file, merge_agents_instance_file, merge_agents_instance_groups,
    parse_agents_instance_contents, prepare_registered_profile_owner, read_agents_instance_file,
    read_agents_instance_file_labeled, refresh_registered_agent_row_metadata,
    restore_agents_groups_for_redecode, restrict_split_profile_mutation_rows,
    retain_selected_legacy_profile_aliases, retain_unknown_registered_agent_fields,
    set_agents_layer_state, validate_registered_overlay_profile_edits,
    validate_split_canonical_profile_edits, write_agents_instance_file, AgentsInstanceRead,
};
pub(crate) use profile::{
    adopt_orphaned_profiles, bootstrap_binding_revision, canonical_profile_source,
    coding_agent_identity_physical_from_raw, coding_agent_identity_with_physical_overlay,
    duplicate_profile_document, legacy_profiles_shape_present, physical_profile_rows,
    physical_profile_sets, project_physical_profiles, refresh_physical_source_rows,
    write_identity_rows,
};
pub use profile::{agent_profile_identity, repair_coding_agent_profiles_config};
#[cfg(test)]
pub(crate) use profile::{
    bootstrap_identity_revision, is_profile_gap, normalized_profile_cells, validate_profile_orphans,
};
#[cfg(test)]
pub(crate) use registered_profile::classify_registered_profile_inputs;
pub(crate) use registered_profile::{
    capture_registered_profile_gate, captured_registered_profile_object,
    collect_registered_profile_gate, recheck_registered_profile_gate, registered_profile_raw_gate,
    registered_profiles_for_read, selected_registered_profile_owner,
    validate_physical_identity_delta, RegisteredProfileCapture, RegisteredProfileDocument,
    RegisteredProfileProblemKind,
};
pub use rules::{
    finalize_agent_order, is_codex_home_key, is_opencode_config_dir_key, is_reserved_env_key,
    normalize_agent_order, normalize_container_image_input, validate_codex_home_template_value,
    validate_expanded_codex_home_value, validate_preflight_timeout_seconds,
    validate_preflight_timeouts, validate_user_env_key,
};
pub(crate) use rules::{
    normalize_agent_backend_configs, restore_codex_home_carrier, validate_env_rows,
};

impl AppSettings {
    /// Enabled response-close helper patterns of exactly this coding agent.
    pub(crate) fn response_close_helper_patterns(&self, agent_id: Option<&str>) -> Vec<String> {
        self.agents
            .iter()
            .find(|agent| Some(agent.id.as_str()) == agent_id)
            .map(|agent| agent.response_close_helpers.enabled_patterns())
            .unwrap_or_default()
    }
}

pub use crate::pty::container_paths::normalize_env_key_for_platform;
