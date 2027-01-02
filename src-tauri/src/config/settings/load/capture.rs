//! Locked settings capture and read-only CLI loading.
//! Owns `capture_project_settings`: verify and retain the parent directory, run the raw profile
//! gate, optionally migrate project paths, select the project source, then decode it or fall
//! back to defaults or an unavailable-project state.
//! Test parsers select the projection here. Production parsing and composition stay in load.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::agent::{
    agents_layer_state_at_labeled, collect_registered_profile_gate,
    recheck_registered_profile_gate, set_agents_layer_state, RegisteredProfileCapture,
    RegisteredProfileProblemKind, StartupAgentRows,
};
use super::super::composition::{
    default_settings_with_overlay_captured, parse_settings_json_with_projection_labeled,
    parse_settings_with_startup,
};
use super::super::field::{
    FIELD_ARCHIVED, FIELD_ARCHIVED_REL, FIELD_PROJECT_PATH, FIELD_PROJECT_PATHS,
    FIELD_PROJECT_PATHS_REL, FIELD_PROJECT_PATH_REL,
};
use super::super::project_path::{
    apply_project_decode_to_value, empty_project_transaction,
    ensure_project_paths_migrated_at_labeled_path, production_instance_base,
    project_migration_error_labeled, read_raw_project_source_labeled_with_limit,
    select_project_source_at_labeled_path_with_limit,
};
use super::super::project_state as projects;
use super::super::save_error::{
    report_settings_save_error, SettingsSaveError, SettingsSaveLegacyOutward, SettingsSaveReason,
    SettingsSaveReportSurface, SettingsSaveStage,
};
use super::super::schema::{unavailable_project_settings, AppSettings};
#[cfg(test)]
use super::PROJECT_SOURCE_CAPTURE_HOOK;
use crate::filesystem::settings_file;
use serde_json::{Map, Value};
use std::path::Path;

#[cfg(test)]
use super::super::project_path::select_project_source_locked;

/// (D5): `settings_path` is `Some` on every production loader and `None` on
/// the in-module test call sites. `None` means "no overlay lookup".
#[cfg(test)]
pub(crate) fn parse_settings_json(
    contents: &str,
    source: &str,
    settings_path: Option<&Path>,
) -> Result<(AppSettings, bool), String> {
    match settings_path {
        None => parse_settings_json_with_projection(contents, source, None, None),
        Some(path) => {
            let transaction =
                empty_project_transaction(path, "parse_settings_json").map_err(|error| {
                    report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
                })?;
            let selected = select_project_source_locked(&transaction).map_err(|error| {
                report_settings_save_error(error, SettingsSaveReportSurface::GeneralSettings)
            })?;
            parse_settings_json_with_projection(
                contents,
                source,
                Some(path),
                Some(&selected.projection),
            )
        }
    }
}

#[cfg(test)]
pub(crate) fn parse_settings_json_with_projection(
    contents: &str,
    source: &str,
    settings_path: Option<&Path>,
    projection: Option<&Map<String, Value>>,
) -> Result<(AppSettings, bool), String> {
    parse_settings_json_with_projection_labeled(
        contents,
        source,
        settings_path,
        settings_path,
        projection,
    )
}

pub(crate) fn capture_project_settings(
    path: &Path,
    migrate: bool,
) -> Result<(AppSettings, bool, Option<String>), String> {
    capture_project_settings_with_startup(path, migrate, None)
}

