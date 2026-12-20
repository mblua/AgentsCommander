//! Externalized, user-editable coding-agent catalog.
//!
//! The catalog is the "built-in coding agents you can add" list (display name,
//! command, color, instructions filename, ...). Before that it was hardcoded in
//! the frontend (`src/shared/agent-presets.ts`). This module makes it a
//! backend-owned, on-disk, user-editable JSON manifest, seeded once from an
//! embedded default and user-owned thereafter.
//!
//! The catalog now lives in the project tree at
//! `<project>/.ac/coding-agents/agents.json` (same relative layout as before,
//! including the `_seed/` masters tree), seeded per registered project at boot
//! and on every registration route, with a deterministic migration that copies a
//! legacy `<config_dir>/coding-agents/` catalog byte-for-byte into each
//! registered project. All module paths take the project's `.ac` directory as
//! their parameter; the legacy config-dir location is only ever a read/seed
//! SOURCE, never a target.
//!
//! Phase 1 scope (see `_plans/769-...` §14.2): the manifest scalars + one read
//! command, only. NO per-agent config folders, NO seed tier, NO provenance
//! state file. `settings.agents`, `AgentConfig`, and the spawn/profile/resolver
//! path are untouched.
//!
//! Seed model is **whole-file seed-once** (§14.1): write the embedded default iff
//! `agents.json` is absent, then never touch it. A user who hand-removes a
//! built-in has a *present* file, so the removal sticks (no re-seed path). A
//! present-but-corrupt file is **never overwritten**; the read
//! path reports it as `baseInvalid` instead of serving the embedded default in
//! memory.
//!
//! Code-level support switch for the built-in coding agents:
//! `catalog_format::BUILTIN_AGENT_SUPPORT` is the ONLY place a built-in is turned on or
//! off. A `false` row is enforced by the persisted READ GATE in the report
//! resolver (the key disappears from every persisted read path: the project and
//! legacy manifests; the embedded table is seed material only) and by the SEED GATE on
//! the embedded manifest bytes `ensure_seeded` writes and on the config-folder
//! masters. Already-seeded user-owned files are NEVER rewritten or trimmed by a
//! `false` row; the read gate covers them.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::time::Instant;

#[cfg(test)]
use chrono::Utc;

#[cfg(test)]
use crate::config::naming_migration;
#[cfg(test)]
use crate::config::seed_manifest::{
    has_catalog_publication, ManifestActivationToken, ManifestPathIdentity,
    ProjectSeedManifestGuard, PublishedManifestRow, SEED_MANIFEST_FILENAME,
};
#[cfg(test)]
use crate::config::settings::{AppSettings, CodingAgentEnvSource};

#[cfg(test)]
pub(crate) use crate::config::settings::independent_catalog_path;
pub(crate) use crate::config::settings::{command_executable_basename, primary_project_root};

mod definition;
mod initialization;
mod layer_local;
mod layer_managed;
mod migration;
pub(crate) mod publication;
mod report;
mod seed_master;
mod snapshot;

#[cfg(test)]
use self::definition::{
    command_is_present_with, definition_problem_reason, install_command_for_os, manifest_path,
    parse_independent_catalog, tested_level_for, welcome_status_for_with, CATALOG_SCHEMA_VERSION,
    EMBEDDED_DEFAULT_CATALOG_JSON,
};
#[cfg(test)]
use self::initialization::{
    catalog_scope_key, ensure_seeded_for_project_in, ensure_seeded_instance_in,
    run_catalog_initialization, run_catalog_initialization_with_scope, InitScope,
    CATALOG_FAMILY_RENAMES, RETIRED_CATALOG_LOCK_FILENAME,
};
#[cfg(test)]
use self::layer_local::{
    build_new_definition, compose_local_layer, parse_local_fields, parse_local_layer,
};
#[cfg(test)]
use self::layer_managed::{
    build_managed_base_bytes, build_managed_base_bytes_with_original, managed_content_sha256,
    migration_journal_path, sha256_hex, supported_shipped_definitions, CatalogReadScope,
    CatalogSourceContext, LayerDescription, CATALOG_LOCK_FILENAME, KNOWN_DEFINITION_FIELDS,
    LOCAL_CATALOG_FILENAME, LOCAL_STUB_BYTES, MIGRATION_BACKUP_FILENAME,
    MIGRATION_JOURNAL_FILENAME, MIGRATION_SOURCE_PROJECT, REPORT_CODE_LOCAL_INVALID,
    REPORT_CODE_MIGRATION_CONFLICT,
};
#[cfg(test)]
use self::migration::{
    extract_legacy_local, extract_legacy_local_mode, local_layer_bytes,
    local_layer_bytes_with_original, materialize_complete_legacy_fields, migrate_legacy,
    pin_explicit_legacy_fields, LocalRowWire,
};
#[cfg(test)]
use self::publication::CATALOG_LOCK_TIMEOUT;
#[cfg(test)]
use self::publication::{
    acquire_catalog_lock, catalog_dir, ensure_catalog_dir, local_catalog_path,
    project_catalog_path, publish_exclusive, CatalogPaths,
};
#[cfg(test)]
use self::report::{
    load_catalog_for_settings_with_config_dir, load_catalog_report,
    load_catalog_report_for_settings_with_config_dir, load_catalog_report_with_context,
};
#[cfg(test)]
use self::seed_master::{all_masters_present, EmbeddedSeedMaster, EMBEDDED_SEED_MASTERS};
#[cfg(test)]
use self::snapshot::{
    raw_install_commands_problem, read_catalog_snapshot_with, read_optional_regular_file,
    resolve_catalog_snapshot, CatalogSnapshot, ResolvedCatalog,
};
#[expect(unused_imports, reason = "Preserve the catalog facade")]
pub(crate) use crate::config::catalog_format::{
    parse_strict_json, validate_catalog_key, BUILTIN_AGENT_SUPPORT,
};
#[cfg(test)]
use crate::config::instance_artifacts::{
    CODING_AGENTS_BASE_FILENAME as CATALOG_MANIFEST_FILENAME,
    CODING_AGENTS_CATALOG_DIR_NAME as CATALOG_DIR_NAME,
};
#[cfg(test)]
use crate::config::settings::validate_definition;
#[expect(unused_imports, reason = "Preserve the catalog facade")]
pub(crate) use crate::config::settings::{
    parse_catalog_schema2, CodingAgentDefinition, IdleBurstConfig, InstallCommands,
};
#[cfg(test)]
pub(crate) use crate::config::settings::{CodingAgentCatalogSchema2, IdentityCatalogError};

