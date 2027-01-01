//! Loads the personal settings overlay that sits beside the main settings file.
//! `load_settings_overlay` resolves the overlay path and merges it into the base value.
//! Owns no state; the merge rules live in `crate::config::local_overlay`.

use super::agent_schema::CONFIGURATION_COMMAND_PAIRS;
use super::field::{
    FIELD_ARCHIVED, FIELD_ARCHIVED_REL, FIELD_PROJECT_PATH, FIELD_PROJECT_PATHS,
    FIELD_PROJECT_PATHS_REL, FIELD_PROJECT_PATH_REL, FIELD_TERMINAL_SNAPSHOTS_ENABLED,
};
use crate::config::instance_artifacts::SETTINGS_LOCAL_OVERRIDE_FILE_NAME;
use crate::config::local_overlay::{DerivedIdClosure, LocalSettingsOverlay, PairedLeaf};
use crate::filesystem::settings_sources;
use serde_json::{Map, Value};
use std::path::Path;

/// Resolve the personal overlay beside the main settings file at the owner boundary.
pub(super) fn load_settings_overlay(
    settings_path: &Path,
    base: &mut Value,
    ineligible_disk: &[&str],
    ineligible_legacy: &[&str],
    derived: &[DerivedIdClosure],
    pairs: &[PairedLeaf],
) -> LocalSettingsOverlay {
    let overlay_path = settings_path.with_file_name(SETTINGS_LOCAL_OVERRIDE_FILE_NAME);
    LocalSettingsOverlay::load_and_merge_overlay_path_paired(
        &overlay_path,
        base,
        ineligible_disk,
        ineligible_legacy,
        derived,
        pairs,
    )
}

/// (D7a) - top-level settings keys whose authority is the on-disk file, not
/// the in-memory struct, and which `settings.local.json` therefore may not override.
pub(crate) const OVERLAY_INELIGIBLE_DISK_KEYS: &[&str] = &[
    "agentFileSourceByMenu",
    FIELD_ARCHIVED,
    FIELD_ARCHIVED_REL,
    FIELD_PROJECT_PATH,
    FIELD_PROJECT_PATH_REL,
    FIELD_PROJECT_PATHS,
    FIELD_PROJECT_PATHS_REL,
    "projectSkillSeeding",
    "rootToken",
    FIELD_TERMINAL_SNAPSHOTS_ENABLED,
];

/// (D7b) - legacy keys that exist only as a one-time migration source. AC
/// translates each into a different key, and one of them is removed from memory by
/// the migration itself, so an override would write a key the restore plan does not
/// own or would resurrect a key the migration exists to delete.
pub(crate) const OVERLAY_INELIGIBLE_LEGACY_KEYS: &[&str] = &[
    "agentFileSourceByMenu",
    "sidebarAlwaysOnTop",
    "sidebarZoom",
    "startOnlyCoordinators",
    "terminalGeometry",
];

/// (D13) - a repair that creates one object per element id of a source
/// array. When the overlay introduces an id into `source_key` that the base
/// array did not carry, `<derived_prefix>/<id>` joins the restore plan with the
/// base file's value at that path, so a repair driven by an overlay value can
/// never be persisted into the base file. Deliberately narrower than the whole
/// `codingAgentProfiles` key: that key has three other production writers whose
/// payloads the operator did not override. See plan D13 and evidence 2.11.
/// `identityByAgent` needs its own closure, since a sibling key does not
/// inherit the protection.
pub(crate) const OVERLAY_DERIVED_ID_CLOSURES: &[DerivedIdClosure] = &[
    DerivedIdClosure {
        source_key: "agents",
        id_field: "id",
        derived_prefix: &["codingAgentProfiles", "profilesByAgent"],
    },
    DerivedIdClosure {
        source_key: "agents",
        id_field: "id",
        derived_prefix: &["codingAgentProfiles", "identityByAgent"],
    },
];

/// (D7c) - migration destination keys. Each names a top-level key that a
/// migration WRITES after the merge, so a migration whose destination the overlay
/// owns would silently overwrite the override in memory. Owning the destination
/// suppresses the migration (plan D7c, evidence 2.11b). Four of the five are
/// written from a legacy source key on the typed struct; `agents` is the
/// exception, rewritten in place by `apply_issue_1757_migration` (D12).
/// Every suppression names one of these constants; the array is what S29 pins
/// and what a future author greps.
pub(crate) const OVERLAY_KEY_AGENTS: &str = "agents";