pub(crate) fn capture_project_settings_with_startup(
    path: &Path,
    migrate: bool,
    mut startup: Option<&mut Option<StartupAgentRows>>,
) -> Result<(AppSettings, bool, Option<String>), String> {
    let lock_error = |reason| {
        SettingsSaveError::semantic(
            SettingsSaveStage::LockAcquire,
            path,
            None,
            reason,
            SettingsSaveLegacyOutward::SettingsLockUnavailable,
        )
    };
    let report = |error: SettingsSaveError| {
        report_settings_save_error(
            error.with_capture_labels(path),
            SettingsSaveReportSurface::GeneralSettings,
        )
    };
    let parent = path
        .parent()
        .ok_or_else(|| report(lock_error(SettingsSaveReason::MissingParentDirectory)))?;
    settings_file::ensure_settings_directory(parent).map_err(|source| {
        report(SettingsSaveError::io(
            SettingsSaveStage::LockAcquire,
            path,
            None,
            source,
            SettingsSaveLegacyOutward::SettingsLockUnavailable,
        ))
    })?;
    match crate::path_identity::verify_component_chain_reason(parent) {
        Ok(()) | Err(crate::path_identity::PathRule::ComponentIsLink) => {}
        Err(_) => return Err(report(lock_error(SettingsSaveReason::LockIdentityRejected))),
    }
    let physical_parent = settings_file::canonical_settings_parent(parent)
        .map_err(|_| report(lock_error(SettingsSaveReason::LockIdentityRejected)))?;
    // Windows retains a no-share-delete handle. Unix detects persistent
    // replacement, not transient A -> B -> A absolute-path substitution.
    let retained = crate::path_identity::retain_directory(&physical_parent)
        .map_err(|_| report(lock_error(SettingsSaveReason::LockIdentityRejected)))?;
    let leaf = path
        .file_name()
        .ok_or_else(|| report(lock_error(SettingsSaveReason::LockIdentityRejected)))?;
    let physical = retained.identity().canonical_path.join(leaf);
    let transaction = empty_project_transaction(&physical, "capture_project_settings")
        .map_err(|error| report(error.with_capture_labels(path)))?;
    retained
        .verify_current()
        .map_err(|_| report(lock_error(SettingsSaveReason::LockIdentityRejected)))?;
    #[cfg(test)]
    PROJECT_SOURCE_CAPTURE_HOOK.with(|hook| {
        if let Some(callback) = hook.borrow().as_ref() {
            callback(path);
        }
    });
    let raw_profile_capture = collect_registered_profile_gate(&transaction.path);
    if let Some(reason) = raw_profile_capture.ordinary_error() {
        log::warn!("[profiles] {reason}");
    }
    let migration_error =
        capture_migration_error(&transaction.path, path, migrate, &raw_profile_capture);
    let selected = match migration_error {
        Some(error) => Err(error),
        None => select_project_source_at_labeled_path_with_limit(
            &transaction.path,
            path,
            16 * 1024 * 1024,
        ),
    };
    let captured = if has_lenient_duplicate(
        &raw_profile_capture,
        selected.as_ref().err(),
        &transaction.path,
    ) {
        // The ordinary reader remains lenient. The strict project selector must
        // not turn an unrelated duplicate into project persistence failure.
        capture_lenient_source(
            path,
            &transaction.path,
            selected.as_ref().ok().map(|selected| &selected.projection),
            startup.as_deref_mut(),
            // #5914 The selector saw no base file: a later NotFound read agrees with that absence.
            matches!(&selected, Ok(selected) if selected.legacy.is_none()),
        )
    } else {
        match selected {
            Ok(selected) => match selected.legacy {
                Some(legacy) => capture_legacy_source(
                    path,
                    &transaction.path,
                    legacy.bytes,
                    &selected.projection,
                    startup,
                ),
                None => Ok(capture_default_source(
                    path,
                    &transaction.path,
                    &selected.projection,
                )),
            },
            Err(error) => Ok(capture_unavailable_source(path, &transaction.path, error)),
        }
    };
    // Every fallback passes this check while the same lock is still held.
    if retained.verify_current().is_err() {
        let message = report(lock_error(SettingsSaveReason::LockIdentityRejected));
        return lock_rejected_capture(captured, message);
    }
    captured
}

fn capture_migration_error(
    transaction_path: &Path,
    path: &Path,
    migrate: bool,
    raw_profile_capture: &RegisteredProfileCapture,
) -> Option<SettingsSaveError> {
    if !(migrate && raw_profile_capture.admits_project_migration(transaction_path)) {
        return None;
    }
    let mut checked = false;
    ensure_project_paths_migrated_at_labeled_path(transaction_path, path, &mut |stage, _| {
        if !checked
            && matches!(
                stage,
                "backup_create" | "destination_before_write" | "source_cleanup"
            )
        {
            recheck_registered_profile_gate(&raw_profile_capture.participant_documents()).map_err(
                |reason| {
                    project_migration_error_labeled(
                        transaction_path,
                        path,
                        SettingsSaveStage::ProjectPathsRefreshDiskGate,
                        &reason,
                    )
                },
            )?;
            checked = true;
        }
        Ok(())
    })
    .err()
}

