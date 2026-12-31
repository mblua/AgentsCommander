//! Tauri commands that open, create and remove projects in the settings project list.
//!
//! Every change runs as one project-paths settings transaction on a blocking thread, then
//! broadcasts `project_archive_changed` when the archived list moved. New registrations seed
//! the coding-agent catalog; `new_project` rolls back settings if the prepared root changed.
//! Also implements `ArchiveGateHost` for `AppHandle`. Path rules live in `config::projects`;
//! archiving itself lives in `project_archive`.

use crate::config::settings::instance::{
    instance_settings_target, SettingsFileTarget, SettingsProjectTransaction,
};
use crate::config::settings::{AppSettings, SettingsState};
use std::path::Path;
use tauri::{Manager, State};

// ── Shared open/new project commands ──────────────────────────────

// Compare both sets while the transaction still owns the selected identities.
macro_rules! active_changed {
    ($before:expr, $after:expr) => {{
        let before = $before.active_pairs();
        let after = $after.active_pairs();
        [(before, after), (after, before)]
            .into_iter()
            .any(|(left, right)| {
                left.iter().any(|a| {
                    a.selected.is_some()
                        && a.issue.is_none()
                        && !right.iter().any(|b| {
                            b.selected.is_some()
                                && b.issue.is_none()
                                && ((a.selected_canonical_raw.is_some()
                                    && a.selected_canonical_raw == b.selected_canonical_raw)
                                    || (a.selected_identity.is_some()
                                        && a.selected_identity == b.selected_identity))
                        })
                })
            })
    }};
}

fn registry_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    crate::web::event_broadcast::broadcast_all_r(
        app,
        "project_registry_changed",
        &serde_json::json!({}),
    );
}

pub(crate) async fn mutate_project_paths_with_settings_path<T: Send + 'static>(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
    mutate: impl FnOnce(&mut AppSettings) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    mutate_with_change(settings, target, mutate)
        .await
        .map(|(result, _)| result)
}

