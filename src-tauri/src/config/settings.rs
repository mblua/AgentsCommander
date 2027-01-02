//! App-wide settings facade over its submodules.
//! Re-exports `AppSettings`, `CodingAgentProfilesConfig`, load, save, agents layer,
//! project paths, owner and source submodules. Definitions live in those submodules.

mod agent;
pub(crate) mod agent_file_edit;
mod agent_schema;
mod agents_layer;
mod app_defaults;
mod atomic_writer;
mod backup;
mod composition;
pub(crate) mod context_history;
mod debug;
mod field;
pub(crate) mod instance;
mod load;
mod lock;
mod naming;
mod overlay;
mod owner;
mod project_path;
pub(crate) mod project_skill_seeding;
mod project_state;
pub(crate) mod publication;
mod save;
mod save_error;
mod schema;
mod source;
mod source_read;
mod source_ref;
mod temp_room_agent;
mod validate;
pub use self::context_history::{ContextHistoryRetentionDays, ContextHistorySessionWindows};
pub(crate) use self::field::{
    default_room_number_mask, REMOTE_AGENT_HELP_URL, REMOTE_BLOCKING_MENUS_URL,
};
pub use self::field::{
    ConfigSeedConfig, MainSidebarSide, MainWindowDisplayState, QuotaSourceConfig, QuotaSourceEntry,
    ResourceWatchdogAction, TelegramNetworkPollErrorLogging, TelegramPollFailureLogLevel,
    TelegramPollRecoveryLogLevel, WatcherConfig, WatcherDedupe, WatcherEntry, WatcherMode,
    WindowGeometry, DEFAULT_TYPING_HOLD_SECONDS, TYPING_HOLD_SECONDS_MAX, TYPING_HOLD_SECONDS_MIN,
};
#[cfg(all(test, windows))]
use self::owner::SettingsOwnerLeaseVerifyFaultGuard;
#[cfg(test)]
use super::{command_text::command_token_basename, projects};
#[cfg(test)]
use crate::config::instance_artifacts::{
    AGENTS_INSTANCE_FILE_NAME, BLOCKING_MENUS_REMOTE_FILE_NAME, SETTINGS_FILE_NAME,
    SETTINGS_LOCAL_OVERRIDE_FILE_NAME, SETTINGS_LOCK_FILE_NAME, SETTINGS_OWNER_LOCK_FILE_NAME,
};
#[allow(unused_imports)]
pub(crate) use crate::config::local_config_io::{
    PairCompleteProof as IdentityReferenceCompleteProof,
    PairReservation as IdentityReferencePacket, PairReservationRequest as IdentityReferenceRequest,
    PhysicalState as IdentityReferencePhysicalState, PreparedPairError as IdentityReferenceError,
    ProtectedRevision as IdentityReferenceProtectedRevision,
};
#[cfg(test)]
use crate::pty::backend::SessionBackendKind;
#[cfg(test)]
use agent::file::AGENT_FILE_CHECKPOINT;
pub(crate) use agent::file::{agent_file_projection, AgentFileReadReply, AgentFileReadRequest};
#[cfg(test)]
pub(crate) use agent::file::{
    agent_file_read, list_agent_files, prepare_agent_file_edits, read_agent_file_snapshot,
    remember_agent_file_locked, save_agent_file_locked,
};
pub use agent::file::{
    AgentFileEdits, AgentFileProfileEdit, AgentFileRow, AgentFileRowAction, AgentFileRowEdit,
    AgentFileRowKind, AgentFileSaveOutcome, AgentFileSaveReply, AgentFileSourceFormat,
    AgentFileSourceMenu, AgentFileSourceOption, AgentFileSources, SelectedAgentFileSnapshot,
};
#[cfg(test)]
use agent::{
    absent_main_overlay_comparison, classify_registered_profile_inputs, codex_hooks_review_menu,
    comparable_agent, is_profile_gap, known_agent_field, normalized_profile_cells,
    refresh_shipped_agent_help_file_with_publish, validate_profile_orphans,
    EMBEDDED_AGENT_HELP_JSON, EMBEDDED_BLOCKING_MENUS_JSON,
};
pub(crate) use agent::{
    accept_remote_agent_help_response, accept_remote_blocking_menus_response,
    bootstrap_binding_revision, command_executable_basename, parse_catalog_schema2,
    physical_profile_sets, validate_agent_command_text, validate_definition, validate_env_rows,
    validate_idle_burst_config, validate_install_commands, CodingAgentCatalogSchema2,
    CodingAgentDefinition, IdentityCatalogError, IdleBurstConfig, InstallCommands,
    REMOTE_AGENT_HELP_MAX_BYTES, REMOTE_BLOCKING_MENUS_MAX_BYTES,
};
#[cfg(test)]
pub(crate) use agent::{
    agent_help_local_path, agent_help_remote_check_path, agent_help_remote_path,
    agent_help_shipped_path, blocking_menus_local_path, blocking_menus_remote_check_path,
    blocking_menus_remote_path, blocking_menus_shipped_path, bootstrap_identity_revision,
    export_blocking_menus_to_local_file, load_local_agent_help_file,
    load_local_blocking_menus_file, load_remote_agent_help_file, load_remote_blocking_menus_file,
    parse_agent_help_file, parse_blocking_menus_file, pretty_json_bytes,
    read_remote_agent_help_check_stamp, read_remote_blocking_menus_check_stamp,
    refresh_shipped_agent_help_file, refresh_shipped_blocking_menus_file,
    validate_remote_agent_help_file, validate_remote_blocking_menus_file,
    write_remote_agent_help_cache, write_remote_agent_help_check_stamp,
    write_remote_blocking_menus_cache, write_remote_blocking_menus_check_stamp,
    CODEX_HOOKS_REVIEW_PATTERN, REMOTE_AGENT_HELP_SOURCE_REF, REMOTE_BLOCKING_MENUS_SOURCE_REF,
};
pub use agent::{
    agent_profile_identity, apply_issue_1757_migration, default_blocking_menus_for_command,
    finalize_agent_order, is_codex_home_key, is_opencode_config_dir_key, is_reserved_env_key,
    normalize_agent_order, normalize_container_image_input, normalize_env_key_for_platform,
    refresh_shipped_agent_help_from_config_dir, repair_coding_agent_profiles_config,
    shipped_agent_help, shipped_blocking_menus, validate_agent_commands,
    validate_codex_home_template_value, validate_expanded_codex_home_value,
    validate_preflight_timeout_seconds, validate_preflight_timeouts, validate_user_env_key,
    AgentHelpEntry, AgentHelpFile, AgentHelpLink, AgentHelpTip, BlockingMenusFile,
    BlockingMenusStore, AGENT_HELP_SCHEMA_VERSION, BLOCKING_MENUS_SCHEMA_VERSION,
};
pub(crate) use agent_schema::{deserialize_present_command, select_configuration_command};
pub use agent_schema::{
    empty_profile_cell, is_valid_profile_letter, normalize_profile_letter, AgentBackendConfig,
    AgentConfig, AgentFileSourcePreferences, BlockingMenuConfig, BlockingMenuEntry, CodingAgentEnv,
    CodingAgentEnvSource, ProfileCellConfig, ProfileSlotConfig,
};
pub(crate) use agents_layer::{
    agents_layer_unreadable_for_dir, agents_unreadable_cli_error, agents_unreadable_session_error,
    try_with_agents_layer_publication_state,
};
#[cfg(test)]
pub(crate) use agents_layer::{agents_unreadable_startup_notice, AgentsPublicationLockError};
#[cfg(test)]
use agents_layer::{hold_agents_layer_state_for_test, try_with_agents_layer_publication_state_in};
#[cfg(all(test, windows))]
use atomic_writer::replace_settings_file_atomic_with_retry;
#[cfg(test)]
use atomic_writer::PROJECT_MIGRATION_ATOMIC_FAULT;
#[cfg(test)]
use backup::{settings_backup_path, SETTINGS_BACKUP_KEEP};
#[cfg(test)]
pub(crate) use instance::{
    instance_settings_display_path, instance_settings_target, persisted_instance_token_matches,
    settings_fixture_path, SettingsFileTarget, SettingsProjectCheckpoint,
    SettingsProjectTransaction,
};
#[cfg(test)]
use load::{
    actionable_profile_legacy_work, capture_project_settings,
    capture_project_settings_with_startup, default_settings_with_overlay,
    load_settings_for_cli_strict_from_path, load_settings_from_path_with_blocking_menus_publish,
    parse_settings_json, read_activity_log_enabled_from_path, read_ipc_blackbox_enabled_from_path,
    read_log_level_from_path, read_settings_for_startup, startup_profile_legacy_work,
    PROJECT_SOURCE_CAPTURE_HOOK, SETTINGS_PRESERVE_LOCK_HOOK,
};
pub use load::{
    load_settings, load_settings_for_cli, load_settings_for_cli_strict,
    merge_protected_coding_agent_settings, read_activity_log_enabled_only,
    read_ipc_blackbox_enabled_only, read_log_level_only, validate_and_repair_settings,
    validate_api_server_settings, validate_resource_settings, validate_typing_hold_settings,
};
#[cfg(test)]
pub(crate) use load::{load_settings_for_cli_from_path, load_settings_from_path};
#[cfg(test)]
use lock::{
    settings_lock_debug_lost_count, settings_lock_debug_path, settings_lock_debug_sender,
    settings_lock_debug_set_attempt, settings_lock_debug_transport,
    settings_lock_debug_transport_initialized, SettingsLockDebugAttempt, SettingsLockDebugContext,
    SettingsLockDebugTestHooks, SETTINGS_LOCK_DEBUG_CAPACITY, SETTINGS_LOCK_DEBUG_PATH_BYTES,
    SETTINGS_LOCK_DEBUG_TEST_HOOKS, SETTINGS_LOCK_DEBUG_TEST_UNLOCK_ERROR,
};
pub(crate) use naming::{migrate_instance_settings_families, SettingsNamingError};
#[cfg(test)]
pub(crate) use naming::{settings_path, INSTANCE_FAMILIES_RENAMES};
pub(crate) use overlay::OVERLAY_KEY_AGENTS;
#[cfg(test)]
pub(crate) use overlay::OVERLAY_MIGRATION_DESTINATION_KEYS;
#[cfg(test)]
use overlay::OVERLAY_PREMIGRATION_UNSAFE_KEYS;
#[cfg(test)]
use owner::OWNER_CAPTURE_PANIC;
pub use owner::{
    new_settings_state, CapturePolicy, OperationEffect, OperationOutcome, SettingsAvailability,
    SettingsOperationGuard, SettingsOperationReport, SettingsOwner, SettingsOwnerError,
    SettingsOwnerIdentity, SettingsPublisher, SettingsReadGuard, SettingsReadPermit,
    SettingsRetention, SettingsState,
};
#[cfg(test)]
pub(crate) use project_path::reconcile_project_state_to_path;
#[cfg(test)]
use project_path::{
    absent_side, begin_project_paths_transaction_at_path, ensure_project_paths_migrated_locked,
    ensure_project_paths_migrated_with, project_migration_error, raw_project_projection,
    read_raw_project_source, repair_fresh_project_paths_at_path, select_project_source_at_path,
};
pub(crate) use project_path::{resync_project_state_from_runtime, ProjectPathsRepairStage};
pub use project_skill_seeding::ProjectSkillSeeding;
#[cfg(test)]
pub(crate) use project_state::{
    decode_instance_relative, encode_instance_relative, resolve_registrations, CandidateResolver,
    DirectoryIdentity, FsCandidateResolver, RawPair, RelDecodeError, RepairKind, SideOutcome,
};
pub(crate) use project_state::{
    display_canonical, normalize_for_compare, IssueKind, ProjectPathPersistenceState,
    ProjectSource, RawJsonField, RawStringField, ResolvedPair, SideStatus, StructuralIssue,
};
pub(crate) use save::project_state_has_structural;
#[cfg(test)]
pub use save::save_settings_with_project_paths;
#[cfg(test)]
pub(crate) use save::{
    compare_and_set_terminal_snapshots_enabled_at_path,
    read_terminal_snapshot_security_settings_strict_offloaded,
    refresh_and_decode_project_paths_from_path, refresh_project_paths_from_path,
    save_settings_to_path_preserving_project_paths, save_settings_with_project_paths_to_path,
    set_main_window_placement_at_path, TerminalSnapshotSecuritySettings,
};
#[cfg(test)]
use save::{
    preserve_main_window_placement_keys, read_project_paths_from_disk,
    read_pty_input_project_paths_strict_from_path,
    read_terminal_snapshot_security_settings_strict_from_path, save_settings_to_path,
    save_settings_to_path_preserving_project_paths_typed, save_settings_value,
    save_settings_value_locked,
};
pub use save::{refresh_project_paths_from_disk, save_settings};
#[cfg(test)]
use save_error::{
    render_diagnostic_path, render_settings_save_diagnostic, SettingsSaveDiagnosticCapture,
    SETTINGS_LOCK_UNAVAILABLE_CODE, SETTINGS_SAVE_DIAGNOSTIC_CAPTURE,
};
pub(crate) use schema::primary_project_root;
#[cfg(test)]
use serde_json::Map;
#[cfg(test)]
pub(crate) use source::independent_catalog_path;
pub use source::{
    configuration_identity, identity_persisted_name, profile_identity, refresh_agent_id_hashes,
    validate_identity_snapshot, ConfigurationRef, IdentitySnapshotEntry, IdentityValidationCode,
    IdentityValidationError, SourceAvailability, SourceCapabilities, SourceDiagnostic,
    SourceRevision, SourceSelectionDefault, SourceSelectionExpectation, SourceSelectionState,
    SourceSelectionTicket, SourceSnapshot,
};
#[cfg(test)]
pub(crate) use source::{
    configure_source_factory_guard_cut, prepare_settings_without_source_write,
    prepare_source_candidate, prepare_source_candidate_with_original_links, read_own_source_intent,
    read_own_source_journal, source_factory_guard_calls, source_factory_guard_cut_armed,
    source_transition_effect_counts, source_transition_publication_counts,
    source_transition_test_locator, source_transition_test_root, IdentityWriteLease,
    OriginPhysicalInput, PreparedSourceCandidate, SourceInventoryCapture, SourceInventoryInputs,
    SourceInventoryProof, SourceLocalInventory, SourceLocalProgress, SourceOriginalProofAggregate,
    SourceReceipt, SourceWriteContext,
};
pub(crate) use source::{
    execute_identity_reference_pair_guarded, identity_reference_pair_paths, pair_identity,
    read_identity_reference_physical, release_identity_reference_pair_guarded,
    source_protocol_active, source_transition_digest, source_transition_digest_bytes,
    verify_identity_reference_pair_guarded, SourceCoordinationError,
    SourceDiscoveredTargetEvidence, SourceDiscoveryWitness, SourceIdentityMapping,
    SourceInventoryTarget, SourceOriginalSlot, SourcePreparationError,
};
#[cfg(test)]
use source::{
    identity_digest, require_source_original_units, source_inventory_digest,
    source_inventory_projection, validate_identity_snapshot_with_digest, SourceMembershipTopology,
    SOURCE_GENERAL_PROTECTED,
};
#[cfg(test)]
use source_read::decode_registered_raw;
#[cfg(test)]
pub(crate) use source_read::{list_active_sources, LegacyOriginUnit};
pub(crate) use source_read::{
    read_source_snapshot, LegacyCompatibilityOrigin, OriginInputs, RawSourceSnapshot,
    SourceReadContext,
};
pub use source_ref::{SourceFamily, SourceKind, SourceRef, SourceRole, SourceScope};
#[cfg(test)]
use std::collections::HashSet;
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::Ordering;
pub use temp_room_agent::TempRoomAgentChoice;
pub(crate) use validate::parse_api_server_socket_addr;
pub use validate::{
    config_seed_dest_os_token_stem, validate_config_seed_dest, validate_room_number_mask,
    validate_screenshot_hotkey, validate_sidebar_compact_hotkey, CONFIG_SEED_OS_TOKENS,
    ROOM_NUMBER_MASK_MAX_WIDTH,
};

