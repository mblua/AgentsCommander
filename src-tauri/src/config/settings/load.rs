//! Settings loading: parse, compose layers and run startup migrations.
//! Owns `compose_settings_parts` (project projection, agents file, overlay, decode with base
//! fallback), `load_settings` and when it runs the root-token and migration save, the wake-rule and
//! window migrations, and read-only probes such as `read_log_level_only`.
//! Validates and repairs `AppSettings`. Submodules handle capture, CLI, backups and value checks.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::agent::{
    adopt_orphaned_profiles, agents_layer_state_at, canonical_profile_source,
    export_agents_to_instance_file, export_blocking_menus_with_startup,
    legacy_profiles_shape_present, normalize_agent_backend_configs, physical_profile_rows,
    project_physical_profiles, read_agents_instance_file, registered_profile_raw_gate,
    repair_coding_agent_profiles_config, selected_registered_profile_owner, set_agents_layer_state,
    validate_agent_commands, validate_preflight_timeouts, StartupAgentRows,
};
use super::composition::apply_issue_248_migration;
use super::field::{
    default_zoom, ProjectWriteMode, RESPONSE_CLOSE_IDLE_SECONDS_MAX,
    RESPONSE_CLOSE_IDLE_SECONDS_MIN, ROOM_IDLE_CONFIRMATION_SECONDS_MAX,
    ROOM_IDLE_CONFIRMATION_SECONDS_MIN, TYPING_HOLD_SECONDS_MAX, TYPING_HOLD_SECONDS_MIN,
};
use super::naming::{agents_instance_path, settings_path, AGENTS_INSTANCE_KEYS};
use super::overlay::{
    read_merged_top_level_key, OVERLAY_KEY_MAIN_ALWAYS_ON_TOP, OVERLAY_KEY_MAIN_GEOMETRY,
    OVERLAY_KEY_MAIN_ZOOM,
};
use super::save::{persist_loaded_settings_migrations, save_settings_value_with_startup};
use super::save_error::{report_settings_save_error, SettingsSaveReportSurface};
use super::schema::{unavailable_project_settings, unknown_path_defaults, AppSettings};
use super::source::{refresh_agent_id_hashes, refresh_pair_id_hashes};
use super::validate::{
    parse_api_server_socket_addr, validate_room_number_mask, validate_screenshot_hotkey,
    validate_sidebar_compact_hotkey,
};
use serde_json::Value;
use std::path::Path;

mod capture;
pub use self::capture::{load_settings_for_cli, load_settings_for_cli_strict};
#[cfg(test)]
pub(crate) use self::capture::{
    load_settings_for_cli_from_path, load_settings_for_cli_strict_from_path, parse_settings_json,
};
pub(crate) use capture::{capture_project_settings, capture_project_settings_with_startup};

pub fn validate_and_repair_settings(settings: &mut AppSettings) -> Result<(), String> {
    settings.normalize_context_history_sessions();
    if !(RESPONSE_CLOSE_IDLE_SECONDS_MIN..=RESPONSE_CLOSE_IDLE_SECONDS_MAX)
        .contains(&settings.response_close_idle_seconds)
    {
        return Err("responseCloseIdleSeconds must be between 60 and 3600 seconds".to_string());
    }
    if !(ROOM_IDLE_CONFIRMATION_SECONDS_MIN..=ROOM_IDLE_CONFIRMATION_SECONDS_MAX)
        .contains(&settings.room_idle_confirmation_seconds)
    {
        return Err("roomIdleConfirmationSeconds must be between 1 and 3600 seconds".to_string());
    }
    validate_preflight_timeouts(settings)?;
    adopt_orphaned_profiles(settings);
    normalize_agent_backend_configs(settings)?;
    repair_coding_agent_profiles_config(&mut settings.coding_agent_profiles, &settings.agents);
    validate_agent_commands(settings)?;
    refresh_agent_id_hashes(&mut settings.agents);
    refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);
    validate_screenshot_hotkey(&settings.screenshot_capture_hotkey)?;
    validate_sidebar_compact_hotkey(&settings.sidebar_compact_hotkey)?;
    validate_room_number_mask(&settings.room_number_mask)?;
    validate_api_server_settings(settings)?;
    validate_typing_hold_settings(settings)?;
    validate_resource_settings(settings)
}

