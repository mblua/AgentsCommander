//! Pure parse, layer composition and default/overlay fallback for `AppSettings`.
//! Includes startup parsing and #248 migration; excludes file capture and locking.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::agent::{
    coding_agent_identity_physical_from_raw, duplicate_profile_document, finalize_agent_order,
    legacy_profiles_shape_present, merge_agents_instance_groups, read_agents_instance_file,
    read_agents_instance_file_labeled, registered_profiles_for_read, restore_codex_home_carrier,
    selected_registered_profile_owner, set_agents_layer_state, AgentsInstanceRead,
    StartupAgentRows,
};
use super::agent_schema::CONFIGURATION_COMMAND_PAIRS;
use super::agents_layer::AgentsLayerState;
use super::naming::{agents_instance_path, AGENTS_INSTANCE_KEYS};
use super::overlay::{
    report_overlay_diagnostics, OVERLAY_DERIVED_ID_CLOSURES, OVERLAY_INELIGIBLE_DISK_KEYS,
    OVERLAY_INELIGIBLE_LEGACY_KEYS, OVERLAY_KEY_RESTORE_COORDINATOR_WAKE_STATE,
};
use super::project_path::{
    apply_project_decode_to_value, production_instance_base, replace_project_projection,
};
use super::project_state as projects;
use super::schema::{
    repair_loaded_response_close_settings, repair_loaded_room_idle_confirmation_settings,
    AppSettings,
};
use super::source::{refresh_agent_id_hashes, refresh_pair_id_hashes};
use crate::config::local_overlay::LocalSettingsOverlay;
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::Arc;

pub(crate) fn parse_settings_json_with_projection_labeled(
    contents: &str,
    source: &str,
    io_path: Option<&Path>,
    settings_path: Option<&Path>,
    projection: Option<&Map<String, Value>>,
) -> Result<(AppSettings, bool), String> {
    parse_settings_with_startup(contents, source, io_path, settings_path, projection, None)
}

pub(crate) fn parse_settings_with_startup(
    contents: &str,
    source: &str,
    io_path: Option<&Path>,
    settings_path: Option<&Path>,
    projection: Option<&Map<String, Value>>,
    startup: Option<&mut Option<StartupAgentRows>>,
) -> Result<(AppSettings, bool), String> {
    if let Some(reason) = duplicate_profile_document(
        contents.as_bytes(),
        settings_path.unwrap_or_else(|| Path::new(source)),
    ) {
        log::warn!("{reason}");
    }
    let value: Value = serde_json::from_str(contents)
        .map_err(|e| format!("Failed to parse settings file: {e}"))?;
    // One read of the agents file serves both the physical-group census and the
    // layer-30 merge; the merge label is the settings path, as before.
    let agents = io_path.map(|io| {
        read_agents_instance_file_labeled(
            &agents_instance_path(io),
            &agents_instance_path(settings_path.unwrap_or(io)),
        )
    });
    let (mut settings, legacy_profiles, agents_layer) = compose_settings_parts(
        value,
        source,
        settings_path,
        projection,
        agents,
        |value| match io_path {
            Some(p) => crate::config::settings::overlay::load_settings_overlay(
                p,
                value,
                OVERLAY_INELIGIBLE_DISK_KEYS,
                OVERLAY_INELIGIBLE_LEGACY_KEYS,
                OVERLAY_DERIVED_ID_CLOSURES,
                CONFIGURATION_COMMAND_PAIRS,
            ),
            None => LocalSettingsOverlay::default(),
        },
        startup,
    )?;
    if let (Some(p), Some(state)) = (settings_path, agents_layer) {
        set_agents_layer_state(&mut settings, p, state);
    }
    repair_loaded_response_close_settings(&mut settings, source);
    repair_loaded_room_idle_confirmation_settings(&mut settings, source);
    Ok((settings, legacy_profiles))
}

/// Settings, the legacy-profiles flag and the agents layer state, unregistered.
pub(crate) type ComposedSettings = (AppSettings, bool, Option<AgentsLayerState>);