fn has_lenient_duplicate(
    raw_profile_capture: &RegisteredProfileCapture,
    selected_error: Option<&SettingsSaveError>,
    transaction_path: &Path,
) -> bool {
    raw_profile_capture
        .problems
        .iter()
        .any(|problem| problem.kind == RegisteredProfileProblemKind::DuplicateMember)
        && selected_error.is_none_or(|error| error.target_path.as_path() == transaction_path)
}

fn capture_default_source(
    path: &Path,
    transaction_path: &Path,
    projection: &Map<String, Value>,
) -> (AppSettings, bool, Option<String>) {
    (
        default_settings_with_overlay_captured(
            transaction_path,
            &path.to_string_lossy(),
            projection,
        ),
        false,
        None,
    )
}

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "default AppSettings always serializes to JSON"
)]
fn capture_lenient_source(
    path: &Path,
    transaction_path: &Path,
    selected_projection: Option<&Map<String, Value>>,
    startup: Option<&mut Option<StartupAgentRows>>,
    base_confirmed_absent: bool,
) -> Result<(AppSettings, bool, Option<String>), String> {
    let (contents, switch_unknown) = match settings_file::read_settings_text(transaction_path) {
        Ok(contents) => (contents, false),
        Err(error) => (
            serde_json::to_string(&AppSettings::default()).expect("default settings"),
            // Unknown unless the selector also found no file (confirmed absence).
            !(base_confirmed_absent && error.kind() == std::io::ErrorKind::NotFound),
        ),
    };
    let legacy: Value = serde_json::from_str(&contents).unwrap_or_else(|_| serde_json::json!({}));
    let mut probe = legacy.clone();
    apply_project_decode_to_value(
        &mut probe,
        production_instance_base().as_deref(),
        &projects::FsCandidateResolver,
    );
    let projection = selected_projection
        .cloned()
        .unwrap_or_else(|| probe_projection(&probe));
    let parsed = parse_settings_with_startup(
        &contents,
        &path.to_string_lossy(),
        Some(transaction_path),
        Some(path),
        Some(&projection),
        startup,
    );
    parsed.map(|(mut settings, legacy)| {
        if switch_unknown {
            settings.project_skill_seeding.mark_unreadable();
        }
        (settings, legacy, Some(contents))
    })
}

fn probe_projection(probe: &Value) -> Map<String, Value> {
    probe
        .as_object()
        .map(|map| {
            let mut projection = Map::new();
            for key in [
                FIELD_PROJECT_PATH,
                FIELD_PROJECT_PATHS,
                FIELD_ARCHIVED,
                FIELD_PROJECT_PATH_REL,
                FIELD_PROJECT_PATHS_REL,
                FIELD_ARCHIVED_REL,
            ] {
                if let Some(value) = map.get(key) {
                    projection.insert(key.to_owned(), value.clone());
                }
            }
            projection
        })
        .unwrap_or_default()
}

fn capture_legacy_source(
    path: &Path,
    transaction_path: &Path,
    bytes: Vec<u8>,
    projection: &Map<String, Value>,
    mut startup: Option<&mut Option<StartupAgentRows>>,
) -> Result<(AppSettings, bool, Option<String>), String> {
    let contents = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    match parse_settings_with_startup(
        &contents,
        &path.to_string_lossy(),
        Some(transaction_path),
        Some(path),
        Some(projection),
        startup.as_deref_mut(),
    ) {
        Ok((settings, legacy_profiles)) => Ok((settings, legacy_profiles, Some(contents))),
        Err(error) => {
            if let Some(startup) = startup {
                *startup = None;
            }
            log::error!("{error}");
            // Selection succeeded; unrelated decode failure must not
            // mark the authoritative project source unavailable.
            let mut settings = default_settings_with_overlay_captured(
                transaction_path,
                &path.to_string_lossy(),
                projection,
            );
            set_agents_layer_state(
                &mut settings,
                path,
                agents_layer_state_at_labeled(transaction_path, path),
            );
            settings.project_skill_seeding.mark_unreadable();
            Ok((settings, false, None))
        }
    }
}