pub(crate) const OVERLAY_KEY_MAIN_ALWAYS_ON_TOP: &str = "mainAlwaysOnTop";

pub(crate) const OVERLAY_KEY_MAIN_GEOMETRY: &str = "mainGeometry";

/// The placement command refuses while the overlay owns this key or
/// `mainGeometry`, because `restore_base` is the last writer over the base file.
pub(crate) const OVERLAY_KEY_MAIN_DISPLAY_STATE: &str = "mainWindowDisplayState";

pub(crate) const OVERLAY_KEY_MAIN_ZOOM: &str = "mainZoom";

pub(crate) const OVERLAY_KEY_RESTORE_COORDINATOR_WAKE_STATE: &str = "restoreCoordinatorWakeState";

// Read only from test code: the suppressions name the five constants individually.
#[cfg_attr(not(test), allow(dead_code, reason = "read only from test code"))]
pub(crate) const OVERLAY_MIGRATION_DESTINATION_KEYS: &[&str] = &[
    OVERLAY_KEY_AGENTS,
    OVERLAY_KEY_MAIN_ALWAYS_ON_TOP,
    OVERLAY_KEY_MAIN_GEOMETRY,
    OVERLAY_KEY_MAIN_ZOOM,
    OVERLAY_KEY_RESTORE_COORDINATOR_WAKE_STATE,
];

/// (D16) - top-level keys whose value before the project decode differs from
/// the value `parse_settings_json` produces, so `read_merged_top_level_key` may not
/// serve them. The six project keys are rewritten or removed by
/// `apply_project_decode_to_value`. S26 derives this set from that function and fails
/// if it starts writing a key that is not listed.
pub(crate) const OVERLAY_PREMIGRATION_UNSAFE_KEYS: &[&str] = &[
    FIELD_ARCHIVED,
    FIELD_ARCHIVED_REL,
    FIELD_PROJECT_PATH,
    FIELD_PROJECT_PATH_REL,
    FIELD_PROJECT_PATHS,
    FIELD_PROJECT_PATHS_REL,
];

/// (D22) - the single site in this file that renders overlay diagnostics.
/// `local_overlay` returns typed state and never logs, which is what lets the
/// tests assert the level and the text of every record without installing a
/// global logger. `session_context.rs` has the twin of this three-line match for
/// the Markdown side; those two matches are the only deliberately unasserted
/// code this design leaves.
pub(crate) fn report_overlay_diagnostics(source: &str, overlay: &LocalSettingsOverlay) {
    use crate::config::local_overlay::OverlayDiagnosticLevel;
    for diagnostic in overlay.diagnostics(source) {
        match diagnostic.level() {
            OverlayDiagnosticLevel::Error => log::error!("{}", diagnostic.render()),
            OverlayDiagnosticLevel::Info => log::info!("{}", diagnostic.render()),
        }
    }
}

/// (D16) - one top-level key of the effective (base plus overlay) settings
/// object, read without migrations, without auto-token-gen and without any save.
/// Deliberately pre-migration AND pre-project-decode, exactly as these readers
/// were before #1737. Valid ONLY for keys outside
/// `OVERLAY_PREMIGRATION_UNSAFE_KEYS`: `apply_project_decode_to_value` rewrites
/// or removes the six project keys, so for those six the value here is not the
/// value `parse_settings_json` produces. Renders no diagnostics: the load path already
/// reports the same records and this runs twice per startup, and
/// `read_log_level_only` additionally runs before the logger exists.
pub(crate) fn read_merged_top_level_key(path: &Path, key: &str) -> Option<Value> {
    debug_assert!(
        !OVERLAY_PREMIGRATION_UNSAFE_KEYS.contains(&key),
        "#1737 D16: {key} is rewritten after the merge; read it through parse_settings_json"
    );
    let mut value = settings_sources::text(path)
        .ok()
        .and_then(|contents| serde_json::from_str::<Value>(&contents).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Map::new()));
    let _ = load_settings_overlay(
        path,
        &mut value,
        OVERLAY_INELIGIBLE_DISK_KEYS,
        OVERLAY_INELIGIBLE_LEGACY_KEYS,
        OVERLAY_DERIVED_ID_CLOSURES,
        CONFIGURATION_COMMAND_PAIRS,
    );
    value.get(key).cloned()
}
