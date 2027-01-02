//! Coordinated Reset - Clean - Close IPC commands for active and inactive room orchestrators.
//!
//! Enforces Root Agent, fail-closed protection, path/coordinator identity, workgroup,
//! clocks-state, and busy-member confirmation guards with zero pre-confirmation mutations, then
//! persists `start_fresh_at`, destroys the coordinator (when active) and live cascading members,
//! updates close markers (active path only), and cleans `TASK.md` / `TASK-status.jsonl`.
//! Owns no state; delegates shared destroy/clock helpers to `super::destroy` and task
//! validation/publication to `crate::commands::task`.

use super::destroy::{self, CoordinatorClosePlan, PreparedCoordinatorClose};
use crate::cli::task_ops::{self, TaskOp};
use crate::commands::task::{publish_committed_task, validate_project_wg_root};
use crate::config::ac_root::is_ac_root_name;
use crate::config::coordinator_clocks::{self, ClockEntry, CoordinatorClocksState};
use crate::config::root_agent::{is_root_agent_path, root_agent_path_requires_protection};
use crate::config::settings::SettingsState;
use crate::config::teams::{discover_teams_in_project_filtered, is_coordinator_for_cwd};
use crate::filesystem::projects::{canonical_project_path, project_path_is_dir};
use crate::path_utils::normalize_windows_verbatim_path;
use crate::pty::manager::PtyManager;
use crate::session::manager::SessionManager;
use crate::session::session::find_workgroup_task_path_for_cwd;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetCleanCloseOutcome {
    pub closed: bool,
    pub working_count: usize,
    pub task_cleaned: bool,
    pub task_error: Option<String>,
    pub clocks_warning: Option<String>,
}

struct PreflightTarget {
    uuid: Option<Uuid>,
    cwd: String,
    wg_root: PathBuf,
    clocks: CoordinatorClocksState,
}

struct RawReplicaParts {
    raw_cwd: String,
    raw_replica_leaf: String,
    raw_wg_root: PathBuf,
    raw_wg_leaf: String,
}

fn leaf_matches(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn utf8_file_name<'a>(path: &'a Path, label: &str) -> Result<&'a str, String> {
    path.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("Replica path has an invalid {label} directory name"))
}

fn validate_raw_path_syntax(replica_path: &str) -> Result<RawReplicaParts, String> {
    if replica_path.trim().is_empty() {
        return Err("Replica path must not be empty".to_string());
    }
    if replica_path.contains('\0') {
        return Err("Replica path contains an invalid NUL byte".to_string());
    }
    let normalized = normalize_windows_verbatim_path(replica_path);
    let trimmed = normalized.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err("Replica path must not be empty".to_string());
    }

    let raw_replica = Path::new(trimmed);
    if !raw_replica.is_absolute() {
        return Err("Replica path must be an absolute path".to_string());
    }
    let has_dot_segment = trimmed
        .split(['/', '\\'])
        .any(|seg| seg == "." || seg == "..")
        || raw_replica
            .components()
            .any(|component| matches!(component, Component::ParentDir));
    if has_dot_segment {
        return Err("Replica path must not contain '.' or '..' path segments".to_string());
    }

    if is_root_agent_path(trimmed) {
        return Err("Reset - Clean - Close is not supported for the Root Agent".to_string());
    }
    if root_agent_path_requires_protection(trimmed) {
        return Err(
            "Reset - Clean - Close refused: working directory requires Root Agent protection \
             or cannot be verified"
                .to_string(),
        );
    }

    let raw_replica_leaf = utf8_file_name(raw_replica, "replica")?;
    if !raw_replica_leaf.starts_with("__agent_") {
        return Err("Replica path must target a room agent replica directory".to_string());
    }
    let raw_wg_root = raw_replica
        .parent()
        .ok_or_else(|| "Replica path has no parent room directory".to_string())?;
    let raw_wg_leaf = utf8_file_name(raw_wg_root, "room")?;

    Ok(RawReplicaParts {
        raw_cwd: trimmed.to_string(),
        raw_replica_leaf: raw_replica_leaf.to_string(),
        raw_wg_root: raw_wg_root.to_path_buf(),
        raw_wg_leaf: raw_wg_leaf.to_string(),
    })
}

