//! Desktop commands for the question board: pending counts for the sidebar and
//! opening the board page in the in-app browser. Never starts the web server.

use crate::config::settings::{AppSettings, SettingsState};
use tauri::{Manager, State};

use crate::phone::mailbox::host::QuestionHost;
use crate::WebServerHandle;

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