/// Reject a settings update whose typing-hold window is outside the
/// accepted range. Called on every save path, so the invalid candidate is
/// discarded before `save_settings` and the persisted (and live) value stays
/// untouched.
pub fn validate_typing_hold_settings(settings: &AppSettings) -> Result<(), String> {
    let seconds = settings.typing_hold_seconds;
    if !(TYPING_HOLD_SECONDS_MIN..=TYPING_HOLD_SECONDS_MAX).contains(&seconds) {
        return Err(format!(
            "typingHoldSeconds must be between {TYPING_HOLD_SECONDS_MIN} and \
            {TYPING_HOLD_SECONDS_MAX} (got {seconds})"
        ));
    }
    Ok(())
}

pub fn validate_api_server_settings(settings: &mut AppSettings) -> Result<(), String> {
    let bind = settings.api_server_bind.trim().to_string();
    parse_api_server_socket_addr(&bind, settings.api_server_port)?;
    settings.api_server_bind = bind;
    Ok(())
}

pub fn merge_protected_coding_agent_settings(
    current: &AppSettings,
    mut incoming: AppSettings,
) -> AppSettings {
    incoming.coding_agent_profiles = current.coding_agent_profiles.clone();

    for incoming_agent in &mut incoming.agents {
        if let Some(current_agent) = current.agents.iter().find(|a| a.id == incoming_agent.id) {
            incoming_agent.envs = current_agent.envs.clone();
            incoming_agent.isolated_home = current_agent.isolated_home;
        }
    }

    incoming
}

pub fn validate_resource_settings(settings: &AppSettings) -> Result<(), String> {
    // Floor at 1 (a value of 0 would block every agent launch); no upper ceiling.
    // The user sets this deliberately and is responsible for sizing it to their machine.
    if settings.max_concurrent_agent_processes == 0 {
        return Err("maxConcurrentAgentProcesses must be at least 1".to_string());
    }
    if settings.agent_group_warn_private_bytes > settings.agent_group_kill_private_bytes {
        return Err(
            "agentGroupWarnPrivateBytes must be less than or equal to agentGroupKillPrivateBytes"
                .to_string(),
        );
    }
    if settings.agent_group_kill_private_bytes == 0 {
        return Err("agentGroupKillPrivateBytes must be greater than 0".to_string());
    }
    if settings.agent_process_kill_private_bytes == 0 {
        return Err("agentProcessKillPrivateBytes must be greater than 0".to_string());
    }
    Ok(())
}

// A preview of this owner's profile property only. Retained opaque legacy
// leaves are diagnostics, not a reason to republish canonical data forever.
pub(crate) fn actionable_profile_legacy_work(
    owner: &Value,
    allow_main_cleanup: bool,
) -> Result<bool, String> {
    let Some(profiles) = owner.get("codingAgentProfiles").and_then(Value::as_object) else {
        return Ok(false);
    };
    let stale_active_maps = ["profilesByAgent", "profileLabelsByAgent", "identityByAgent"]
        .iter()
        .any(|key| profiles.contains_key(*key));
    let removable_roots = allow_main_cleanup
        && ["letters", "matrix", "agentDefaults"]
            .iter()
            .any(|key| profiles.contains_key(*key));
    if profiles.get("profileBindingVersion") == Some(&Value::from(1))
        && !stale_active_maps
        && !removable_roots
    {
        return Ok(false);
    }
    let projected = project_physical_profiles(owner, true)?;
    let mut candidate = canonical_profile_source(owner, &projected, true)?;
    if let Some(profiles) = candidate
        .get_mut("codingAgentProfiles")
        .and_then(Value::as_object_mut)
        .filter(|_| allow_main_cleanup)
    {
        for key in ["letters", "matrix", "agentDefaults"] {
            profiles.remove(key);
        }
    }
    Ok(candidate.get("codingAgentProfiles") != owner.get("codingAgentProfiles"))
}

