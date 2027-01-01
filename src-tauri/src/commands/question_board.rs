//! Desktop commands for the question board: pending counts for the sidebar and
//! opening the board page in the in-app browser. Opening starts the web server when it is
//! off and its configured bind is loopback, for the current session only: no setting is written.

use crate::commands::config::{
    begin_loopback_web_server_start, is_tcp_listening, resolve_web_server_owned_status,
    running_web_page_url, WebServerOwnershipState, WEB_SERVER_NOT_LOCAL,
};
use crate::config::settings::{AppSettings, SettingsState};
use tauri::Manager;

use crate::phone::mailbox::host::QuestionHost;
use crate::web_server::{WebServerHandle, WebServerStartWaiter, WEB_SERVER_START_CANCELLED};

const STOPPING: &str = "The web server is stopping. Try again in a moment.";
const NOT_STARTED: &str = "The web server did not start. Try again.";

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

/// Waits for the start a click asked for. Joining a start in progress or finding the server
/// already running also ends in `Ok`.
async fn wait_for_board_server(
    ws_handle: &WebServerHandle,
    settings: &SettingsState,
    start: WebServerStartWaiter,
) -> Result<(), String> {
    match start.wait().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(start_failure(ws_handle, settings).await),
        Err(error) if error == WEB_SERVER_NOT_LOCAL => Err(error),
        Err(error) if error == WEB_SERVER_START_CANCELLED => Err(STOPPING.into()),
        Err(error) => Err(format!("The web server did not start: {error}")),
    }
}

/// URL of the board page. Starts the web server first when it is off, on loopback binds only.
pub(crate) async fn start_board_page(app: &tauri::AppHandle) -> Result<String, String> {
    let ws_handle = app.state::<WebServerHandle>();
    let settings = app.state::<SettingsState>();
    let start = begin_loopback_web_server_start(app);
    wait_for_board_server(&ws_handle, &settings, start).await?;
    running_web_page_url(app, "questions").map_err(could_not_open)
}

fn could_not_open(error: String) -> String {
    format!("The question board could not open: {error}")
}

/// `url` filtered on one project, and on one of its rooms when `room` is given. Also adds
/// `view=app`, which tells the page to report its filters. Without names `url` is unchanged;
/// a room without its project fails.
fn focused_board_url(
    url: &str,
    project: Option<&str>,
    room: Option<&str>,
) -> Result<String, String> {
    let project = match (project, room) {
        (None, None) => return Ok(url.to_string()),
        (None, Some(_)) => return Err("a room needs its project".into()),
        (Some(project), _) => project,
    };
    let mut url = tauri::Url::parse(url).map_err(|e| e.to_string())?;
    let mut query = url.query_pairs_mut();
    query.append_pair("project", project);
    if let Some(room) = room {
        query.append_pair("room", room);
    }
    query.append_pair("view", "app");
    drop(query);
    Ok(url.into())
}

/// Shows the board page in the in-app browser, authorized with the web token, filtered on
/// `project` and `room` when they are given. Starts the web server first when it is off and
/// local-only. Every error is a text ready for the user.
#[tauri::command]
pub async fn question_board_open(
    app: tauri::AppHandle,
    project: Option<String>,
    room: Option<String>,
) -> Result<(), String> {
    let url = start_board_page(&app).await?;
    let url =
        focused_board_url(&url, project.as_deref(), room.as_deref()).map_err(could_not_open)?;
    crate::commands::web_browser::agent_navigate(&app, &url)
        .map(|_| ())
        .map_err(could_not_open)
}

#[cfg(test)]
mod tests;