fn capture_unavailable_source(
    path: &Path,
    transaction_path: &Path,
    error: SettingsSaveError,
) -> (AppSettings, bool, Option<String>) {
    let message = report_settings_save_error(
        error.with_capture_labels(path),
        SettingsSaveReportSurface::GeneralSettings,
    );
    // Preserve readable unrelated values while exposing no project authorization.
    let mut settings =
        read_raw_project_source_labeled_with_limit(transaction_path, path, 16 * 1024 * 1024, false)
            .ok()
            .flatten()
            .and_then(|legacy| {
                let contents = String::from_utf8(legacy.bytes).ok()?;
                parse_settings_json_with_projection_labeled(
                    &contents,
                    &path.to_string_lossy(),
                    Some(transaction_path),
                    Some(path),
                    Some(&Map::new()),
                )
                .ok()
                .map(|pair| pair.0)
            })
            .unwrap_or_else(|| {
                default_settings_with_overlay_captured(
                    transaction_path,
                    &path.to_string_lossy(),
                    &Map::new(),
                )
            });
    set_agents_layer_state(
        &mut settings,
        path,
        agents_layer_state_at_labeled(transaction_path, path),
    );
    (unavailable_project_settings(settings, message), false, None)
}

fn lock_rejected_capture(
    captured: Result<(AppSettings, bool, Option<String>), String>,
    message: String,
) -> Result<(AppSettings, bool, Option<String>), String> {
    match captured {
        Ok((settings, _, _)) => Ok((unavailable_project_settings(settings, message), false, None)),
        Err(_) => Err(message),
    }
}

use super::super::agent::{adopt_orphaned_profiles, repair_coding_agent_profiles_config};
use super::super::composition::apply_issue_248_migration;
use super::super::field::default_zoom;
use super::super::naming::settings_path;
use super::super::overlay::{
    OVERLAY_KEY_MAIN_ALWAYS_ON_TOP, OVERLAY_KEY_MAIN_GEOMETRY, OVERLAY_KEY_MAIN_ZOOM,
};
use super::super::schema::unknown_path_defaults;
use super::super::source::refresh_pair_id_hashes;

/// CLI-only variant of `load_settings`. Reads disk and applies the same
/// in-memory migrations as `load_settings`, but does NOT auto-generate or
/// persist a `root_token`. Used by CLI verbs that mutate settings
/// (`open-project`, `new-project`) so error paths and pre-validation reads
/// do NOT silently rewrite `settings.json`.
///
/// The CLI verbs do not consume the `root_token`; if a future verb needs it,
/// `settings.root_token == None` on a brand-new install is fine — the CLI
/// is read-only with respect to it. The GUI still owns `root_token`
/// generation via the next `load_settings()` call when it boots.
///
/// **Migration duplication is intentional for this PR.** Extracting an
/// `apply_in_memory_migrations(&mut AppSettings)` helper that both loaders
/// share is a clean follow-up, but pulls in scope outside this change (touches
/// `load_settings`'s control flow). Keep both copies in lockstep until
/// then; if you add a new in-memory migration to `load_settings`, mirror
/// it here too.
pub fn load_settings_for_cli() -> AppSettings {
    match settings_path() {
        Some(path) => load_settings_for_cli_from_path(&path),
        None => {
            log::warn!(target: "agentscommander_lib::config::settings::load::cli",
                "[cli] Could not determine home directory, using defaults");
            unknown_path_defaults()
        }
    }
}