pub(crate) fn startup_profile_legacy_work(
    settings: &AppSettings,
    path: &Path,
    original: Option<&str>,
    main_legacy_detected: bool,
) -> Result<Option<bool>, String> {
    // O2 explicitly retains baseline scheduling for suppressed groups.
    if settings
        .local_overlay_state
        .owns_top_level("codingAgentProfiles")
    {
        return Ok(Some(main_legacy_detected));
    }
    let main: Value =
        serde_json::from_str(original.unwrap_or("{}")).map_err(|error| error.to_string())?;
    let sidecar = read_agents_instance_file(&agents_instance_path(path))?;
    let sidecar_profiles = sidecar
        .as_ref()
        .is_some_and(|groups| groups.contains_key("codingAgentProfiles"));
    let owner = selected_registered_profile_owner(
        main.as_object().ok_or("invalidSettingsObject")?,
        sidecar.as_ref(),
        true,
    );
    let encountered = owner
        .get("codingAgentProfiles")
        .and_then(Value::as_object)
        .is_some_and(|profiles| {
            ["profilesByAgent", "profileLabelsByAgent", "identityByAgent"]
                .iter()
                .any(|key| profiles.contains_key(*key))
        });
    // An admitted legacy transfer is ordinary publication work even when
    // ambiguous rows forbid conversion. The locked writer makes that decision.
    let main_transfer = AGENTS_INSTANCE_KEYS.iter().any(|key| {
        if settings.local_overlay_state.owns_top_level(key) {
            return false;
        }
        main.get(*key).is_some()
            && !sidecar
                .as_ref()
                .is_some_and(|groups| groups.contains_key(*key))
    }) && owner.pointer("/codingAgentProfiles/profileBindingVersion")
        != Some(&Value::from(1));
    if main_transfer {
        return Ok(Some(true));
    }
    if owner.get("codingAgentProfiles").is_none()
        && owner.get("agents").is_some()
        && physical_profile_rows(&owner, true).is_ok_and(|rows| !rows.is_empty())
    {
        return Ok(Some(true));
    }
    if !owner.as_object().is_some_and(legacy_profiles_shape_present) && !encountered {
        return Ok(Some(false));
    }
    // Ambiguous raw row paths do not grant new canonical cleanup authority.
    if physical_profile_rows(&owner, true).is_err() {
        return Ok(None);
    }
    actionable_profile_legacy_work(&owner, !sidecar_profiles).map(Some)
}

/// (D15) - the settings value when the base `settings.json` is absent,
/// unreadable or unparseable. A valid `settings.local.json` still applies, over the
/// serialized defaults, so the file the following `needs_save` write creates holds
/// exactly what a no-overlay fresh instance would have written and deleting the
/// local file restores it.
#[cfg(test)]
pub(crate) fn default_settings_with_overlay(settings_path: &Path, _source: &str) -> AppSettings {
    match capture_project_settings(settings_path, false) {
        Ok((settings, _, _)) => settings,
        Err(error) => unavailable_project_settings(AppSettings::default(), error),
    }
}

#[cfg(test)]
pub(crate) type SettingsPathHook = Option<Box<dyn Fn(&Path)>>;

#[cfg(test)]
thread_local! {
    pub(crate) static PROJECT_SOURCE_CAPTURE_HOOK: std::cell::RefCell<SettingsPathHook> =
        std::cell::RefCell::new(None);
    pub(crate) static SETTINGS_PRESERVE_LOCK_HOOK: std::cell::RefCell<SettingsPathHook> =
        std::cell::RefCell::new(None);
}

/// Load settings from the app config directory (see `config_dir()`), falling back to defaults.
/// Auto-generates a `root_token` if missing and persists it.
pub fn load_settings() -> AppSettings {
    let path = match settings_path() {
        Some(p) => p,
        None => {
            log::warn!("Could not determine home directory, using defaults");
            return unknown_path_defaults();
        }
    };

    load_settings_from_path(&path)
}

/// `pub(crate)` only so `commands::config`'s tests can seed a
/// `settings.json` plus `settings.local.json` pair in a tempdir and load it
/// through the real loader instead of reproducing the loader in a test. No
/// production caller outside this module.
pub(crate) fn load_settings_from_path(path: &Path) -> AppSettings {
    load_settings_from_path_with_blocking_menus_publish(path, None)
}