fn raw_project_dir_matches_configured(
    raw_project_dir: &Path,
    raw_proj_leaf: &str,
    project_paths: &[String],
) -> bool {
    let Some(raw_parent) = raw_project_dir.parent() else {
        return false;
    };
    let Ok(canon_raw_parent) = canonical_project_path(raw_parent) else {
        return false;
    };
    project_paths.iter().any(|base| {
        let normalized = normalize_windows_verbatim_path(base);
        let trimmed = normalized.trim_end_matches(['/', '\\']);
        if trimmed.is_empty() {
            return false;
        }
        let base_path = Path::new(trimmed);
        let direct_entry_match = base_path
            .parent()
            .and_then(|parent| canonical_project_path(parent).ok())
            .is_some_and(|canon_base_parent| canon_base_parent == canon_raw_parent)
            && base_path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|base_leaf| leaf_matches(base_leaf, raw_proj_leaf));
        let container_child_match = !raw_proj_leaf.starts_with('.')
            && canonical_project_path(base_path)
                .is_ok_and(|canon_base| canon_base == canon_raw_parent);
        direct_entry_match || container_child_match
    })
}

fn validate_raw_tail_identity(
    raw: &RawReplicaParts,
    canonical_replica: &Path,
    project_paths: &[String],
) -> Result<PathBuf, String> {
    let canonical_replica_leaf = utf8_file_name(canonical_replica, "canonical replica")?;
    if !canonical_replica_leaf.starts_with("__agent_")
        || !leaf_matches(&raw.raw_replica_leaf, canonical_replica_leaf)
    {
        return Err(
            "Replica path does not match canonical room agent replica identity".to_string(),
        );
    }

    let canonical_wg_root = canonical_replica
        .parent()
        .ok_or_else(|| "Canonical replica path has no parent room directory".to_string())?;
    let canonical_wg_leaf = utf8_file_name(canonical_wg_root, "canonical room")?;
    let raw_wg_canon = canonical_project_path(&raw.raw_wg_root)
        .map_err(|err| format!("Room path does not exist or is inaccessible: {err}"))?;
    if raw_wg_canon != canonical_wg_root || !leaf_matches(&raw.raw_wg_leaf, canonical_wg_leaf) {
        return Err("Room path does not match canonical room identity".to_string());
    }

    let raw_ac_root = raw
        .raw_wg_root
        .parent()
        .ok_or_else(|| "Room path has no parent .ac directory".to_string())?;
    let canonical_ac_root = canonical_wg_root
        .parent()
        .ok_or_else(|| "Canonical room path has no parent .ac directory".to_string())?;
    let raw_ac_leaf = utf8_file_name(raw_ac_root, ".ac workspace")?;
    if !is_ac_root_name(raw_ac_leaf) {
        return Err("Room path is not a direct child of an .ac workspace dir".to_string());
    }
    let raw_ac_canon = canonical_project_path(raw_ac_root)
        .map_err(|err| format!("Workspace .ac path does not exist or is inaccessible: {err}"))?;
    if raw_ac_canon != canonical_ac_root {
        return Err("Workspace .ac path does not match canonical workspace identity".to_string());
    }

    let raw_project_dir = raw_ac_root
        .parent()
        .ok_or_else(|| "Workspace .ac path has no parent project directory".to_string())?;
    let canonical_project_dir = canonical_ac_root
        .parent()
        .ok_or_else(|| "Canonical .ac path has no parent project directory".to_string())?;
    let raw_proj_leaf = utf8_file_name(raw_project_dir, "project")?;
    let canon_proj_leaf = utf8_file_name(canonical_project_dir, "canonical project")?;
    let raw_project_canon = canonical_project_path(raw_project_dir)
        .map_err(|err| format!("Project path does not exist or is inaccessible: {err}"))?;
    let project_identity_ok = raw_project_canon == canonical_project_dir
        && (leaf_matches(raw_proj_leaf, canon_proj_leaf)
            || raw_project_dir_matches_configured(raw_project_dir, raw_proj_leaf, project_paths));
    if !project_identity_ok {
        return Err("Project path does not match canonical project identity".to_string());
    }

    Ok(canonical_project_dir.to_path_buf())
}

fn validate_inactive_coordinator_replica(
    replica_path: &str,
    project_paths: &[String],
) -> Result<(String, PathBuf, PathBuf), String> {
    let raw = validate_raw_path_syntax(replica_path)?;
    let canonical_replica = canonical_project_path(Path::new(&raw.raw_cwd))
        .map_err(|err| format!("Replica path does not exist or is inaccessible: {err}"))?;
    if !project_path_is_dir(&canonical_replica) {
        return Err("Replica path is not a directory".to_string());
    }
    let canonical_project_dir =
        validate_raw_tail_identity(&raw, &canonical_replica, project_paths)?;
    let wg_root = validate_project_wg_root(&raw.raw_wg_root.to_string_lossy(), project_paths)?;

    let mut teams = Vec::new();
    discover_teams_in_project_filtered(&canonical_project_dir, &mut teams, |_| true);
    let canonical_replica_str =
        normalize_windows_verbatim_path(&canonical_replica.to_string_lossy());
    if !is_coordinator_for_cwd(&canonical_replica_str, &teams) {
        return Err("Reset - Clean - Close requires a room orchestrator replica".to_string());
    }

    Ok((raw.raw_cwd, wg_root, canonical_replica))
}