/// The pure composition core of `parse_settings_with_startup`: projection, the
/// six-field decode, agents groups, carrier and physical identity, the overlay
/// over the same lists and pairs, serde, order and id hashes. It performs no IO
/// itself; the agents read and the overlay merge are supplied by the caller, so
/// the owner's single capture reuses this exact sequence over captured bytes.
/// `merge_label` is the settings path that enables the agents merge and the
/// undecodable-overlay fallback. The agents layer state is returned, not
/// registered, so the caller decides whether a process-wide registry changes.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "serialized settings are always a JSON object"
)]
pub(crate) fn compose_settings_parts(
    mut value: Value,
    source: &str,
    merge_label: Option<&Path>,
    projection: Option<&Map<String, Value>>,
    agents: Option<AgentsInstanceRead>,
    overlay_merge: impl FnOnce(&mut Value) -> LocalSettingsOverlay,
    mut startup: Option<&mut Option<StartupAgentRows>>,
) -> Result<ComposedSettings, String> {
    let settings_path = merge_label;
    if let (Some(object), Some(projection)) = (value.as_object_mut(), projection) {
        replace_project_projection(object, projection);
    }
    let legacy_profiles = value.as_object().is_some_and(legacy_profiles_shape_present);
    let main_profile_owner = value.as_object().expect("settings object").clone();
    let (physical_sidecar, physical_groups) = physical_agents_view(agents.as_ref());
    // (B3): the agents file is layer 30, under the layer-50 overlay, so it is
    // merged into the raw base object here: after the detection above, so
    // `legacy_profiles` stays a property of the settings file, and before the
    // `pre_merge` clone, so the undecodable fallback carries its groups.
    let agents_layer = settings_path.zip(agents).map(|(label, read)| {
        merge_agents_instance_groups(
            agents_instance_path(label),
            read,
            &mut value,
            startup.as_deref_mut(),
        )
    });
    // (D21): the clone must be taken BEFORE the merge, because the merge is
    // in place and the overlay's presence is not known until it returns. Gated on
    // `settings_path.is_some()`, which is true on all three production loaders and
    // false on the in-module test call sites. Cost: one Value clone per load.
    let pre_merge = settings_path.map(|_| value.clone());
    // (D5): the merge point, after the legacy-shape detection and before the
    // project decode. Merging after the detection keeps the `legacy_profiles` flag
    // a property of the base file alone and makes the B7 cross-key edge impossible.
    let physical_base = value.clone();
    let mut overlay = overlay_merge(&mut value);
    let profile_owner = selected_registered_profile_owner(
        &main_profile_owner,
        physical_sidecar.as_ref(),
        !overlay.owns_top_level("codingAgentProfiles"),
    );
    let profile_owner_view = registered_profiles_for_read(&profile_owner);
    if let (Some(object), Some(base)) = (value.as_object_mut(), &pre_merge) {
        restore_codex_home_carrier(object, base.get("codingAgentProfiles"));
    }
    let mut identity_physical =
        coding_agent_identity_physical_from_raw(&value, &physical_groups, &overlay);
    let unmerged = if overlay.is_empty() { None } else { pre_merge };
    // Decode the six project fields and replace the three runtime fields
    // with the SELECTED canonical paths BEFORE deserializing the rest of
    // AppSettings, so a wrong-typed project field cannot fail unrelated settings
    // deserialization and unresolved/conflicting pairs survive in hidden state.
    let base = production_instance_base();
    // (B3, option C): with the agents file unreadable, the decode error also
    // names it, so the dialog does not name only the intact settings file.
    let unreadable_agents_file = agents_layer
        .as_ref()
        .and_then(AgentsLayerState::unreadable_path)
        .map(|p| format!("; the agents file {} could not be read", p.display()))
        .unwrap_or_default();
    let decode_error = |e: serde_json::Error| {
        format!("Failed to deserialize settings from {source}: {e}{unreadable_agents_file}")
    };
    let mut projected = physical_base.clone();
    if let Some(profiles) = profile_owner_view.get("codingAgentProfiles") {
        projected["codingAgentProfiles"] = profiles.clone();
    }
    if let (Some(effective), Some(base)) = (value.as_object(), projected.as_object_mut()) {
        overlay.reapply_from(effective, base);
    }
    value = projected;
    let state =
        apply_project_decode_to_value(&mut value, base.as_deref(), &projects::FsCandidateResolver);
    let decoded: Result<AppSettings, String> = serde_json::from_value(value).map_err(decode_error);
    // (D21): a merged value that fails to decode falls back to the BASE
    // value, never to defaults. One wrong-typed leaf in settings.local.json must
    // not replace a valid base configuration.
    let (mut settings, state) = match (decoded, unmerged) {
        (Ok(settings), _) => (settings, state),
        (Err(reason), Some(mut unmerged)) => {
            identity_physical["agents"] = unmerged.get("agents").cloned().unwrap_or(Value::Null);
            identity_physical["codingAgentProfiles"] = unmerged
                .get("codingAgentProfiles")
                .cloned()
                .unwrap_or(Value::Null);
            identity_physical["quotaSources"] =
                unmerged.get("quotaSources").cloned().unwrap_or(Value::Null);
            identity_physical["groupOwnership"]["overlayPaths"] = serde_json::json!([]);
            let base_state = apply_project_decode_to_value(
                &mut unmerged,
                base.as_deref(),
                &projects::FsCandidateResolver,
            );
            if let Some(profiles) = profile_owner_view.get("codingAgentProfiles") {
                unmerged["codingAgentProfiles"] = profiles.clone();
            }
            let settings: AppSettings = serde_json::from_value(unmerged).map_err(decode_error)?;
            overlay = overlay.into_undecodable(reason);
            (settings, base_state)
        }
        (Err(reason), None) => return Err(reason),
    };
    settings.project_path_state = Arc::new(state);
    settings.coding_agent_identity_physical = Some(Arc::new(identity_physical));
    finalize_composed_settings(&mut settings, source, overlay, startup);
    Ok((settings, legacy_profiles, agents_layer))
}