async fn mutate_with_change<T: Send + 'static>(
    settings: &SettingsState,
    target: Option<SettingsFileTarget>,
    mutate: impl FnOnce(&mut AppSettings) -> Result<T, String> + Send + 'static,
) -> Result<(T, bool), String> {
    let target = target
        .or_else(instance_settings_target)
        .ok_or("Could not determine settings directory")?;
    let settings = std::sync::Arc::clone(settings);
    crate::config::seed_manifest::run_blocking_owned(move || {
        let mut current = settings.blocking_write();
        let mut transaction = target.begin_project_paths(&current)?;
        let mut candidate = transaction.fresh_settings().clone();
        transaction.refresh_raw_projects(&mut candidate)?;
        let selected = candidate.project_path_state.clone();
        if crate::config::settings::project_state_has_structural(&candidate) {
            return Err("project-paths.json has malformed project metadata".to_string());
        }
        let result = mutate(&mut candidate)?;
        crate::config::settings::resync_project_state_from_runtime(&mut candidate);
        match transaction.commit_project_groups(&candidate, true, true) {
            Ok(written) => {
                let changed = active_changed!(selected, written.project_path_state);
                *current = written;
                Ok((result, changed))
            }
            Err(error) => {
                *current = transaction.fresh_settings().clone();
                Err(error)
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ArchiveChangeReason {
    Archive,
    Unarchive,
    AutoUnarchive,
    Open,
    Remove,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectArchiveChanged {
    pub path: String,
    pub folder_name: String,
    pub archived: bool,
    pub reason: ArchiveChangeReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
}

pub(crate) fn project_folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(path)
        .to_string()
}

pub(crate) fn broadcast_project_archive_changed<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: &str,
    archived: bool,
    reason: ArchiveChangeReason,
    session_name: Option<&str>,
) {
    let payload = serde_json::json!(ProjectArchiveChanged {
        path: path.to_string(),
        folder_name: project_folder_name(path),
        archived,
        reason,
        session_name: session_name.map(std::string::ToString::to_string),
    });
    crate::web::event_broadcast::broadcast_all_r(app, "project_archive_changed", &payload);
}

impl<R: tauri::Runtime> crate::config::archive_gate::ArchiveGateHost for tauri::AppHandle<R> {
    fn archive_settings(&self) -> SettingsState {
        std::sync::Arc::clone(self.state::<SettingsState>().inner())
    }

    fn auto_unarchived(&self, path: &str, session_label: &str) {
        broadcast_project_archive_changed(
            self,
            path,
            false,
            ArchiveChangeReason::AutoUnarchive,
            Some(session_label),
        );
    }
}

/// Validate an existing AC project at `path` and register it in
/// `settings.project_paths`.
pub(crate) async fn open_project_inner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    open_project_inner_with_event_and_settings_path(app, settings, path, None).await
}

pub(crate) async fn open_project_inner_with_event_and_settings_path<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    let ((result, archived_changed), changed) = open_with_change(settings, path, target).await?;
    if archived_changed {
        broadcast_project_archive_changed(
            app,
            &result.path,
            false,
            ArchiveChangeReason::Open,
            None,
        );
    } else if changed {
        registry_changed(app);
    }
    // A first open of an unseeded project seeds the catalog + masters
    // immediately (no restart needed). The gate acquire (kernel lock, up to
    // DEFAULT_LOCK_TIMEOUT 10s polling) must run on a blocking thread, never on
    // the async executor, hence run_blocking_owned. Fail-soft: any error is
    // logged and the boot loop covers the project at the next boot.
    if result.registered {
        let path = result.path.clone();
        if let Err(error) = crate::config::seed_manifest::run_blocking_owned(move || {
            crate::config::coding_agents_catalog::ensure_seeded_for_project(Path::new(&path));
        })
        .await
        {
            log::warn!("[ac-discovery] catalog seed after open-project failed: {error}");
        }
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) async fn open_project_inner_with_settings_path(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<(crate::config::projects::ProjectRegistration, bool), String> {
    open_with_change(settings, path, target)
        .await
        .map(|(result, _)| result)
}

async fn open_with_change(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<((crate::config::projects::ProjectRegistration, bool), bool), String> {
    let mutation_path = path.to_string();
    mutate_with_change(settings, target, move |s| {
        let path = mutation_path.as_str();
        let before = s.archived_project_paths.clone();
        let result = crate::config::projects::register_existing_project(s, path)
            .map_err(|e| e.to_string())?;
        Ok((result, before != s.archived_project_paths))
    })
    .await
}

#[tauri::command]
pub async fn open_project(
    app: tauri::AppHandle,
    settings: State<'_, SettingsState>,
    path: String,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    open_project_inner(&app, settings.inner(), &path).await
}

/// Ensure an AC project at `path` (creating `.ac/` if missing) and
/// register it in `settings.project_paths`. Mirrors the `ActionBar` "New
/// Project" flow at `src/sidebar/components/ActionBar.tsx:58-71`.
#[tauri::command]
pub async fn new_project(
    app: tauri::AppHandle,
    settings: State<'_, SettingsState>,
    path: String,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    new_project_inner(&app, settings.inner(), &path).await
}

pub(crate) async fn new_project_inner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    new_project_inner_with_event_and_settings_path(app, settings, path, None).await
}

pub(crate) async fn new_project_inner_with_event_and_settings_path<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<crate::config::projects::ProjectRegistration, String> {
    let ((result, archived_changed), changed) = new_with_change(
        settings,
        path,
        target,
        NewProjectTransactionHooks::default(),
    )
    .await?;
    if archived_changed {
        broadcast_project_archive_changed(
            app,
            &result.path,
            false,
            ArchiveChangeReason::Open,
            None,
        );
    } else if changed {
        registry_changed(app);
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) async fn new_project_inner_with_settings_path(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<(crate::config::projects::ProjectRegistration, bool), String> {
    new_project_inner_with_settings_path_and_hooks(
        settings,
        path,
        target,
        NewProjectTransactionHooks::default(),
    )
    .await
}

#[cfg(test)]
pub(crate) type NewProjectFinalRevalidationHook = std::sync::Arc<dyn Fn(&Path) + Send + Sync>;

#[derive(Clone, Default)]
pub(crate) struct NewProjectTransactionHooks {
    #[cfg(test)]
    pub(crate) fail_settings_save: bool,
    #[cfg(test)]
    pub(crate) before_final_revalidation: Option<NewProjectFinalRevalidationHook>,
}

impl NewProjectTransactionHooks {
    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "self contiene inyección de fallo en compilación de pruebas; preservar hook y \
                contrato de transacción."
        )
    )]
    pub(crate) fn save_settings(
        &self,
        settings: &crate::config::settings::AppSettings,
        transaction: &mut SettingsProjectTransaction,
    ) -> Result<crate::config::settings::AppSettings, String> {
        #[cfg(test)]
        if self.fail_settings_save {
            return Err("injected new-project settings save failure".to_string());
        }
        transaction.commit_project_groups(settings, true, true)
    }

    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "self contiene hook en compilación de pruebas; conservar orden y revalidación \
                final."
        )
    )]
    pub(crate) fn before_final_revalidation(&self, ac_root: &Path) {
        #[cfg(test)]
        if let Some(hook) = &self.before_final_revalidation {
            hook(ac_root);
        }
        #[cfg(not(test))]
        let _ = ac_root;
    }
}

#[cfg(test)]
pub(crate) async fn new_project_inner_with_settings_path_and_hooks(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
    hooks: NewProjectTransactionHooks,
) -> Result<(crate::config::projects::ProjectRegistration, bool), String> {
    new_with_change(settings, path, target, hooks)
        .await
        .map(|(result, _)| result)
}