async fn preflight_reset_clean_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: &str,
) -> Result<PreflightTarget, String> {
    let uuid = Uuid::parse_str(id).map_err(|e| e.to_string())?;
    let session_mgr = app
        .try_state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .ok_or_else(|| "Session manager is unavailable".to_string())?;
    let (is_coordinator, is_root_agent, cwd) = {
        let mgr = session_mgr.read().await;
        let session = mgr
            .get_session(uuid)
            .await
            .ok_or_else(|| "Session not found".to_string())?;
        (
            session.is_coordinator,
            session.is_root_agent,
            session.working_directory.clone(),
        )
    };

    if is_root_agent || is_root_agent_path(&cwd) {
        return Err("Reset - Clean - Close is not supported for the Root Agent".to_string());
    }
    if root_agent_path_requires_protection(&cwd) {
        return Err(
            "Reset - Clean - Close refused: working directory requires Root Agent protection \
             or cannot be verified"
                .to_string(),
        );
    }
    if !is_coordinator {
        return Err("Reset - Clean - Close requires an orchestrator session".to_string());
    }
    let task_path = find_workgroup_task_path_for_cwd(&cwd).ok_or_else(|| {
        "Session is not under a `room-*` or legacy `wg-*` Room directory".to_string()
    })?;
    let wg_root = task_path
        .parent()
        .ok_or_else(|| {
            "Session is not under a `room-*` or legacy `wg-*` Room directory".to_string()
        })?
        .to_path_buf();
    let clocks = app
        .try_state::<CoordinatorClocksState>()
        .ok_or_else(|| "Coordinator clocks state is unavailable".to_string())?
        .inner()
        .clone();

    Ok(PreflightTarget {
        uuid: Some(uuid),
        cwd,
        wg_root,
        clocks,
    })
}

async fn preflight_reset_clean_close_at<R: tauri::Runtime>(
    app: &AppHandle<R>,
    replica_path: &str,
) -> Result<PreflightTarget, String> {
    let session_mgr = app
        .try_state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .ok_or_else(|| "Session manager is unavailable".to_string())?;
    let _pty_mgr = app
        .try_state::<Arc<Mutex<PtyManager>>>()
        .ok_or_else(|| "PTY manager is unavailable".to_string())?;
    let settings = app
        .try_state::<SettingsState>()
        .ok_or_else(|| "Settings state is unavailable".to_string())?;
    let clocks = app
        .try_state::<CoordinatorClocksState>()
        .ok_or_else(|| "Coordinator clocks state is unavailable".to_string())?
        .inner()
        .clone();

    let project_paths = {
        settings
            .current_read()
            .await
            .map_err(|err| err.to_string())?
            .project_paths
            .clone()
    };

    let (raw_cwd, wg_root, canonical_replica) =
        validate_inactive_coordinator_replica(replica_path, &project_paths)?;

    let sessions = { session_mgr.read().await.list_sessions().await };
    let matches: Vec<_> = sessions
        .into_iter()
        .filter(|session| {
            canonical_project_path(Path::new(&session.working_directory))
                .ok()
                .as_deref()
                == Some(canonical_replica.as_path())
        })
        .collect();

    if matches.iter().any(|session| session.is_root_agent) {
        return Err("Reset - Clean - Close is not supported for the Root Agent".to_string());
    }
    if matches.iter().any(|session| !session.is_coordinator) {
        return Err("Reset - Clean - Close requires an orchestrator session".to_string());
    }
    if matches.len() > 1 {
        return Err(
            "Reset - Clean - Close refused: multiple sessions occupy this orchestrator replica"
                .to_string(),
        );
    }

    let (uuid, cwd) = match matches.into_iter().next() {
        Some(session) => {
            let coord_uuid = Uuid::parse_str(&session.id)
                .map_err(|err| format!("Invalid session id for live coordinator: {err}"))?;
            (Some(coord_uuid), session.working_directory)
        }
        None => (None, raw_cwd),
    };

    Ok(PreflightTarget {
        uuid,
        cwd,
        wg_root,
        clocks,
    })
}