/// The physical agents sidecar and its recognized group keys, from a readable
/// agents file; `None` and empty otherwise.
fn physical_agents_view(
    agents: Option<&AgentsInstanceRead>,
) -> (Option<Map<String, Value>>, Vec<String>) {
    let sidecar = agents
        .and_then(|read| read.as_ref().ok())
        .and_then(Option::as_ref);
    let groups = sidecar
        .map(|groups| {
            groups
                .keys()
                .filter(|key| AGENTS_INSTANCE_KEYS.contains(&key.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (sidecar.cloned(), groups)
}

/// The tail of `compose_settings_parts`: order and id hashes, overlay
/// diagnostics and state, and the startup rows reset when the overlay owns
/// `agents`.
fn finalize_composed_settings(
    settings: &mut AppSettings,
    source: &str,
    overlay: LocalSettingsOverlay,
    startup: Option<&mut Option<StartupAgentRows>>,
) {
    // P1 - in-memory finalize over the merged view. It is deliberately not
    // part of `needs_save`: a legacy file with no ordinals must load without a
    // disk write or a backup rotation.
    finalize_agent_order(&mut settings.agents);
    refresh_agent_id_hashes(&mut settings.agents);
    refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);
    settings.normalize_context_history_sessions();
    report_overlay_diagnostics(source, &overlay);
    settings.local_overlay_state = Arc::new(overlay);
    if settings.local_overlay_state.owns_top_level("agents")
        && let Some(startup) = startup
    {
        *startup = None;
    }
}

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "serialized settings are always a JSON object"
)]
pub(crate) fn default_settings_with_overlay_captured(
    settings_path: &Path,
    source: &str,
    projection: &Map<String, Value>,
) -> AppSettings {
    // Total by construction: `AppSettings` is a struct with named fields, so serde
    // always produces an object. The arm exists so the function has no panic.
    let Ok(mut value @ Value::Object(_)) = serde_json::to_value(AppSettings::default()) else {
        return AppSettings::default();
    };
    // Drop only the synthetic default colour, so an absent overlay key
    // decodes as `None` and normalizes to the effective last window.
    if let Some(defaults) = value.as_object_mut() {
        defaults.remove("contextHistoryColorSessions");
    }
    let overlay = crate::config::settings::overlay::load_settings_overlay(
        settings_path,
        &mut value,
        OVERLAY_INELIGIBLE_DISK_KEYS,
        OVERLAY_INELIGIBLE_LEGACY_KEYS,
        OVERLAY_DERIVED_ID_CLOSURES,
        CONFIGURATION_COMMAND_PAIRS,
    );
    let agents_base = read_agents_instance_file(&agents_instance_path(settings_path))
        .ok()
        .flatten();
    restore_codex_home_carrier(
        value.as_object_mut().unwrap(),
        agents_base
            .as_ref()
            .and_then(|base| base.get("codingAgentProfiles")),
    );
    // Unconditionally, and BEFORE the early return: `is_empty()` is also true for a
    // REJECTED overlay, so returning first would swallow the very diagnostics D8
    // mandates on a malformed local file.
    report_overlay_diagnostics(source, &overlay);
    replace_project_projection(value.as_object_mut().unwrap(), projection);
    let state = apply_project_decode_to_value(
        &mut value,
        production_instance_base().as_deref(),
        &projects::FsCandidateResolver,
    );
    match serde_json::from_value::<AppSettings>(value) {
        Ok(mut settings) => {
            settings.project_path_state = Arc::new(state);
            // P1 - same in-memory finalize as the normal parse, applied to
            // the defaults-plus-overlay view; still no write.
            finalize_agent_order(&mut settings.agents);
            refresh_agent_id_hashes(&mut settings.agents);
            refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);
            settings.local_overlay_state = Arc::new(overlay);
            repair_loaded_response_close_settings(&mut settings, source);
            repair_loaded_room_idle_confirmation_settings(&mut settings, source);
            settings.normalize_context_history_sessions();
            settings
        }
        Err(e) => {
            // D21 with `AppSettings::default()` as the fallback. 4.2e step 5 says
            // "record `MergedValueUndecodable`, render THAT record", singular: the
            // ineligible-key drops were already rendered above and
            // `into_undecodable` preserves them, so rendering this overlay's whole
            // record list would emit every drop a second time. A default overlay
            // carries the new record alone, and the value returned is
            // `AppSettings::default()` either way, so the state the caller adopts
            // is unchanged.
            let undecodable = LocalSettingsOverlay::default().into_undecodable(e.to_string());
            report_overlay_diagnostics(source, &undecodable);
            AppSettings::default()
        }
    }
}