/// `load_settings_for_cli` at an explicit path, so a test can drive
/// the CLI loader over a tempdir.
pub(crate) fn load_settings_for_cli_from_path(path: &Path) -> AppSettings {
    let mut settings = match capture_project_settings(path, false) {
        Ok((settings, _, _)) => settings,
        Err(error) => unavailable_project_settings(AppSettings::default(), error),
    };

    // 0.8.0 unified-window migration — must mirror `load_settings` exactly,
    // EXCEPT for the root_token auto-gen + save_settings call.
    // The same three destination-ownership suppressions as the GUI loader.
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_GEOMETRY)
        && settings.main_geometry.is_none()
        && let Some(ref g) = settings.terminal_geometry
    {
        settings.main_geometry = Some(g.clone());
    }
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ZOOM)
        && (settings.main_zoom - default_zoom()).abs() < f64::EPSILON
        && (settings.sidebar_zoom - default_zoom()).abs() > f64::EPSILON
    {
        settings.main_zoom = settings.sidebar_zoom;
    }
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ALWAYS_ON_TOP)
        && !settings.main_always_on_top
        && settings.sidebar_always_on_top
    {
        settings.main_always_on_top = true;
    }

    // Migration — translate in-memory only. The CLI loader is forbidden
    // from writing settings.json per the §463 contract (load_settings_for_cli
    // is the read-only variant used by mutating verbs like `open-project` and
    // `new-project`; it must not race with the GUI's settings writes). The
    // next GUI launch finalizes the migration to disk via load_settings.
    apply_issue_248_migration(&mut settings);
    adopt_orphaned_profiles(&mut settings);
    repair_coding_agent_profiles_config(&mut settings.coding_agent_profiles, &settings.agents);

    refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);

    // NO root_token auto-gen, NO save_settings call.
    settings
}

/// R1: strict CLI loader for MUTATING paths and `list`/`show`. Identical to
/// `load_settings_for_cli` EXCEPT it distinguishes an ABSENT settings.json (fine:
/// start from default) from a PRESENT-but-unparseable one (Err: refuse to touch
/// it). This closes the silent-wipe hole: `load_settings_for_cli` returns a
/// default on a strict parse error, and a subsequent `save_settings` (which
/// preserves only `project_paths`, via a LENIENT `Value` read) would rewrite
/// settings.json to defaults, destroying every agent/profile/hotkey. NEVER call
/// the silent-default `load_settings_for_cli` for a write.
///
/// Keep the in-memory migration tail in lockstep with `load_settings_for_cli`
/// (see the note above that function).
pub fn load_settings_for_cli_strict() -> Result<AppSettings, String> {
    load_settings_for_cli_strict_from_path(settings_path().as_deref())
}

/// `load_settings_for_cli_strict` at an explicit path, so a test can
/// drive the strict CLI loader over a tempdir.
pub(crate) fn load_settings_for_cli_strict_from_path(
    path: Option<&Path>,
) -> Result<AppSettings, String> {
    let mut settings = match path {
        None => unknown_path_defaults(),
        Some(path) => {
            let (settings, _, _) = capture_project_settings(path, false).map_err(|error| {
                format!(
                    "s\
                ettings source could not be parsed or selected ({error}); refusing to modify it"
                )
            })?;
            if let Some(error) = &settings.project_paths_persistence_error {
                return Err(format!(
                    "settings source could not be parsed or selected ({error}); \
                    refusing to modify it"
                ));
            }
            settings
        }
    };

    // Mirror `load_settings_for_cli`'s in-memory migrations (no disk write).
    // The same three destination-ownership suppressions.
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_GEOMETRY)
        && settings.main_geometry.is_none()
        && let Some(ref g) = settings.terminal_geometry
    {
        settings.main_geometry = Some(g.clone());
    }
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ZOOM)
        && (settings.main_zoom - default_zoom()).abs() < f64::EPSILON
        && (settings.sidebar_zoom - default_zoom()).abs() > f64::EPSILON
    {
        settings.main_zoom = settings.sidebar_zoom;
    }
    if !settings
        .local_overlay_state
        .owns_top_level(OVERLAY_KEY_MAIN_ALWAYS_ON_TOP)
        && !settings.main_always_on_top
        && settings.sidebar_always_on_top
    {
        settings.main_always_on_top = true;
    }
    apply_issue_248_migration(&mut settings);
    adopt_orphaned_profiles(&mut settings);
    repair_coding_agent_profiles_config(&mut settings.coding_agent_profiles, &settings.agents);
    refresh_pair_id_hashes(&settings.agents, &mut settings.coding_agent_profiles);

    Ok(settings)
}
