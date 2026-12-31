//! Glue between the web server and the desktop app: builds `WsState` and implements
//! `WebOperations`, `AgentUpdateOperations`, `QuestionBoardOperations` and
//! `RoomStopsOperations` for `tauri::AppHandle`.
//! Exposes no Tauri commands and owns no state; operations delegate to desktop command code
//! (`commands::session`, `commands::config`, `commands::ac_discovery`, `commands::pty`)
//! and agency template ops to `crate::cli::agency_templates`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::{Emitter, Manager};
use uuid::Uuid;

use crate::agent_update::{
    AgentUpdateCancelAllResponse, AgentUpdateCancelResponse, AgentUpdateOverviewRow,
    AgentUpdateStatus,
};
use crate::commands::ac_discovery::AcDiscoveryResult;
use crate::commands::config::{
    ApplyCodingAgentProfileSelectionRequest, ApplyCodingAgentProfileSelectionResult,
};
use crate::commands::room_stops::ask_room_stops;
use crate::config::projects::ProjectRegistration;
use crate::config::room_stops::{EntryMark, RoomStopsRequest};
use crate::config::settings::SettingsState;
use crate::phone::mailbox::host::QuestionHost;
use crate::pty::manager::PtyManager;
use crate::question_board::store::QuestionStore;
use crate::question_board::{QuestionBoardError, QuestionView};
use crate::session::manager::SessionManager;
use crate::session::session::SessionInfo;
use crate::web::automation_page::AutomationPage;
use crate::web::broadcast::WsClient;
use crate::web::commands::{
    AgentUpdateOperations, QuestionBoardOperations, QuestionBoardResult, RoomStopsOperations,
    RoomStopsResult, UiAutomationPageOperations, WebOperations, WebRootAgentCreate,
    WebSessionCreate, WebSessionRestart,
};

mod question_notice;

impl crate::web::commands::WsState {
    pub(crate) fn new(
        session_mgr: std::sync::Arc<tokio::sync::RwLock<crate::session::manager::SessionManager>>,
        pty_mgr: std::sync::Arc<std::sync::Mutex<crate::pty::manager::PtyManager>>,
        settings: crate::config::settings::SettingsState,
        broadcaster: crate::web::broadcast::WsBroadcaster,
        app_handle: tauri::AppHandle,
    ) -> Self {
        Self {
            session_mgr,
            pty_mgr,
            settings,
            broadcaster,
            operations: Arc::new(app_handle.clone()),
            desktop_events: Arc::new(app_handle),
        }
    }
}

impl AgentUpdateOperations for tauri::AppHandle {
    fn agent_update_status(&self) -> Result<AgentUpdateStatus, String> {
        crate::commands::config::agent_update_status_inner(self)
    }

    fn agent_update_answer<'a>(
        &'a self,
        settings: &'a SettingsState,
        command: String,
        enabled: bool,
    ) -> Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::config::agent_update_answer_inner(self, settings, command, enabled)
                .await
        })
    }

    fn agent_update_cancel<'a>(
        &'a self,
        command: String,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelResponse, String>> + Send + 'a>> {
        Box::pin(
            async move { crate::commands::config::agent_update_cancel_inner(self, command).await },
        )
    }

    fn agent_updates_cancel_all<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelAllResponse, String>> + Send + 'a>>
    {
        Box::pin(async move { crate::commands::config::agent_updates_cancel_all_inner(self).await })
    }

    fn agent_update_overview<'a>(
        &'a self,
        settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AgentUpdateOverviewRow>, String>> + Send + 'a>>
    {
        Box::pin(async move {
            crate::commands::config::agent_update_overview_inner(self, settings).await
        })
    }

    fn install_coding_agent<'a>(
        &'a self,
        settings: &'a SettingsState,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::config::install_coding_agent_inner(self, settings, key).await
        })
    }
}

/// Runs `call` and `open_count()` on the question store in one blocking task.
async fn question_board_call<T, F>(app: &tauri::AppHandle, call: F) -> Result<(T, u64), String>
where
    T: Send + 'static,
    F: FnOnce(&QuestionStore) -> Result<T, QuestionBoardError> + Send + 'static,
{
    let store = QuestionHost::question_store(app)?;
    tokio::task::spawn_blocking(move || Ok((call(&store)?, store.open_count()?)))
        .await
        .map_err(|e| format!("question board task failed: {e}"))?
        .map_err(|e: QuestionBoardError| e.to_string())
}