pub(crate) fn load_settings_from_path_with_blocking_menus_publish(
    path: &Path,
    publish: Option<crate::config::local_config_io::ConfigPublisher<'_>>,
) -> AppSettings {
    let mut startup = None;
    let (mut settings, legacy_profiles_detected, legacy_profiles_contents) =
        read_settings_for_startup_with_capture(path, Some(&mut startup));
    if settings.project_paths_persistence_error.is_some() {
        return settings;
    }
    apply_loaded_window_migrations(&mut settings);

    let (legacy_profile_work, profile_preview_rejected) = startup_legacy_profile_flags(
        &settings,
        path,
        legacy_profiles_contents.as_deref(),
        legacy_profiles_detected,
    );

    // Migration — translates legacy startOnlyCoordinators (if present).
    // Track whether the legacy field was on disk so we can fire a single save
    // at the end of the function (Grinch Z3 — without this, upgrade users
    // with an existing root_token never persist the migration and the legacy
    // key lingers in settings.json, spamming the migration log on every launch).
    let issue_248_migrated = settings.legacy_start_only_coordinators.is_some();
    apply_issue_248_migration(&mut settings);

    // Auto-generate root token if missing.
    let mut needs_save = issue_248_migrated || legacy_profile_work;
    if settings.root_token.is_none() {
        settings.root_token = Some(uuid::Uuid::new_v4().to_string());
        log::info!("Generated new root token");
        needs_save = true;
    }
    let mut startup_writable = if profile_preview_rejected {
        Err("profile migration preview rejected; no startup publication".to_owned())
    } else {
        registered_profile_raw_gate(path)
    };
    if legacy_profile_work
        && startup_writable.is_ok()
        && !settings
            .local_overlay_state
            .owns_top_level("codingAgentProfiles")
    {
        // Enter the admitted Preserve funnel before raw exports/adoption/repair.
        // Its complete source preflight precedes migration and backup publishers.
        match save_settings_value_with_startup(
            &settings,
            path,
            ProjectWriteMode::Preserve,
            startup.as_ref(),
        ) {
            Ok(written) => {
                settings = written;
                needs_save = false;
                // A successful transfer changes the physical row owner. Later
                // independent startup work must use a fresh correspondence image.
                if let Err(reason) =
                    capture_project_settings_with_startup(path, false, Some(&mut startup))
                {
                    startup_writable = Err(reason);
                }
            }
            Err(error) => {
                let reason =
                    report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings);
                startup_writable = Err(reason);
            }
        }
    }
    if let Err(reason) = &startup_writable {
        log::warn!("[profiles] startup publication skipped: {reason}");
    }
    let exported = startup_writable.is_ok()
        && export_blocking_menus_with_startup(
            &mut settings,
            path,
            publish.unwrap_or(&crate::config::local_config_io::publish_temp_config),
            startup.as_mut(),
        );
    if exported {
        log::info!("[settings-migration] #1905 - moved blockingMenus out of settings.json");
        needs_save = true;
    }
    if startup_writable.is_ok() && export_agents_to_instance_file(&mut settings, path) {
        needs_save = true;
    }
    if startup_writable.is_ok() && adopt_orphaned_profiles(&mut settings) {
        needs_save = true;
    }
    if startup_writable.is_ok()
        && repair_coding_agent_profiles_config(
            &mut settings.coding_agent_profiles,
            &settings.agents,
        )
    {
        log::info!("[settings-migration] repaired codingAgentProfiles invariants");
        needs_save = true;
    }
    if needs_save && startup_writable.is_ok() {
        persist_loaded_settings_migrations(
            &mut settings,
            path,
            legacy_profiles_detected,
            &legacy_profiles_contents,
            startup.as_ref(),
        );
    }

    // Startup migrations may move ownership or materialize profiles. Birth seeds
    // must describe the post-migration physical inputs, never the provisional load.
    settings.coding_agent_identity_physical = capture_project_settings(path, false)
        .ok()
        .and_then(|(captured, _, _)| captured.coding_agent_identity_physical);
    refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);
    settings
}

/// The startup legacy-profile work flag and whether its preview was rejected.
fn startup_legacy_profile_flags(
    settings: &AppSettings,
    path: &Path,
    legacy_profiles_contents: Option<&str>,
    legacy_profiles_detected: bool,
) -> (bool, bool) {
    // The main-file diagnostic remains separate for its original-byte backup.
    // A sidecar-owned legacy cause must be reachable without that diagnostic.
    match startup_profile_legacy_work(
        settings,
        path,
        legacy_profiles_contents,
        legacy_profiles_detected,
    ) {
        Ok(Some(actionable)) => (actionable, false),
        Ok(None) => {
            log::warn!("[profiles] legacy action awaits unambiguous owner routing");
            (legacy_profiles_detected, false)
        }
        Err(reason) => {
            log::warn!("[profiles] legacy action preview rejected: {reason}");
            (false, true)
        }
    }
}