fn stamp_start_fresh_pre_destroy<F>(
    clocks: &CoordinatorClocksState,
    fqn: &str,
    save_clocks: &mut F,
) -> Result<bool, String>
where
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    let (newly_fresh, snapshot) = {
        let mut guard = clocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let newly_fresh = guard.mark_start_fresh(fqn, chrono::Utc::now());
        let snapshot = guard.snapshot();
        (newly_fresh, snapshot)
    };
    if let Err(err) = save_clocks(&snapshot) {
        if newly_fresh {
            clocks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear_start_fresh(fqn);
        }
        return Err(format!("Failed to persist fresh-start marker: {err}"));
    }
    Ok(newly_fresh)
}

fn rollback_start_fresh_if_new<F>(
    clocks: &CoordinatorClocksState,
    fqn: &str,
    newly_fresh: bool,
    save_clocks: &mut F,
) where
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    if !newly_fresh {
        return;
    }
    let snapshot = {
        let mut guard = clocks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clear_start_fresh(fqn);
        guard.snapshot()
    };
    if let Err(save_err) = save_clocks(&snapshot) {
        log::warn!("[reset-clean-close] rollback clocks save failed: {save_err}");
    }
}

async fn destroy_coordinator_or_rollback<R, F>(
    app: &AppHandle<R>,
    uuid: Uuid,
    plan: &CoordinatorClosePlan,
    clocks: &CoordinatorClocksState,
    newly_fresh: bool,
    save_clocks: &mut F,
) -> Result<(), String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    let retained_err =
        "Failed to close session: coordinator session was retained instead of destroyed";
    let destroy_result =
        destroy::execute_manual_coordinator_destroy(app, uuid, plan.live_ids.clone(), plan.cascade)
            .await
            .and_then(|outcome| {
                if outcome.destroyed_ids.contains(&uuid) {
                    Ok(())
                } else {
                    Err(retained_err.to_string())
                }
            });

    let Err(err) = destroy_result else {
        return Ok(());
    };

    let session_mgr = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
    let still_exists = {
        let mgr = session_mgr.read().await;
        mgr.get_session(uuid).await.is_some()
    };
    if still_exists {
        rollback_start_fresh_if_new(clocks, &plan.fqn, newly_fresh, save_clocks);
    }
    Err(err)
}

async fn destroy_cascade_members_or_rollback<R, F>(
    app: &AppHandle<R>,
    plan: &CoordinatorClosePlan,
    clocks: &CoordinatorClocksState,
    newly_fresh: bool,
    save_clocks: &mut F,
) -> Result<(), String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    let destroy_result = destroy::execute_manual_members_destroy(app, plan.live_ids.clone())
        .await
        .and_then(|outcome| {
            if outcome.destroyed_ids.is_empty() && !outcome.failed.is_empty() {
                let reasons: Vec<String> = outcome
                    .failed
                    .iter()
                    .map(|(id, error)| format!("{}: {error}", &id.to_string()[..8]))
                    .collect();
                Err(format!(
                    "Failed to close live team members: {}",
                    reasons.join("; ")
                ))
            } else {
                Ok(())
            }
        });

    let Err(err) = destroy_result else {
        return Ok(());
    };

    rollback_start_fresh_if_new(clocks, &plan.fqn, newly_fresh, save_clocks);
    Err(err)
}

async fn clean_and_publish_task_with_hook<R, H>(
    app: &AppHandle<R>,
    wg_root: PathBuf,
    after_clean_before_publish: H,
) -> (bool, Option<String>)
where
    R: tauri::Runtime,
    H: FnOnce(&Path),
{
    let wg_root_clean = wg_root.clone();
    let clean_result =
        tokio::task::spawn_blocking(move || task_ops::perform(&wg_root_clean, TaskOp::Clean)).await;
    match clean_result {
        Ok(Ok(_outcome)) => {
            after_clean_before_publish(&wg_root);
            match publish_committed_task(app, wg_root).await {
                Ok(_) => (true, None),
                Err(err) => (true, Some(err.into_message())),
            }
        }
        Ok(Err(err)) => (false, Some(err.to_string())),
        Err(err) => (false, Some(format!("Task clean worker failed: {err}"))),
    }
}