async fn new_with_change(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
    hooks: NewProjectTransactionHooks,
) -> Result<((crate::config::projects::ProjectRegistration, bool), bool), String> {
    let path = path.to_string();
    let settings = std::sync::Arc::clone(settings);
    crate::config::seed_manifest::run_blocking_owned(move || {
        crate::config::projects::check_new_project_name(&settings.blocking_read(), &path)
            .map_err(|error| error.to_string())?;
        let prepared = crate::config::projects::prepare_new_project(&path, &settings)
            .map_err(|error| error.to_string())?;
        let mut current = settings.blocking_write();
        let target = target
            .or_else(instance_settings_target)
            .ok_or("Could not determine settings directory")?;
        let mut transaction = target.begin_project_paths(&current)?;
        let checkpoint = transaction.checkpoint()?;
        let mut candidate = transaction.fresh_settings().clone();
        transaction.refresh_raw_projects(&mut candidate)?;
        let selected = candidate.project_path_state.clone();
        if crate::config::settings::project_state_has_structural(&candidate) {
            return Err("project-paths.json has malformed project metadata".to_string());
        }
        let before_archived = candidate.archived_project_paths.clone();
        let result =
            crate::config::projects::commit_prepared_new_project(&mut candidate, &prepared)
                .map_err(|error| error.to_string())?;
        crate::config::settings::resync_project_state_from_runtime(&mut candidate);
        prepared.revalidate().map_err(|error| error.to_string())?;
        let written = match hooks.save_settings(&candidate, &mut transaction) {
            Ok(written) => written,
            Err(error) => {
                *current = transaction.fresh_settings().clone();
                return Err(error);
            }
        };
        hooks.before_final_revalidation(prepared.ac_root());
        if let Err(error) = prepared.revalidate() {
            return Err(match transaction.restore_checkpoint(&checkpoint) {
                Ok(written) => {
                    *current = written;
                    error.to_string()
                }
                Err(rollback_error) => {
                    *current = transaction.fresh_settings().clone();
                    current.project_paths_persistence_error = Some(rollback_error.clone());
                    format!(
                        "{error}; failed to roll back project registration settings: \
                        {rollback_error}"
                    )
                }
            });
        }
        let changed = active_changed!(selected, written.project_path_state);
        *current = written;
        drop(transaction);
        let archived_changed = before_archived != current.archived_project_paths;
        drop(current);
        // Capture the project root BEFORE release (`abs` is private;
        // `ac_root()` returns the `.ac` dir).
        let project_root = prepared.ac_root().parent().map(Path::to_path_buf);
        prepared.release();
        // A fresh registration seeds the catalog + masters immediately
        // (no restart needed). INSIDE this blocking closure, so the gate acquire
        // runs on the blocking thread. Fail-soft: any error is logged and the
        // boot loop covers the project at the next boot.
        if let Some(root) = project_root {
            crate::config::coding_agents_catalog::ensure_seeded_for_project(&root);
        }
        Ok(((result, archived_changed), changed))
    })
    .await
    .map_err(|error| format!("new project blocking transaction failed: {error}"))?
}

/// Targeted project removal. `project_paths` is disk-authoritative
/// under Design S, so a removal cannot ride a whole-object settings save (the
/// default `save_settings` preserves the on-disk list and would ignore the
/// removal, and without a baseline the backend cannot tell a removal from a stale
/// passthrough). So removal is its own command: reconcile the list from disk
/// (G2: abort on a non-NotFound read error), drop the one entry whose
/// `normalize_for_compare` key matches `path`, re-derive the head, and write the
/// deliberate list verbatim. Removing against the FRESH disk list means a
/// CLI-appended entry the sidebar never showed is preserved, not dropped.
pub(crate) async fn remove_project_inner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
) -> Result<(), String> {
    remove_with_event(app, settings, path, None).await
}

pub(super) async fn remove_with_event<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<(), String> {
    let (archived_changed, changed) = remove_with_change(settings, path, target).await?;
    if archived_changed {
        broadcast_project_archive_changed(app, path, false, ArchiveChangeReason::Remove, None);
    } else if changed {
        registry_changed(app);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn remove_project_inner_with_settings_path(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<bool, String> {
    remove_with_change(settings, path, target)
        .await
        .map(|(result, _)| result)
}

async fn remove_with_change(
    settings: &SettingsState,
    path: &str,
    target: Option<SettingsFileTarget>,
) -> Result<(bool, bool), String> {
    let mutation_path = path.to_string();
    mutate_with_change(settings, target, move |s| {
        let path = mutation_path.as_str();
        let before = s.archived_project_paths.clone();
        crate::config::projects::remove_project_path(s, path);
        Ok(before != s.archived_project_paths)
    })
    .await
}

#[tauri::command]
pub async fn remove_project(
    app: tauri::AppHandle,
    settings: State<'_, SettingsState>,
    path: String,
) -> Result<(), String> {
    remove_project_inner(&app, settings.inner(), &path).await
}
