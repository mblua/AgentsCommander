//! Read-only catalog report: the persisted catalog definitions plus visible diagnostics.
//! Owns `CatalogReport` and `CatalogUnavailable` and selects the catalog from settings.
//! It never seeds, refreshes, locks or writes; layer resolution lives in `snapshot`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::seed_manifest::{has_catalog_publication, SEED_MANIFEST_FILENAME};

use crate::config::coding_agents_catalog::definition::manifest_path;
use crate::config::coding_agents_catalog::layer_managed::{
    catalog_diagnostic, CatalogDiagnostic, CatalogReadScope, CatalogSourceContext,
    REPORT_CODE_BASE_UNAVAILABLE, REPORT_CODE_PUBLICATION_UNTRACKED,
};
use crate::config::coding_agents_catalog::snapshot::{
    read_catalog_snapshot, resolve_catalog_snapshot,
};
use crate::config::settings::{primary_project_root, AppSettings, CodingAgentDefinition};

// ---------------------------------------------------------------------------
// Persisted-only catalog report (read-only diagnostic view).
//
// `get_coding_agent_catalog_report` serves this report so the frontend can show
// persisted catalog availability and warnings BEFORE the managed-catalog
// migration is enabled. The resolver NEVER seeds, refreshes, creates
// directories, writes files, takes locks or backfills from the embedded default:
// there is no embedded command donor on this path. It returns the persisted
// definitions after the same per-entry validation, duplicate-key and built-in
// support filters the array endpoint applies, plus visible diagnostics.
//
// P5 extends this same resolver to compose the local layer; the wire
// shape below stays fixed. Since P4 the array endpoints and the updater
// resolve through the SAME resolver via `CatalogReport::into_result`, so they
// can never disagree with the report about availability.
// ---------------------------------------------------------------------------

/// The persisted-only catalog report wire shape (additive IPC; P5 extends the
/// resolver behind it, not the shape). `primaryProjectRoot` is the exact
/// trimmed root selected by `primary_project_root` (`None` only in no-project
/// mode); `sourcePath` is the selected agents.json path even when absent
/// (`None` only when the config dir cannot be resolved). `unavailable` present
/// always comes with an empty catalog; a valid empty catalog is a success.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogReport {
    pub primary_project_root: Option<String>,
    pub source_path: Option<String>,
    pub catalog: Vec<CodingAgentDefinition>,
    pub warnings: Vec<CatalogDiagnostic>,
    pub unavailable: Option<CatalogDiagnostic>,
}

impl CatalogReport {
    /// The array-shaped view of this report, shared by every array
    /// consumer (CLI, Tauri command, WebSocket, updater). Every warning is
    /// logged (the report IPC carries the same records structurally), a readable
    /// catalog - including a valid empty one - becomes `Ok`, and `unavailable`
    /// becomes the typed error instead of an empty success.
    pub fn into_result(self) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
        for warning in &self.warnings {
            log::warn!(
                "[coding-agents] {} at {}: {}",
                warning.code,
                warning.path,
                warning.reason
            );
        }
        match self.unavailable {
            Some(unavailable) => Err(unavailable.into()),
            None => Ok(self.catalog),
        }
    }
}

/// The typed unavailability of an array-shaped catalog read: the
/// report's diagnostic (stable code, affected path, sanitized reason) as an
/// error. `Display` renders `catalog unavailable (code) at path: reason`; the
/// CLI and IPC boundaries stringify it, so code/path/reason survive intact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogUnavailable {
    pub code: String,
    pub path: String,
    pub reason: String,
}

impl std::fmt::Display for CatalogUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            write!(f, "catalog unavailable ({}): {}", self.code, self.reason)
        } else {
            write!(
                f,
                "catalog unavailable ({}) at {}: {}",
                self.code, self.path, self.reason
            )
        }
    }
}

impl std::error::Error for CatalogUnavailable {}

