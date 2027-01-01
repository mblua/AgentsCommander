//! Web command dispatch for PTY sessions: list, create, restart, root-agent wake, destroy,
//! switch and rename sessions, set the last prompt, resize, read size/context/snapshots,
//! drain warnings, temp rooms, telegram bridges, and `subscribe_session`.
//! Works through the `PtyManager` in `WsState` and broadcasts changes to web clients.

use super::args::{require_str, str_or, str_vec_or, terminal_dimension};
use super::operations::{WebRootAgentCreate, WebSessionCreate, WebSessionRestart};
use super::state::WsState;
use crate::web::event_broadcast::broadcast_all;
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) async fn dispatch_session_command(
    state: &WsState,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    match cmd {
        "list_sessions" => Some(list_sessions_command(state).await),
        "get_active_session" => Some(get_active_session_command(state).await),
        "drain_session_warnings" => Some(drain_session_warnings_command(state, args)),
        "create_session" => Some(create_session_command(state, args).await),
        "destroy_session" => Some(destroy_session_command(state, args).await),
        "switch_session" => Some(switch_session_command(state, args).await),
        "rename_session" => Some(rename_session_command(state, args).await),
        "set_last_prompt" => Some(set_last_prompt_command(state, args).await),
        "pty_resize" => Some(pty_resize_command(state, args)),
        "subscribe_session" => Some(subscribe_session_command(state, args)),
        "get_pty_size" => Some(get_pty_size_command(state, args)),
        _ => dispatch_mobile_session_command(state, cmd, args).await,
    }
}

async fn dispatch_mobile_session_command(
    state: &WsState,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    match cmd {
        "list_temp_rooms" => Some(state.operations.list_temp_rooms().await),
        "telegram_list_bridges" => Some(state.operations.telegram_list_bridges().await),
        "get_session_context" => Some(get_session_context_command(state, args)),
        "get_screen_snapshot" => Some(get_screen_snapshot_command(state, args)),
        "get_replay_snapshot" => Some(get_replay_snapshot_command(state, args)),
        "restart_session" => Some(restart_session_command(state, args).await),
        "create_root_agent_session" => Some(create_root_agent_session_command(state, args).await),
        _ => None,
    }
}

/// Lock the PTY manager, recovering a poisoned lock.
fn lock_pty_mgr(state: &WsState) -> std::sync::MutexGuard<'_, crate::pty::manager::PtyManager> {
    state
        .pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn optional_str(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(other) => Err(format!("Invalid field {key}: expected string, got {other}")),
    }
}

fn optional_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(other) => Err(format!(
            "Invalid field {key}: expected boolean, got {other}"
        )),
    }
}

fn optional_git_repos(args: &Value) -> Result<Vec<crate::session::session::SessionRepo>, String> {
    match args.get("gitRepos") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid field gitRepos: {e}")),
    }
}

async fn list_sessions_command(state: &WsState) -> Result<Value, String> {
    let mgr = state.session_mgr.read().await;
    let sessions = mgr.list_sessions().await;
    serde_json::to_value(sessions).map_err(|e| e.to_string())
}

async fn get_active_session_command(state: &WsState) -> Result<Value, String> {
    let selection = state.operations.selection().snapshot().await?;
    serde_json::to_value(selection).map_err(|error| error.to_string())
}

fn drain_session_warnings_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = args.get("sessionId").and_then(|v| v.as_str());
    let drained = {
        let warnings = state.operations.warnings();
        let mut buffer = warnings
            .lock()
            .map_err(|err| format!("session warning buffer lock poisoned: {err}"))?;
        buffer.drain(session_id)
    };
    serde_json::to_value(drained).map_err(|e| e.to_string())
}

async fn destroy_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "id")?;
    let uuid = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    state.operations.destroy_session(uuid).await?;
    Ok(json!(null))
}

async fn switch_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "id")?;
    let uuid = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    state
        .operations
        .selection()
        .transition(crate::session::selection::SelectionRequest::user_switch(
            uuid,
        ))
        .await?;
    Ok(json!(null))
}

async fn rename_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "id")?;
    let name = require_str(args, "name")?;
    let uuid = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let mgr = state.session_mgr.read().await;
    mgr.rename_session(uuid, name.clone())
        .await
        .map_err(|e| e.to_string())?;
    broadcast_all(
        state.desktop_events.as_ref(),
        &state.broadcaster,
        "session_renamed",
        &json!({ "id": id, "name": name }),
    );
    Ok(json!(null))
}

async fn set_last_prompt_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "id")?;
    let text = require_str(args, "text")?;
    let uuid = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let mgr = state.session_mgr.read().await;
    mgr.set_last_prompt(uuid, text.clone()).await;
    broadcast_all(
        state.desktop_events.as_ref(),
        &state.broadcaster,
        "last_prompt",
        &json!({ "sessionId": id, "text": text }),
    );
    Ok(json!(null))
}

fn pty_resize_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let cols = terminal_dimension(args, "cols", 120)?;
    let rows = terminal_dimension(args, "rows", 30)?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    lock_pty_mgr(state)
        .resize(uuid, cols, rows)
        .map_err(|e| e.to_string())?;
    Ok(json!(null))
}

fn get_pty_size_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    let size = lock_pty_mgr(state).get_pty_size(uuid);
    match size {
        Some((rows, cols)) => Ok(json!({ "rows": rows, "cols": cols })),
        None => Err(format!("Session not found: {session_id}")),
    }
}

