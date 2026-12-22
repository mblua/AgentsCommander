//! Desktop commands for the question board: pending counts for the sidebar and
//! opening the board page in the in-app browser. Opening starts the web server when it is
//! off and its configured bind is loopback, and then persists `webServerEnabled: true`.

use crate::commands::config::{
    authorized_web_page_url, begin_loopback_web_server_start, enable_web_server_with_saver,
    is_loopback_bind, is_tcp_listening, resolve_web_server_owned_status, stop_web_server_handle,
    WebServerOwnershipState, WEB_SERVER_NOT_LOCAL,
};
use crate::config::settings::{save_settings, AppSettings, SettingsState};
use tauri::{Manager, State};

use crate::phone::mailbox::host::QuestionHost;
use crate::{
    WebServerHandle, WebServerLifecycle, WebServerLifecycleSnapshot, WebServerStartWaiter,
    WEB_SERVER_START_CANCELLED,
};

const ENABLE: &str = "Enable the web server in Settings to open the question board.";
const STOPPING: &str = "The web server is stopping. Try again in a moment.";
const CHANGED: &str = "The web server address changed. Try again.";
const NOT_STARTED: &str = "The web server did not start. Try again.";
const OVERLAY_OFF: &str =
    "settings.50.personal.no-git.json keeps the web server off. Change webServerEnabled there.";

pub(crate) fn board_archived_paths(settings: &AppSettings) -> (Vec<String>, Vec<String>) {
    let registry = &settings.archived_project_paths;
    let registered: std::collections::HashSet<_> = registry.iter().collect();
    let mut aliases = Vec::new();
    for pair in settings.project_path_state.archived_pairs() {
        let (Some(raw), Some(selected), Some(canonical)) = (
            pair.raw_absolute.value.as_ref(),
            pair.selected.as_ref(),
            pair.selected_canonical_raw.as_ref(),
        ) else {
            continue;
        };
        if pair.issue.is_none()
            && pair.raw_absolute.present
            && registered.contains(selected)
            && pair.absolute_side.status.is_valid()
            && pair.absolute_side.canonical_path.as_ref() == Some(canonical)
            && crate::config::settings::display_canonical(canonical) == *selected
            && std::path::Path::new(raw).is_absolute()
            && !raw.contains('\0')
            && !raw
                .split(std::path::is_separator)
                .any(|part| part == "." || (cfg!(windows) && part == ".."))
        {
            aliases.push(raw.clone());
        }
    }
    (registry.clone(), aliases)
}

/// Global and per-room pending counts, matching the web socket response.
#[tauri::command]
pub async fn question_board_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let store = QuestionHost::question_store(&app)?;
    let (registry, aliases) = {
        let settings = app.state::<SettingsState>();
        let guard = settings.read().await;
        board_archived_paths(&guard)
    };
    let status = tokio::task::spawn_blocking(move || store.status(&registry, &aliases))
        .await
        .map_err(|e| format!("question board task failed: {e}"))?
        .map_err(|e| e.to_string())?;
    serde_json::to_value(status).map_err(|e| e.to_string())
}

/// Decides, under the settings write lock, whether a board click may persist
/// `webServerEnabled: true`. `Ok(false)` means it already is. Never accepts a bind that is
/// not loopback while the setting is off.
fn check_board_save(
    snapshot: &WebServerLifecycleSnapshot,
    live: &AppSettings,
) -> Result<bool, String> {
    if snapshot.lifecycle != WebServerLifecycle::Running {
        return Err(STOPPING.into());
    }
    if snapshot.endpoint.as_ref() != Some(&(live.web_server_bind.clone(), live.web_server_port)) {
        return Err(CHANGED.into());
    }
    if live.web_server_enabled {
        return Ok(false);
    }
    if !is_loopback_bind(&live.web_server_bind) {
        return Err(ENABLE.into());
    }
    Ok(true)
}

/// Explains a start that ended without a listener of ours.
async fn start_failure(ws_handle: &WebServerHandle, settings: &SettingsState) -> String {
    let configured = {
        let live = settings.read().await;
        (live.web_server_bind.clone(), live.web_server_port)
    };
    let status = resolve_web_server_owned_status(ws_handle, configured, is_tcp_listening).await;
    if matches!(
        status.state,
        WebServerOwnershipState::OwnedRunning | WebServerOwnershipState::Starting
    ) {
        return NOT_STARTED.into();
    }
    // Not `external_listening`: it can still be false while the failed generation closes.
    if status.listening {
        return format!(
            "Port {} is already in use by another program. Change it in the web server menu.",
            status.port
        );
    }
    match status.bind_failure {
        Some(failure) => format!(
            "The web server could not start on {}:{}: {}",
            failure.bind, failure.port, failure.detail
        ),
        None => NOT_STARTED.into(),
    }
}