/// One-shot migration: translate the legacy
/// `startOnlyCoordinators` field into the new state-sensitive
/// `restore_coordinator_wake_state`. Idempotent — once the legacy carrier is
/// cleared (`.take()`), subsequent calls see `None` and do nothing.
///
/// Translation rules:
///   - legacy `true`  → new `true`  (preserve "smart startup" intent under new semantics).
///   - legacy `false` → new `false` (legacy "wake everything" mode is removed; closest
///     equivalent under the new model is "wake nothing").
///
/// Conflict handling (Grinch Z4): if the user (or a third-party tool) wrote
/// BOTH keys and the new field already differs from the legacy intent, emit a
/// `warn!` and keep the new field's existing value — never silently overwrite
/// a deliberate `restoreCoordinatorWakeState` with a stale legacy value.
pub(crate) fn apply_issue_248_migration(settings: &mut AppSettings) {
    // (D7c): the overlay owns `restoreCoordinatorWakeState`, so this migration
    // would overwrite the operator's value from the base file's legacy key. Return
    // WITHOUT taking the legacy carrier: dropping it here would delete
    // `startOnlyCoordinators` from the base file while `restore_base` simultaneously
    // restored `restoreCoordinatorWakeState` to its (usually absent) base value, and
    // the migration would be lost rather than deferred. Leaving the carrier in place
    // costs one idempotent save per launch and makes the migration run correctly the
    // first time the overlay is removed. See plan D7c and evidence 2.11b row R4.
    if settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_RESTORE_COORDINATOR_WAKE_STATE)
    {
        return;
    }
    if let Some(legacy) = settings.legacy_start_only_coordinators.take() {
        if !settings.restore_coordinator_wake_state {
            settings.restore_coordinator_wake_state = legacy;
            log::info!(
                "[settings-migration] #248 — translated legacy startOnlyCoordinators={} → \
                    restoreCoordinatorWakeState={}",
                legacy,
                settings.restore_coordinator_wake_state
            );
        } else if legacy != settings.restore_coordinator_wake_state {
            log::warn!(
                "[settings-migration] #248 — conflicting state on disk: legacy \
                    startOnlyCoordinators={} but restoreCoordinatorWakeState={} already set; \
                    keeping the new value, dropping legacy",
                legacy,
                settings.restore_coordinator_wake_state
            );
        }
        // else: legacy and new agree → silent drop, no log.
    }
}