#[cfg(test)]
use crate::config::local_overlay::LocalSettingsOverlay;
#[cfg(test)]
pub(crate) use agent::{
    adopt_orphaned_profiles, canonical_profile_source, export_agents_to_instance_file,
    project_physical_profiles, retain_configuration_commands,
};
#[cfg(test)]
use agent::{
    capture_registered_profile_gate, collect_registered_profile_gate, duplicate_profile_document,
    physical_profile_rows, read_agents_instance_file, recheck_registered_profile_gate,
    registered_profile_raw_gate, save_agents_instance_file, set_agents_layer_state,
    RegisteredProfileProblemKind,
};
#[cfg(test)]
use agent::{legacy_profiles_shape_present, validate_physical_identity_delta};
#[cfg(test)]
use agent_schema::CONFIGURATION_COMMAND_PAIRS;
#[cfg(test)]
pub(crate) use agents_layer::AgentsLayerState;
#[cfg(test)]
use atomic_writer::{next_settings_save_op_id, write_value_atomic};
#[cfg(test)]
use backup::rotate_settings_backups;
#[cfg(test)]
pub(crate) use field::ProjectWriteMode;
#[cfg(test)]
use field::{
    MainWindowPlacementWriteMode, TerminalSnapshotGateWriteMode, FIELD_ARCHIVED,
    FIELD_ARCHIVED_REL, FIELD_MAIN_DISPLAY_STATE, FIELD_MAIN_GEOMETRY, FIELD_PROJECT_PATH,
    FIELD_PROJECT_PATHS, FIELD_PROJECT_PATHS_REL, FIELD_PROJECT_PATH_REL,
    FIELD_TERMINAL_SNAPSHOTS_ENABLED,
};
use lock::SettingsFileLock;
#[cfg(not(test))]
use naming::settings_path;
#[cfg(test)]
use naming::{agents_instance_path, AGENTS_INSTANCE_KEYS};
#[cfg(test)]
pub(crate) use overlay::{
    OVERLAY_DERIVED_ID_CLOSURES, OVERLAY_INELIGIBLE_DISK_KEYS, OVERLAY_INELIGIBLE_LEGACY_KEYS,
    OVERLAY_KEY_MAIN_ALWAYS_ON_TOP, OVERLAY_KEY_MAIN_DISPLAY_STATE, OVERLAY_KEY_MAIN_GEOMETRY,
    OVERLAY_KEY_MAIN_ZOOM, OVERLAY_KEY_RESTORE_COORDINATOR_WAKE_STATE,
};
#[cfg(test)]
use project_path::replace_project_projection;
#[cfg(test)]
pub(crate) use project_path::{apply_project_decode_to_value, decode_project_state};
use project_path::{
    apply_selected_project_state, select_project_source_at_locked_path,
    ProjectPathsWriteTransaction,
};
#[cfg(test)]
use project_path::{
    empty_project_transaction, ensure_project_paths_migrated_at_labeled_path, project_paths_path,
    select_project_source_at_labeled_path_with_limit, select_project_source_locked,
};
use save::read_disk_object_for_write_typed;
#[cfg(test)]
use save::save_settings_value_with_startup;
#[cfg(test)]
use save::validate_non_project_settings;
use save_error::SettingsSaveStage;
#[cfg(test)]
use save_error::{
    io_error_kind_as_str, report_settings_save_error, SettingsSaveCause, SettingsSaveError,
    SettingsSaveLegacyOutward, SettingsSaveReason, SettingsSaveReportSurface,
};
pub use schema::{resolve_auto_self_clear, AppSettings, CodingAgentProfilesConfig};
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
pub(crate) use source::pair_identity_debug;
#[cfg(test)]
use source::{refresh_pair_id_hashes, refresh_physical_pair_id_hashes, source_bytes_revision};
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
use composition::{
    apply_issue_248_migration, default_settings_with_overlay_captured,
    parse_settings_json_with_projection_labeled,
};

#[cfg(test)]
mod tests;
