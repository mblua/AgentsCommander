//! Facade for team, workgroup and Agent Matrix creation, update and deletion commands.
//! Re-exports commands such as `create_team`, `update_team`, `delete_team`,
//! `create_workgroup`, `delete_workgroup`, `create_agent_matrix` and `list_all_agents`.
//! Shared command data lives in contracts. Team types come from config.

#[cfg(test)]
pub use crate::config::entity_creation::names::TeamAgentSource;
pub use crate::config::entity_creation::names::{RepoAssignment, TeamConfigResult};
#[cfg(test)]
use std::path::PathBuf;

mod agent_delete_plan;
mod agent_matrix;
mod contracts;
mod creation_trace;
mod delete_guard;
mod matrix_copy;
mod matrix_layout;
mod repo_clone;
mod room_number;
pub(crate) mod room_task;
mod team_config;
mod team_create;
mod team_delete;
mod team_update;
mod workgroup;
mod workgroup_delete;

pub use agent_matrix::{
    __cmd__create_agent_matrix, __cmd__delete_agent_matrix,
    __tauri_command_name_create_agent_matrix, __tauri_command_name_delete_agent_matrix,
    create_agent_matrix, delete_agent_matrix,
};
pub use contracts::CloneError;
pub(crate) use contracts::{ReplicaDiskCreateArgs, WorkgroupDiskCreateArgs};
pub(crate) use creation_trace::{CreationTrace, Origin, Outcome, Reason, Stage, StageGuard};
pub(crate) use delete_guard::ensure_no_live_sessions_under_manager;
#[cfg(test)]
pub(crate) use delete_guard::is_file_in_use_error;
pub(crate) use delete_guard::{
    metadata_is_link_or_reparse, validate_delete_root_not_link_or_reparse,
};
#[cfg(test)]
pub(crate) use matrix_layout::{build_role_content, create_agent_matrix_layout};
pub(crate) use matrix_layout::{
    create_agent_matrix_from_role, create_agent_matrix_on_disk, sanitize_name,
    validate_existing_name, CreateAgentMatrixDiskArgs, CreateAgentMatrixFromRoleArgs,
};
pub(crate) use room_number::{room_dir_name, room_number_pad_width};
pub(crate) use room_task::parse_task_title;
#[cfg(test)]
pub(crate) use room_task::read_room_task_snapshot_json;
pub(crate) use team_config::{
    create_new_team_config_on_disk, normalize_team_config_for_project, read_team_config,
    read_team_config_classified, resolve_agent_ref, write_team_config_guarded,
    TeamConfigMutationGuard, TeamConfigReadError,
};
pub use team_create::{
    __cmd__create_team, __cmd__create_workgroup, __cmd__list_all_agents,
    __tauri_command_name_create_team, __tauri_command_name_create_workgroup,
    __tauri_command_name_list_all_agents, create_team, create_workgroup, list_all_agents,
};
pub use team_delete::{__cmd__delete_team, __tauri_command_name_delete_team, delete_team};
pub use team_update::{
    __cmd__get_team_config, __cmd__update_team, __tauri_command_name_get_team_config,
    __tauri_command_name_update_team, get_team_config, update_team,
};
// Preserve the standalone on-disk entry point for internal consumers.
#[allow(unused_imports, reason = "keeps standalone path for internal callers")]
pub(crate) use workgroup::create_workgroup_on_disk;
pub(crate) use workgroup::{
    acquire_lifecycle_project_gate, agent_ref_bare_name, clone_missing_repos_for_workgroup,
    create_or_update_replica_on_disk, create_workgroup_on_disk_traced, list_workgroup_dirs,
    parse_team_from_workgroup_name, prune_replica_config_scope, prune_workgroup_config_scope,
    remove_replica_dir, ReplicaRemovalOutcome,
};
pub use workgroup_delete::{
    __cmd__delete_workgroup, __tauri_command_name_delete_workgroup, delete_workgroup,
};
pub(crate) use workgroup_delete::{
    check_workgroup_repos_dirty, try_atomic_delete_wg, WgDeleteOutcome,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Agent Matrix / replica directory contract
// ---------------------------------------------------------------------------
//
// Agent Matrices own canonical state (`memory/`, `plans/`, `skills/`) plus
// mailboxes. Workgroup replicas own only mailboxes; their config points back
// to the origin matrix for canonical state.
#[allow(unused_imports, reason = "keeps legacy re-export path for callers")]
pub(crate) use crate::config::entity_creation::matrices::{AGENT_MATRIX_DIRS, AGENT_REPLICA_DIRS};

#[cfg(test)]
mod tests;
