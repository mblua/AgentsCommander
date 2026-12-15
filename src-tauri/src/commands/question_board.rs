//! Desktop commands for the question board: pending counts for the sidebar and
//! opening the board page in the in-app browser. Never starts the web server.

use tauri::State;

use crate::phone::mailbox::host::QuestionHost;
use crate::WebServerHandle;

/// Global and per-room pending counts, matching the web socket response.
#[tauri::command]
pub async fn question_board_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let store = QuestionHost::question_store(&app)?;
    let status = tokio::task::spawn_blocking(move || store.status())
        .await
        .map_err(|e| format!("question board task failed: {e}"))?
        .map_err(|e| e.to_string())?;
    serde_json::to_value(status).map_err(|e| e.to_string())
}

/// Shows the board page in the in-app browser, authorized with the web token. Errors when
/// the web server is not running or not owned by this app process.
#[tauri::command]
pub async fn question_board_open(
    app: tauri::AppHandle,
    ws_handle: State<'_, WebServerHandle>,
) -> Result<(), String> {
    let url = crate::commands::config::authorized_web_page_url(&ws_handle, "questions")?;
    crate::commands::web_browser::agent_navigate(&app, &url).map(|_| ())
}
