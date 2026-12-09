//! Desktop commands for the question board: the open-question count for the sidebar and
//! opening the board page in the in-app browser. Never starts the web server.

use tauri::State;

use crate::phone::mailbox::host::QuestionHost;
use crate::WebServerHandle;

/// `{"openCount": n}`, the same shape as the web socket `question_board_status` command.
#[tauri::command]
pub async fn question_board_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let store = QuestionHost::question_store(&app)?;
    let count = tokio::task::spawn_blocking(move || store.open_count())
        .await
        .map_err(|e| format!("question board task failed: {e}"))?
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "openCount": count }))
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