/// Startup pick-up of board notices left pending by an earlier run (#5904). Reads them now,
/// before any page can answer, and delivers them in the background after restore.
pub(crate) fn resume_pending_notices(app: tauri::AppHandle) {
    let store = match QuestionHost::question_store(&app) {
        Ok(store) => store,
        Err(error) => {
            log::warn!("[question-board] pending notices not resumed: {error}");
            return;
        }
    };
    let pending = match store.pending_notices() {
        Ok(pending) => pending,
        Err(error) => {
            log::warn!("[question-board] failed to read pending notices: {error}");
            return;
        }
    };
    if pending.is_empty() {
        return;
    }
    let warnings = crate::api::ApiMessageWarnings::message_warnings(&app);
    let flag = app
        .try_state::<Arc<crate::app_state::RestoreInProgress>>()
        .map(|state| Arc::clone(&state));
    let restoring = move || {
        flag.as_ref()
            .is_some_and(|flag| flag.0.load(std::sync::atomic::Ordering::SeqCst))
    };
    tauri::async_runtime::spawn(question_notice::resume(
        app, warnings, store, pending, restoring,
    ));
}

pub(crate) fn board_questions(
    rows: Vec<(QuestionView, String)>,
    projects: Vec<String>,
    archived: Vec<String>,
    aliases: Vec<String>,
    color: impl Fn(&std::path::Path) -> Option<String>,
    read: impl Fn(&std::path::Path) -> Option<String>,
) -> Vec<QuestionView> {
    use crate::question_board::store::{board_room_key, path_key};
    let roots = rows.iter().map(|(_, root)| root.as_str());
    let hidden = crate::question_board::store::ArchivedProjects::new(&archived, &aliases, roots);
    let mut snapshot = crate::commands::ac_discovery::BoardSnapshot::new(projects, vec![]);
    rows.into_iter()
        .filter(|(_, root)| !hidden.excludes(root))
        .map(|(mut row, root)| {
            row.room_key = row
                .room
                .as_deref()
                .and_then(|room| board_room_key(&root, room));
            if let Some(data) = snapshot.metadata(root.as_ref(), row.room.as_deref(), &color, &read)
            {
                row.project_key = path_key(data.project);
                if let Some(key) = &row.room_key {
                    debug_assert_eq!(data.room.and_then(path_key).as_ref(), Some(key));
                }
                row.project_color = data.color;
                row.task_title = data.title;
            }
            row
        })
        .collect()
}

pub(crate) fn board_list_json(
    questions: Vec<QuestionView>,
    mut hidden: std::collections::HashSet<String>,
) -> Value {
    let keys: Vec<_> = questions
        .iter()
        .filter_map(|q| hidden.take(q.room_key.as_ref()?))
        .collect();
    json!({ "questions": questions, "hiddenRoomKeys": keys })
}

impl QuestionBoardOperations for tauri::AppHandle {
    fn question_board_list(&self) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let (projects, (archived, aliases)) = {
                let settings = self.state::<SettingsState>();
                let guard = settings.read().await;
                (
                    guard.project_paths.clone(),
                    crate::commands::question_board::board_archived_paths(&guard),
                )
            };
            let (list, _count) = question_board_call(self, move |store| {
                let (rows, hidden) = store.board_snapshot()?;
                let questions = board_questions(
                    rows,
                    projects,
                    archived,
                    aliases,
                    |path| {
                        crate::config::project_settings::load_project_color(path)
                            .ok()
                            .flatten()
                    },
                    crate::commands::ac_discovery::read_board_task,
                );
                Ok(board_list_json(questions, hidden))
            })
            .await?;
            Ok(list)
        })
    }

    fn question_board_answer(
        &self,
        id: i64,
        picked: Vec<String>,
        text: String,
    ) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let store = QuestionHost::question_store(self)?;
            let now = chrono::Utc::now();
            let (pending, count) = question_board_call(self, move |store| {
                store.user_answer(id, &picked, &text, now)
            })
            .await?;
            self.question_board_changed(count);
            tauri::async_runtime::spawn(question_notice::notify_owner(
                self.clone(),
                crate::api::ApiMessageWarnings::message_warnings(self),
                store,
                pending,
            ));
            Ok(json!({ "ok": true }))
        })
    }

    fn question_board_close(&self, id: i64) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let store = QuestionHost::question_store(self)?;
            let now = chrono::Utc::now();
            let (pending, count) =
                question_board_call(self, move |store| store.user_close(id, now)).await?;
            self.question_board_changed(count);
            tauri::async_runtime::spawn(question_notice::notify_owner(
                self.clone(),
                crate::api::ApiMessageWarnings::message_warnings(self),
                store,
                pending,
            ));
            Ok(json!({ "ok": true }))
        })
    }

    fn question_board_reopen(&self, id: i64) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let ((), count) = question_board_call(self, move |store| store.reopen(id)).await?;
            self.question_board_changed(count);
            Ok(json!({ "ok": true }))
        })
    }

    fn question_board_set_room_hidden(&self, key: String, hidden: bool) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let store = QuestionHost::question_store(self)?;
            let count = tokio::task::spawn_blocking(move || store.set_room_hidden(&key, hidden))
                .await
                .map_err(|e| format!("question board task failed: {e}"))?
                .map_err(|e| e.to_string())?;
            self.question_board_changed(count);
            Ok(json!({ "ok": true }))
        })
    }

    fn question_board_status(&self) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let store = QuestionHost::question_store(self)?;
            let (registry, aliases) = {
                let settings = self.state::<SettingsState>();
                let guard = settings.read().await;
                crate::commands::question_board::board_archived_paths(&guard)
            };
            let status = tokio::task::spawn_blocking(move || store.status(&registry, &aliases))
                .await
                .map_err(|e| format!("question board task failed: {e}"))?
                .map_err(|e| e.to_string())?;
            serde_json::to_value(status).map_err(|e| e.to_string())
        })
    }

    /// Tells the desktop windows only: other browser clients have their own view.
    fn question_board_view_changed(
        &self,
        project: String,
        room: String,
    ) -> QuestionBoardResult<'_> {
        Box::pin(async move {
            let view = json!({ "project": project, "room": room });
            self.emit("question_board_view", view)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true }))
        })
    }
}

