//! Coordinated Reset - Clean - Close IPC command for room orchestrators.
//!
//! Enforces Root Agent, fail-closed protection, coordinator, workgroup, clocks-state, and
//! busy-member confirmation guards with zero pre-confirmation mutations, then persists
//! `start_fresh_at`, destroys the coordinator (and live cascading members), atomically stamps
//! `start_fresh_at` + `manually_closed_at`, and cleans `TASK.md` / `TASK-status.jsonl`.
//! Owns no state; delegates shared destroy/clock helpers to `super::destroy` and task
//! publication to `crate::commands::task`.

use super::destroy::{self, CoordinatorClosePlan, PreparedCoordinatorClose};
use crate::cli::task_ops::{self, TaskOp};
use crate::commands::task::publish_committed_task;
use crate::config::coordinator_clocks::{self, ClockEntry, CoordinatorClocksState};
use crate::config::root_agent::{is_root_agent_path, root_agent_path_requires_protection};
use crate::session::manager::SessionManager;
use crate::session::session::find_workgroup_task_path_for_cwd;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    uuid: Uuid,
    cwd: String,
    wg_root: PathBuf,
    clocks: CoordinatorClocksState,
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
    if still_exists && newly_fresh {
        let snapshot = {
            let mut guard = clocks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.clear_start_fresh(&plan.fqn);
            guard.snapshot()
        };
        if let Err(save_err) = save_clocks(&snapshot) {
            log::warn!("[reset-clean-close] rollback clocks save failed: {save_err}");
        }
    }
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

async fn execute_reset_clean_close_coordinator_with_hooks<R, F, H>(
    app: AppHandle<R>,
    id: String,
    confirmed: bool,
    mut save_clocks: F,
    after_clean_before_publish: H,
) -> Result<ResetCleanCloseOutcome, String>
where
    R: tauri::Runtime,
    F: FnMut(&HashMap<String, ClockEntry>) -> Result<(), String>,
    H: FnOnce(&Path),
{
    let target = preflight_reset_clean_close(&app, &id).await?;
    let plan =
        match destroy::prepare_coordinator_close_plan(&app, target.uuid, &target.cwd, confirmed)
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
    destroy_coordinator_or_rollback(
        &app,
        target.uuid,
        &plan,
        &target.clocks,
        newly_fresh,
        &mut save_clocks,
    )
    .await?;

    let clocks_warning = destroy::record_coordinator_manual_close_with_save(
        &app,
        &plan.fqn,
        &target.cwd,
        true,
        &mut save_clocks,
    );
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

/// Route `reset_clean_close_coordinator` to its handler; every other command goes to
/// `fallback` exactly once and keeps its result. The caller already observed the invoke.
pub(crate) fn dispatch<R, F>(invoke: tauri::ipc::Invoke<R>, fallback: &F) -> bool
where
    R: tauri::Runtime,
    F: Fn(tauri::ipc::Invoke<R>) -> bool,
{
    let handler: fn(tauri::ipc::Invoke<R>) -> bool =
        tauri::generate_handler![reset_clean_close_coordinator];
    match invoke.message.command() {
        "reset_clean_close_coordinator" => handler(invoke),
        _ => fallback(invoke),
    }
}

#[cfg(test)]
mod tests;