async fn execute_reset_clean_close_target_with_hooks<R, F, H>(
    app: AppHandle<R>,
    target: PreflightTarget,
    confirmed: bool,
    mut save_clocks: F,
    after_clean_before_publish: H,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    H: FnOnce(&Path),
{
    let plan = match destroy::prepare_coordinator_close_plan_for_target(
        &app,
        target.uuid,
        &target.cwd,
        confirmed,
    )
    .await?
    {
        PreparedCoordinatorClose::NeedsConfirmation(working_count) => {
            return Ok(ResetCleanCloseOutcome {
                closed: false,
                working_count,
                task_cleaned: false,
                task_error: None,
                clocks_warning: None,
            });
        }
        PreparedCoordinatorClose::Ready(plan) => plan,
    };

    let newly_fresh = stamp_start_fresh_pre_destroy(&target.clocks, &plan.fqn, &mut save_clocks)?;
    let clocks_warning = match target.uuid {
        Some(uuid) => {
            destroy_coordinator_or_rollback(
                &app,
                uuid,
                &plan,
                &target.clocks,
                newly_fresh,
                &mut save_clocks,
            )
            .await?;
            destroy::record_coordinator_manual_close_with_save(
                &app,
                &plan.fqn,
                &target.cwd,
                true,
                &mut save_clocks,
            )
        }
        None => {
            if plan.cascade && !plan.live_ids.is_empty() {
                destroy_cascade_members_or_rollback(
                    &app,
                    &plan,
                    &target.clocks,
                    newly_fresh,
                    &mut save_clocks,
                )
                .await?;
            }
            None
        }
    };

    let (task_cleaned, task_error) =
        clean_and_publish_task_with_hook(&app, target.wg_root, after_clean_before_publish).await;

    Ok(ResetCleanCloseOutcome {
        closed: true,
        working_count: 0,
        task_cleaned,
        task_error,
        clocks_warning,
    })
}

async fn execute_reset_clean_close_coordinator_with_hooks<R, F, H>(
    app: AppHandle<R>,
    id: String,
    confirmed: bool,
    save_clocks: F,
    after_clean_before_publish: H,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    H: FnOnce(&Path),
{
    let target = preflight_reset_clean_close(&app, &id).await?;
    execute_reset_clean_close_target_with_hooks(
        app,
        target,
        confirmed,
        save_clocks,
        after_clean_before_publish,
    )
    .await
}

async fn execute_reset_clean_close_coordinator_at_with_hooks<R, F, H>(
    app: AppHandle<R>,
    replica_path: String,
    confirmed: bool,
    save_clocks: F,
    after_clean_before_publish: H,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    H: FnOnce(&Path),
{
    let target = preflight_reset_clean_close_at(&app, &replica_path).await?;
    execute_reset_clean_close_target_with_hooks(
        app,
        target,
        confirmed,
        save_clocks,
        after_clean_before_publish,
    )
    .await
}

pub(crate) async fn execute_reset_clean_close_coordinator_with_save<R, F>(
    app: AppHandle<R>,
    id: String,
    confirmed: bool,
    save_clocks: F,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    execute_reset_clean_close_coordinator_with_hooks(app, id, confirmed, save_clocks, |_| {}).await
}

pub(crate) async fn execute_reset_clean_close_coordinator_at_with_save<R, F>(
    app: AppHandle<R>,
    replica_path: String,
    confirmed: bool,
    save_clocks: F,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
{
    execute_reset_clean_close_coordinator_at_with_hooks(
        app,
        replica_path,
        confirmed,
        save_clocks,
        |_| {},
    )
    .await
}

#[tauri::command]
pub(crate) async fn reset_clean_close_coordinator<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    confirmed: bool,
) -> Result<ResetCleanCloseOutcome, String> {
    execute_reset_clean_close_coordinator_with_save(
        app,
        id,
        confirmed,
        coordinator_clocks::save_map,
    )
    .await
}

#[tauri::command]
pub(crate) async fn reset_clean_close_coordinator_at<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    replica_path: String,
    confirmed: bool,
) -> Result<ResetCleanCloseOutcome, String> {
    execute_reset_clean_close_coordinator_at_with_save(
        app,
        replica_path,
        confirmed,
        coordinator_clocks::save_map,
    )
    .await
}

/// Route `reset_clean_close_coordinator` and `reset_clean_close_coordinator_at` to their
/// handlers; every other command goes to `fallback` exactly once and keeps its result. The
/// caller already observed the invoke.
pub(crate) fn dispatch<R, F>(invoke: tauri::ipc::Invoke<R>, fallback: &F) -> bool
where
    R: tauri::Runtime,
    F: Fn(tauri::ipc::Invoke<R>) -> bool,
{
    let handler: fn(tauri::ipc::Invoke<R>) -> bool = tauri::generate_handler![
        reset_clean_close_coordinator,
        reset_clean_close_coordinator_at
    ];
    match invoke.message.command() {
        "reset_clean_close_coordinator" | "reset_clean_close_coordinator_at" => handler(invoke),
        _ => fallback(invoke),
    }
}

#[cfg(test)]
mod tests;