/// Reads the mark a browser sent; an unknown one is an error.
fn read_room_mark(mark: Value) -> Result<EntryMark, String> {
    serde_json::from_value(mark).map_err(|e| format!("Invalid field mark: {e}"))
}

impl RoomStopsOperations for tauri::AppHandle {
    fn room_stops_list(&self) -> RoomStopsResult<'_> {
        Box::pin(ask_room_stops(self, RoomStopsRequest::List))
    }

    fn room_stops_mark(&self, path: String, mark: Value) -> RoomStopsResult<'_> {
        Box::pin(async move {
            let mark = read_room_mark(mark)?;
            ask_room_stops(self, RoomStopsRequest::Mark { path, mark }).await
        })
    }
}

impl UiAutomationPageOperations for AutomationPage {
    fn ui_automation_enabled(&self) -> bool {
        self.enabled()
    }

    fn ui_automation_page_ready(
        &self,
        page: &WsClient,
        window: Option<&str>,
    ) -> Result<(), String> {
        self.ready(page, window)
    }

    fn ui_automation_page_complete(&self, page: &WsClient, result: Value) -> Result<(), String> {
        self.complete(page, result)
    }
}

impl WebOperations for tauri::AppHandle {
    fn ui_automation_page(&self) -> Option<&dyn UiAutomationPageOperations> {
        self.try_state::<AutomationPage>()
            .map(|page| page.inner() as &dyn UiAutomationPageOperations)
    }

    fn selection(&self) -> &crate::session::selection::SelectionCoordinator {
        self.state::<crate::session::selection::SelectionCoordinator>()
            .inner()
    }

    fn warnings(&self) -> &crate::session::warnings::SessionWarningState {
        self.state::<crate::session::warnings::SessionWarningState>()
            .inner()
    }

    fn purge_guard(&self) -> Option<&Arc<crate::session::purge_guard::PurgeGuard>> {
        self.try_state::<Arc<crate::session::purge_guard::PurgeGuard>>()
            .map(|state| state.inner())
    }

    fn response_close(&self) -> Option<&crate::pty::manager::ResponseCloseState> {
        self.try_state::<crate::pty::manager::ResponseCloseState>()
            .map(|state| state.inner())
    }

    fn detached(&self) -> &crate::app_state::DetachedSessionsState {
        self.state::<crate::app_state::DetachedSessionsState>()
            .inner()
    }

    fn preflight_state(&self) -> Option<Arc<crate::commands::session::PreflightState>> {
        self.try_state::<Arc<crate::commands::session::PreflightState>>()
            .map(|state| state.inner().clone())
    }

    fn restore(&self) -> Option<&Arc<crate::app_state::RestoreInProgress>> {
        self.try_state::<Arc<crate::app_state::RestoreInProgress>>()
            .map(|state| state.inner())
    }

    fn emit_agent_file_save_events(&self, reply: &crate::config::settings::AgentFileSaveReply) {
        crate::commands::config::emit_agent_file_save_events(self, reply);
    }