#[cfg(test)]
pub(crate) fn read_settings_for_startup(path: &Path) -> (AppSettings, bool, Option<String>) {
    read_settings_for_startup_with_capture(path, None)
}

pub(crate) fn read_settings_for_startup_with_capture(
    path: &Path,
    startup: Option<&mut Option<StartupAgentRows>>,
) -> (AppSettings, bool, Option<String>) {
    match capture_project_settings_with_startup(path, true, startup) {
        Ok(captured) => captured,
        Err(error) => {
            let mut settings = AppSettings::default();
            set_agents_layer_state(&mut settings, path, agents_layer_state_at(path));
            (unavailable_project_settings(settings, error), false, None)
        }
    }
}

pub(crate) fn apply_loaded_window_migrations(settings: &mut AppSettings) {
    // 0.8.0 unified-window migration — seed main_* from legacy fields on first load
    // after upgrade. Runs BEFORE root_token auto-gen so the migrated values persist
    // via the same save. The deprecated `sidebar_geometry`/`terminal_geometry` fields
    // are automatically dropped from disk by `skip_serializing_if` on the next save.
    // (D7c): each of these three migrations writes its destination key from a
    // legacy source on the typed struct AFTER the merge, so an overlay that owns the
    // destination would have its override silently overwritten from the base file.
    // Owning the destination suppresses the migration; with no overlay in force
    // `owns_top_level` is false for every key and the behaviour is unchanged.
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_GEOMETRY)
        && settings.main_geometry.is_none()
        && let Some(ref g) = settings.terminal_geometry
    {
        settings.main_geometry = Some(g.clone());
        log::info!("[settings-migration] seeded main_geometry from legacy terminal_geometry");
    }
    // Seed main_zoom from sidebar_zoom on first boot. EPSILON guard: avoid clobbering
    // a user-set main_zoom=1.0 (which would equal default_zoom) with an effectively-unity
    // sidebar_zoom. See A3.10 / Arb-2.
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ZOOM)
        && (settings.main_zoom - default_zoom()).abs() < f64::EPSILON
        && (settings.sidebar_zoom - default_zoom()).abs() > f64::EPSILON
    {
        settings.main_zoom = settings.sidebar_zoom;
        log::info!("[settings-migration] seeded main_zoom from legacy sidebar_zoom");
    }
    // Seed main_always_on_top from legacy sidebar_always_on_top.
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ALWAYS_ON_TOP)
        && !settings.main_always_on_top
        && settings.sidebar_always_on_top
    {
        settings.main_always_on_top = true;
        log::info!(
            "[settings-migration] seeded main_always_on_top from legacy sidebar_always_on_top"
        );
    }
}

/// Read only the `logLevel` field from `settings.json` without triggering migrations,
/// auto-token-gen, or any in-memory mutation. Used by `lib.rs` at logger-init time so
/// the full `load_settings` flow can run post-init with log calls captured.
///
/// Returns `None` on missing file, missing field, malformed JSON, unreadable filesystem,
/// or any other read error — fully read-only and side-effect-free.
/// (D16): routed through the merged (base plus `settings.local.json`) view.
pub(crate) fn read_log_level_from_path(path: &std::path::Path) -> Option<String> {
    read_merged_top_level_key(path, "logLevel")?
        .as_str()
        .map(String::from)
}

/// See `read_log_level_from_path`. Resolves the canonical settings path and delegates.
pub fn read_log_level_only() -> Option<String> {
    read_log_level_from_path(&settings_path()?)
}

/// (D16): routed through the merged (base plus `settings.local.json`) view.
pub(crate) fn read_activity_log_enabled_from_path(path: &std::path::Path) -> bool {
    read_merged_top_level_key(path, "activityLogEnabled")
        .as_ref()
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub fn read_activity_log_enabled_only() -> bool {
    match settings_path() {
        Some(path) => read_activity_log_enabled_from_path(&path),
        None => false,
    }
}

/// (D16): routed through the merged (base plus `settings.local.json`) view.
pub(crate) fn read_ipc_blackbox_enabled_from_path(path: &std::path::Path) -> bool {
    read_merged_top_level_key(path, "ipcBlackBoxEnabled")
        .as_ref()
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Read once at boot (#1707): the renderer black box follows the value the
/// process started with, never a later save.
pub fn read_ipc_blackbox_enabled_only() -> bool {
    match settings_path() {
        Some(path) => read_ipc_blackbox_enabled_from_path(&path),
        None => false,
    }
}