impl From<CatalogDiagnostic> for CatalogUnavailable {
    fn from(diagnostic: CatalogDiagnostic) -> Self {
        Self {
            code: diagnostic.code,
            path: diagnostic.path,
            reason: diagnostic.reason,
        }
    }
}

/// The report when no catalog location can be resolved at all (the config dir
/// itself is unavailable): `sourcePath` is null and there is no path to
/// report, so the diagnostic carries an empty path.
pub(crate) fn report_without_source() -> CatalogReport {
    CatalogReport {
        primary_project_root: None,
        source_path: None,
        catalog: Vec::new(),
        warnings: Vec::new(),
        unavailable: Some(CatalogDiagnostic {
            code: REPORT_CODE_BASE_UNAVAILABLE.to_string(),
            path: String::new(),
            reason: "the AgentsCommander config directory could not be resolved, so no persisted \
                catalog location is available"
                .to_string(),
        }),
    }
}

/// The array-returning read adapter over the persisted-only report.
/// `Ok` carries the validated persisted definitions exactly as the report
/// selected them (a valid empty list is honored verbatim: the user removed all
/// built-ins); `Err` carries the report's unavailability diagnostic (code +
/// path + reason). The embedded default is NEVER substituted on this path and
/// nothing is written, seeded or created. Every report warning is logged so
/// array consumers get the same diagnostics the report IPC carries
/// structurally. `ac_dir` is the project's `.ac` directory (or, in
/// no-project mode, the legacy config dir, which yields
/// `<config_dir>/coding-agents/agents.json` through the same relative layout).
#[cfg(test)]
pub fn load_catalog(ac_dir: &Path) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_report(ac_dir).into_result()
}

/// The catalog read root for the UI/CLI read commands. With a primary project
/// root the primary project's `.ac/coding-agents` catalog is served and the
/// legacy location is NEVER consulted (a user who deletes the primary file gets
/// `baseUnavailable`, never the legacy copy or the embedded default). With NO
/// registered project the LEGACY `<config_dir>/coding-agents` catalog is served
/// when one exists (read-only, never written; pre-migration installs with zero
/// projects keep today's read behavior); an absent instance catalog is
/// `baseUnavailable`, never the embedded default.
///
/// Result adapter over `load_catalog_report_for_settings`: one
/// settings snapshot selects the root and the untouched report drives both the
/// selection and the diagnostics. P5 extends the resolver behind this
/// same adapter.
pub fn load_catalog_for_settings(
    settings: &AppSettings,
) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_for_settings_with_config_dir(settings, crate::config::config_dir())
}

/// Testable twin of [`load_catalog_for_settings`] with the resolved config dir
/// injected, mirroring `load_catalog_report_for_settings_with_config_dir`.
pub(crate) fn load_catalog_for_settings_with_config_dir(
    settings: &AppSettings,
    config_dir: Option<PathBuf>,
) -> Result<Vec<CodingAgentDefinition>, CatalogUnavailable> {
    load_catalog_report_for_settings_with_config_dir(settings, config_dir).into_result()
}

/// Load the persisted-only catalog report for one catalog root directory (a
/// project's `.ac` dir, or the legacy `<config_dir>` root in no-project mode).
/// `primaryProjectRoot` is left `None` here; the settings wrapper fills it.
/// This public entry point speaks for DIRECT callers (the array adapter and
/// context-free CLI/IPC reads), so it always uses the neutral wording; the
/// settings wrapper threads its own project/instance context privately.
/// Direct reads resolve 10/50 only; callers needing the primary project layer
/// use [`load_catalog_report_for_settings`].
/// READ-ONLY: never seeds, creates directories, refreshes, locks or writes.
/// `unavailable` is set (with an empty catalog) for a missing/unreadable/
/// nonregular/link source, invalid JSON, an unsupported explicit schemaVersion
/// or an invalid root shape; a valid empty catalog is a success. A managed base
/// composes its local layer behind the same resolver; a legacy base stays
/// readable and reports the pending migration. Definitions keep persisted order
/// after filtering; no embedded donor is ever consulted.
#[cfg(test)]
pub fn load_catalog_report(ac_dir: &Path) -> CatalogReport {
    load_catalog_report_with_context(
        ac_dir,
        CatalogSourceContext::Direct,
        CatalogReadScope::Instance,
    )
    .0
}