/// Stops the generation a click started, and only that one.
async fn stop_own_generation(ws_handle: &WebServerHandle, own: Option<u64>) {
    let current = ws_handle.snapshot();
    if own.is_none()
        || current.generation != own
        || current.lifecycle != WebServerLifecycle::Running
    {
        return;
    }
    if let Err(error) = stop_web_server_handle(ws_handle).await {
        log::warn!("[question-board] could not stop the web server it started: {error}");
    }
}

/// Leaves the web server running for the board. `Ok(true)` when it already ran at the click;
/// `Ok(false)` when the click started it or joined a start in progress.
async fn ensure_board_server(
    ws_handle: &WebServerHandle,
    settings: &SettingsState,
    begin_start: impl FnOnce() -> WebServerStartWaiter,
    save: impl FnOnce(&AppSettings) -> Result<AppSettings, String>,
) -> Result<bool, String> {
    let _turn = ws_handle.enable_turn().await;
    match ws_handle.snapshot().lifecycle {
        WebServerLifecycle::Running => return Ok(true),
        WebServerLifecycle::Stopping => return Err(STOPPING.into()),
        WebServerLifecycle::Stopped | WebServerLifecycle::Starting => {}
    }
    {
        // Released before the start: the start reads settings too, and a queued writer
        // would deadlock both.
        let live = settings.read().await;
        if !live.web_server_enabled && live.local_overlay_state.owns_top_level("webServerEnabled") {
            return Err(OVERLAY_OFF.into());
        }
    }

    // No await between the two snapshots: they tell a start of ours from a joined one.
    let before = ws_handle.snapshot();
    let waiter = begin_start();
    let after = ws_handle.snapshot();
    let own = match before.lifecycle {
        WebServerLifecycle::Stopped => after.generation,
        _ => None,
    };

    match waiter.wait().await {
        Ok(true) => {}
        Ok(false) => return Err(start_failure(ws_handle, settings).await),
        Err(error) if error == WEB_SERVER_NOT_LOCAL => return Err(error),
        Err(error) if error == WEB_SERVER_START_CANCELLED => return Err(STOPPING.into()),
        Err(error) => return Err(format!("The web server did not start: {error}")),
    }

    let saved = enable_web_server_with_saver(
        settings,
        |live| check_board_save(&ws_handle.snapshot(), live),
        |candidate| {
            save(candidate)
                .map_err(|error| format!("The web server setting could not be saved: {error}"))
        },
    )
    .await;
    if let Err(error) = saved {
        stop_own_generation(ws_handle, own).await;
        return Err(error);
    }
    Ok(false)
}

/// The only production wiring of `ensure_board_server`: it starts on loopback binds only.
pub(crate) async fn start_board_server(
    app: &tauri::AppHandle,
    save: impl FnOnce(&AppSettings) -> Result<AppSettings, String>,
) -> Result<bool, String> {
    let ws_handle = app.state::<WebServerHandle>();
    let settings = app.state::<SettingsState>();
    ensure_board_server(
        &ws_handle,
        &settings,
        || begin_loopback_web_server_start(app),
        save,
    )
    .await
}

/// Shows the board page in the in-app browser, authorized with the web token. Starts the web
/// server first when it is off and local-only. Every error is a text ready for the user.
#[tauri::command]
pub async fn question_board_open(
    app: tauri::AppHandle,
    ws_handle: State<'_, WebServerHandle>,
) -> Result<(), String> {
    let already_running = start_board_server(&app, save_settings).await?;
    let could_not_open = |error: String| format!("The question board could not open: {error}");
    let url = authorized_web_page_url(&ws_handle, "questions").map_err(|error| {
        if already_running {
            ENABLE.to_string()
        } else {
            could_not_open(error)
        }
    })?;
    crate::commands::web_browser::agent_navigate(&app, &url)
        .map(|_| ())
        .map_err(could_not_open)
}

#[cfg(test)]
mod tests;