#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "Preserve the catalog facade")
)]
pub(crate) use self::definition::{
    embedded_default_catalog, registered_project_roots, resolve_install_command,
    BUILTIN_TESTED_LEVEL,
};
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "Preserve the catalog facade")
)]
pub use self::definition::{welcome_status_for, CodingAgentWelcomeStatus, TestedLevel};
#[cfg(test)]
pub(crate) use self::definition::{with_builtin_agent_support_for_test, CodingAgentCatalog};
#[cfg(test)]
pub(crate) use self::initialization::ensure_seeded;
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "Preserve the catalog facade")
)]
pub(crate) use self::initialization::{
    backfill_default_project_skills, ensure_seeded_for_project,
    ensure_seeded_for_project_with_token, ensure_seeded_instance,
};
#[expect(unused_imports, reason = "Preserve the catalog facade")]
pub use self::layer_managed::CatalogDiagnostic;
#[cfg(test)]
pub(crate) use self::report::load_catalog;
pub use self::report::{
    load_catalog_for_settings, load_catalog_report_for_settings, CatalogReport, CatalogUnavailable,
};
pub(crate) use self::seed_master::command_account_key;
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "Preserve the catalog facade")
)]
pub use self::seed_master::{
    ensure_seeded_masters, master_dir_for_dest, reseed_master_for_command,
    reseedable_command_basenames, CatalogReseedState, ReseedResult,
};

#[cfg(test)]
thread_local! {
    static CATALOG_LOCK_TIMEOUT_OVERRIDE: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn catalog_lock_timeout() -> Duration {
    if let Some(timeout) = CATALOG_LOCK_TIMEOUT_OVERRIDE.with(std::cell::Cell::get) {
        return timeout;
    }
    CATALOG_LOCK_TIMEOUT
}

// Failure injection is catalog-local test plumbing, not a production runner
// framework: the hooks are `#[cfg(test)]`-only and compile to no-ops elsewhere.
#[cfg(test)]
thread_local! {
    static CATALOG_FAILURE_POINT: std::cell::Cell<Option<&'static str>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn inject_catalog_failure(point: &str) -> Result<(), String> {
    if CATALOG_FAILURE_POINT.with(std::cell::Cell::get) == Some(point) {
        CATALOG_FAILURE_POINT.with(|cell| cell.set(None));
        return Err(format!("injected catalog failure at {point}"));
    }
    Ok(())
}

// Destination-aware failure injection: one-shot, TEST-THREAD-scoped, and
// matched by point name plus destination path, so a fault armed for one
// destination can never divert another publication (base vs local stub, base
// vs backup/journal). Same catalog-local plumbing contract as the point hooks
// above: no global state, no production cost.
#[cfg(test)]
#[derive(Debug)]
struct CatalogPathFault {
    point: &'static str,
    path: PathBuf,
    kind: std::io::ErrorKind,
}

#[cfg(test)]
thread_local! {
    static CATALOG_PATH_FAULTS: std::cell::RefCell<Vec<CatalogPathFault>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn arm_catalog_path_fault(point: &'static str, path: &Path, kind: std::io::ErrorKind) {
    CATALOG_PATH_FAULTS.with(|faults| {
        faults.borrow_mut().push(CatalogPathFault {
            point,
            path: path.to_path_buf(),
            kind,
        });
    });
}

#[cfg(test)]
fn clear_catalog_path_faults() {
    CATALOG_PATH_FAULTS.with(|faults| faults.borrow_mut().clear());
}

#[cfg(test)]
fn take_catalog_path_fault(point: &str, path: &Path) -> Option<std::io::ErrorKind> {
    CATALOG_PATH_FAULTS.with(|faults| {
        let mut faults = faults.borrow_mut();
        let index = faults.iter().position(|fault| {
            fault.point == point && catalog_fault_paths_match(&fault.path, path)
        })?;
        Some(faults.remove(index).kind)
    })
}

/// Compare the armed destination with the publishing destination even when the
/// catalog directory was canonicalized by `ensure_catalog_dir` (the armed path
/// may still carry the temp-dir spelling). Both parents exist by publication
/// time.
#[cfg(test)]
fn catalog_fault_paths_match(armed: &Path, publishing: &Path) -> bool {
    if armed == publishing {
        return true;
    }
    let armed_parent = armed
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok());
    let publishing_parent = publishing
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok());
    match (armed_parent, publishing_parent) {
        (Some(armed_parent), Some(publishing_parent)) => {
            armed_parent == publishing_parent && armed.file_name() == publishing.file_name()
        }
        _ => false,
    }
}

#[cfg(test)]
pub(crate) fn hold_selected_catalog_test_lock(path: &Path) -> impl std::fmt::Debug + use<> {
    acquire_catalog_lock(&CatalogPaths::new(path.parent().expect("catalog parent"))).unwrap()
}

#[cfg(test)]
mod tests;