pub(crate) fn load_catalog_report_with_context(
    ac_dir: &Path,
    context: CatalogSourceContext,
    scope: CatalogReadScope,
) -> (CatalogReport, bool) {
    let path = manifest_path(ac_dir);
    let mut report = CatalogReport {
        primary_project_root: None,
        source_path: Some(path.display().to_string()),
        catalog: Vec::new(),
        warnings: Vec::new(),
        unavailable: None,
    };
    let snapshot = match read_catalog_snapshot(ac_dir, scope) {
        Ok(snapshot) => snapshot,
        Err(reason) => {
            report.unavailable = Some(catalog_diagnostic(
                REPORT_CODE_BASE_UNAVAILABLE,
                &path,
                reason,
            ));
            return (report, false);
        }
    };
    let resolved = resolve_catalog_snapshot(ac_dir, snapshot, context);
    report.catalog = resolved.catalog;
    report.warnings = resolved.warnings;
    report.unavailable = resolved.unavailable;
    (report, resolved.base_verified_managed)
}

/// Settings-level resolver: the primary project root (first nonblank
/// `project_paths` entry, else the legacy `project_path`) selects the project's
/// `.ac` dir; with no project the INSTANCE catalog at
/// `<config_dir>/coding-agents/agents.json` is read (reads never write; the
/// no-project boot path initializes or refreshes that file).
/// A failure in the primary project is never retried against another project.
/// P5 extends this resolver to compose the local layer.
pub fn load_catalog_report_for_settings(settings: &AppSettings) -> CatalogReport {
    load_catalog_report_for_settings_with_config_dir(settings, crate::config::config_dir())
}

/// Testable twin of [`load_catalog_report_for_settings`] with the resolved
/// config dir injected, so the no-project and config-dir-none arms are
/// coverable without depending on the process-global instance location. A
/// verified managed PROJECT base additionally asks the seed manifest whether
/// the base publication is recorded; when it is not, the report carries
/// `publicationUntracked` while the verified base and local layer stay usable.
pub(crate) fn load_catalog_report_for_settings_with_config_dir(
    settings: &AppSettings,
    config_dir: Option<PathBuf>,
) -> CatalogReport {
    match primary_project_root(settings) {
        Some(root) => {
            let ac_dir = root.join(crate::config::ac_root::CANONICAL_AC_ROOT_DIR);
            let (mut report, verified_managed_base) = load_catalog_report_with_context(
                &ac_dir,
                CatalogSourceContext::Project,
                CatalogReadScope::Project,
            );
            report.primary_project_root = Some(root.to_string_lossy().to_string());
            if verified_managed_base {
                let untracked = match has_catalog_publication(&root) {
                    Ok(true) => false,
                    Ok(false) => true,
                    Err(error) => {
                        log::debug!(
                            "[coding-agents] seed-manifest bookkeeping query failed for {} \
                                ({error})",
                            root.display()
                        );
                        true
                    }
                };
                if untracked {
                    let manifest_path = ac_dir.join(SEED_MANIFEST_FILENAME);
                    report.warnings.push(catalog_diagnostic(
                        REPORT_CODE_PUBLICATION_UNTRACKED,
                        &manifest_path,
                        "the seed manifest does not record this managed catalog publication yet; \
                            reads remain usable from the verified base and local overrides and the \
                            next initialization records it",
                    ));
                }
            }
            report
        }
        None => match config_dir {
            // Deliberately the private context-aware builder, NOT the public
            // Direct wrapper: reads never seed or migrate the instance (the
            // no-project boot path initializes it), so its restart guidance
            // must say so.
            Some(dir) => {
                load_catalog_report_with_context(
                    &dir,
                    CatalogSourceContext::Instance,
                    CatalogReadScope::Instance,
                )
                .0
            }
            None => report_without_source(),
        },
    }
}