    fn create_session<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        request: WebSessionCreate,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::session::create_session_inner(
                self,
                session_mgr,
                pty_mgr,
                request.shell,
                request.shell_args,
                request.cwd,
                request.session_name,
                request.agent_id,
                request.agent_label,
                false,
                request.git_repos,
                request.skip_auto_resume,
                request.resolved_spawn,
                request.resolved_agent_host_shell,
                None,
                request.selection_intent,
            )
            .await
        })
    }

    fn destroy_session<'a>(
        &'a self,
        uuid: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move { crate::commands::session::destroy_session_inner(self, uuid).await })
    }

    fn mark_successful_pty_write_busy<'a>(
        &'a self,
        uuid: Uuid,
        byte_count: usize,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::pty::mark_successful_pty_write_busy(self, uuid, byte_count).await;
        })
    }

    fn note_user_message_to_session<'a>(
        &'a self,
        uuid: Uuid,
        data: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::pty::note_user_message_to_session(
                self,
                uuid,
                crate::commands::pty::UserInputSource::Web(data),
            )
            .await;
        })
    }

    fn apply_coding_agent_profile_selection<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        settings: &'a SettingsState,
        request: ApplyCodingAgentProfileSelectionRequest,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<(ApplyCodingAgentProfileSelectionResult, Value), String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            crate::commands::config::apply_coding_agent_profile_selection_inner(
                self,
                session_mgr,
                pty_mgr,
                settings,
                request,
            )
            .await
        })
    }

    fn discover_project<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        path: &'a str,
        settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<AcDiscoveryResult, String>> + Send + 'a>> {
        Box::pin(async move {
            let watcher =
                self.state::<Arc<crate::commands::ac_discovery::DiscoveryBranchWatcher>>();
            let clocks = self.state::<crate::config::coordinator_clocks::CoordinatorClocksState>();
            crate::commands::ac_discovery::discover_project_inner(
                self,
                session_mgr,
                path,
                settings,
                watcher.inner(),
                clocks.inner(),
            )
            .await
        })
    }

    fn open_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::ac_discovery::open_project_inner(self, settings, path).await
        })
    }

    fn remove_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::ac_discovery::remove_project_inner(self, settings, path).await
        })
    }

    fn archive_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::ac_discovery::archive_project_inner(
                self,
                settings,
                session_mgr,
                pty_mgr,
                path,
            )
            .await
        })
    }

    fn unarchive_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::ac_discovery::unarchive_project_inner(self, settings, path).await
        })
    }

    fn agency_status<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            let status =
                tauri::async_runtime::spawn_blocking(crate::cli::agency_templates::status_cache)
                    .await
                    .map_err(|e| format!("Agency template status task failed: {e}"))??;
            serde_json::to_value(status).map_err(|e| e.to_string())
        })
    }

    fn agency_update<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            let result = tauri::async_runtime::spawn_blocking(|| {
                crate::cli::agency_templates::update_cache(
                    crate::cli::agency_templates::AgencyTemplatesUpdateArgs::default_ui_update(),
                )
            })
            .await
            .map_err(|e| format!("Agency template update task failed: {e}"))??;
            serde_json::to_value(result).map_err(|e| e.to_string())
        })
    }

    fn list_temp_rooms<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            let rooms = crate::commands::temp_rooms::list_temp_rooms().await?;
            serde_json::to_value(rooms).map_err(|e| e.to_string())
        })
    }

    fn get_session_context(&self, uuid: Uuid) -> Result<Option<u8>, String> {
        Ok(crate::commands::pty::session_context_for_app(self, uuid))
    }

    fn telegram_list_bridges<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            match self.try_state::<crate::telegram::manager::TelegramBridgeState>() {
                Some(tg) => {
                    serde_json::to_value(tg.lock().await.list_bridges()).map_err(|e| e.to_string())
                }
                None => Ok(json!([])),
            }
        })
    }

    fn restart_session<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        settings: &'a SettingsState,
        request: WebSessionRestart,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async move {
            crate::commands::session::restart_session_inner_with_activation(
                self,
                session_mgr,
                pty_mgr,
                settings,
                request.uuid,
                request.agent_id,
                request.requested_profile,
                request.skip_auto_resume,
                request.activate_after,
            )
            .await
        })
    }

    fn create_root_agent_session<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        settings: &'a SettingsState,
        request: WebRootAgentCreate,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async move {
            let tg = self
                .try_state::<crate::telegram::manager::TelegramBridgeState>()
                .ok_or_else(|| "telegramBridgeUnavailable".to_string())?;
            crate::commands::session::create_root_agent_inner_with_intent(
                self,
                session_mgr,
                pty_mgr,
                tg.inner(),
                settings,
                request.agent_id,
                request.requested_profile,
                true,
                crate::session::selection::TrustedCreateIntent::User,
                request.activate_after,
            )
            .await
        })
    }
}

#[cfg(test)]
mod tests;