fn get_session_context_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    let percent = state.operations.get_session_context(uuid)?;
    Ok(json!(percent))
}

fn snapshot_to_json(
    session_id: String,
    snapshot: Option<crate::pty::manager::PtyScreenSnapshot>,
) -> Value {
    match snapshot {
        Some(snapshot) => json!({
            "sessionId": session_id,
            "data": snapshot.data,
            "rows": snapshot.rows,
            "cols": snapshot.cols,
            "sequence": snapshot.sequence,
        }),
        None => json!(null),
    }
}

fn get_screen_snapshot_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    let snapshot = lock_pty_mgr(state).get_screen_snapshot(uuid);
    Ok(snapshot_to_json(session_id, snapshot))
}

fn get_replay_snapshot_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    let route = { lock_pty_mgr(state).terminal_output_route(uuid).ok() };
    let snapshot = route.and_then(|route| route.get_replay_snapshot());
    Ok(snapshot_to_json(session_id, snapshot))
}

fn subscribe_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;

    let pty_mgr = lock_pty_mgr(state);
    let snapshot = pty_mgr.get_screen_snapshot(uuid);
    let size = snapshot
        .as_ref()
        .map(|snapshot| (snapshot.rows, snapshot.cols))
        .or_else(|| pty_mgr.get_pty_size(uuid));
    drop(pty_mgr);

    if let Some(snapshot) = snapshot {
        state
            .broadcaster
            .broadcast_pty_output(&session_id, &snapshot.data);
    }

    match size {
        Some((rows, cols)) => Ok(json!({ "rows": rows, "cols": cols })),
        None => Ok(json!(null)),
    }
}

async fn restart_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "id")?;
    let uuid = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let agent_id = optional_str(args, "agentId")?;
    let requested_profile = optional_str(args, "requestedProfile")?;
    let skip_auto_resume = optional_bool(args, "skipAutoResume")?;
    let activate_after = optional_bool(args, "activateAfter")?.unwrap_or(true);
    let info = state
        .operations
        .restart_session(
            &state.session_mgr,
            &state.pty_mgr,
            &state.settings,
            WebSessionRestart {
                uuid,
                agent_id,
                requested_profile,
                skip_auto_resume,
                activate_after,
            },
        )
        .await?;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

async fn create_root_agent_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let agent_id = optional_str(args, "agentId")?;
    let requested_profile = optional_str(args, "requestedProfile")?;
    let activate_after = optional_bool(args, "activateAfter")?.unwrap_or(true);
    let info = state
        .operations
        .create_root_agent_session(
            &state.session_mgr,
            &state.pty_mgr,
            &state.settings,
            WebRootAgentCreate {
                agent_id,
                requested_profile,
                activate_after,
            },
        )
        .await?;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

async fn create_session_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let session_name = optional_str(args, "sessionName")?;
    let agent_id = optional_str(args, "agentId")?;
    let requested_profile = optional_str(args, "requestedProfile")?;
    let git_repos = optional_git_repos(args)?;
    let skip_auto_resume = optional_bool(args, "skipAutoResume")?.unwrap_or(true);
    let selection_intent = if optional_bool(args, "activateAfter")? == Some(false) {
        crate::commands::session::CreateSelectionIntent::Suppress
    } else {
        crate::commands::session::CreateSelectionIntent::User
    };
    let operations = state.operations.as_ref();
    let cfg = state.settings.read().await;
    let cwd = str_or(
        args,
        "cwd",
        &dirs::home_dir().map_or_else(|| "C:\\".to_string(), |p| p.to_string_lossy().to_string()),
    );
    let cwd = crate::path_utils::normalize_windows_verbatim_path(&cwd);
    let resolved_spawn = if let Some(aid) = agent_id.as_deref() {
        crate::commands::session::build_configured_agent_spawn_for_cwd(
            &cfg,
            aid,
            &cwd,
            requested_profile.as_deref(),
        )?
    } else {
        None
    };
    let (shell, shell_args, agent_label, resolved_agent_host_shell) =
        if let Some(spawn) = resolved_spawn.as_ref() {
            // Same snapshot rule as the native path: the resolved
            // agent stays the command-to-run; the configured default host
            // shell (copied from this same config guard) travels separately
            // to the backend.
            (
                spawn.shell.clone(),
                spawn.shell_args.clone(),
                Some(spawn.trusted_agent_label.clone()),
                Some(crate::pty::backend::ResolvedAgentHostShell {
                    program: cfg.default_shell.clone(),
                    args: cfg.default_shell_args.clone(),
                }),
            )
        } else {
            (
                str_or(args, "shell", &cfg.default_shell),
                str_vec_or(args, "shellArgs", &cfg.default_shell_args),
                None,
                None,
            )
        };
    drop(cfg);
    let info = operations
        .create_session(
            &state.session_mgr,
            &state.pty_mgr,
            WebSessionCreate {
                shell,
                shell_args,
                cwd,
                session_name,
                agent_id,
                agent_label,
                git_repos,
                skip_auto_resume,
                resolved_spawn,
                resolved_agent_host_shell,
                selection_intent,
            },
        )
        .await?;

    serde_json::to_value(info).map_err(|e| e.to_string())
}
