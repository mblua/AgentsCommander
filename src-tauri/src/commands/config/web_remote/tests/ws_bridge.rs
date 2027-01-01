use std::any::Any;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::agent_update::{
    AgentUpdateCancelAllResponse, AgentUpdateCancelResponse, AgentUpdateOverviewRow,
    AgentUpdateStatus,
};
use crate::app_state::{DetachedSessionsState, RestoreInProgress};
use crate::commands::ac_discovery::AcDiscoveryResult;
use crate::commands::config::{
    ApplyCodingAgentProfileSelectionRequest, ApplyCodingAgentProfileSelectionResult,
};
use crate::config::projects::ProjectRegistration;
use crate::config::settings::{new_settings_state, AgentFileSaveReply, AppSettings, SettingsState};
use crate::errors::AppError;
use crate::pty::backend::{BackendSpawnSpec, PtyBackend};
use crate::pty::context_scrape::ScreenRowsRead;
use crate::pty::input_route::BackendWriteAuthority;
use crate::pty::manager::{PtyManager, ResponseCloseState};
use crate::pty::output::PtyScreenSnapshot;
use crate::session::manager::SessionManager;
use crate::session::purge_guard::PurgeGuard;
use crate::session::selection::SelectionCoordinator;
use crate::session::session::SessionInfo;
use crate::session::warnings::SessionWarningState;
use crate::web::broadcast::WsBroadcaster;
use crate::web::commands::{
    dispatch, AgentUpdateOperations, QuestionBoardOperations, QuestionBoardResult,
    RoomStopsOperations, RoomStopsResult, WebOperations, WebSessionCreate, WsState,
};
use crate::web::event_broadcast::DesktopBroadcastEvents;

type PinFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct HeadlessDesktopEvents;

impl DesktopBroadcastEvents for HeadlessDesktopEvents {
    fn desktop_event(&self, _event: &str, _payload: &Value) {}
}

struct HeadlessPtyBackend;

impl PtyBackend for HeadlessPtyBackend {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn spawn(&self, _spec: BackendSpawnSpec) -> BoxFuture<'_, Result<(), AppError>> {
        panic!("unexpected HeadlessPtyBackend::spawn");
    }

    fn write(
        &self,
        _authority: &BackendWriteAuthority,
        _id: Uuid,
        _data: &[u8],
    ) -> Result<(), AppError> {
        panic!("unexpected HeadlessPtyBackend::write");
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), AppError> {
        panic!("unexpected HeadlessPtyBackend::resize");
    }

    fn kill(&self, _id: Uuid) -> Result<(), AppError> {
        panic!("unexpected HeadlessPtyBackend::kill");
    }

    fn has_session(&self, _id: Uuid) -> bool {
        false
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _id: Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _id: Uuid) -> ScreenRowsRead {
        panic!("unexpected HeadlessPtyBackend::get_screen_rows");
    }

    fn register_response_watcher(&self, _id: Uuid, _req: String, _dir: PathBuf) {
        panic!("unexpected HeadlessPtyBackend::register_response_watcher");
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        panic!("unexpected HeadlessPtyBackend::terminate_job_for_session");
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

struct HeadlessWebOps;

impl AgentUpdateOperations for HeadlessWebOps {
    fn agent_update_status(&self) -> Result<AgentUpdateStatus, String> {
        panic!("unexpected HeadlessWebOps::agent_update_status");
    }

    fn agent_update_answer<'a>(
        &'a self,
        _s: &'a SettingsState,
        _c: String,
        _e: bool,
    ) -> PinFut<'a, Result<bool, String>> {
        panic!("unexpected HeadlessWebOps::agent_update_answer");
    }

    fn agent_update_cancel<'a>(
        &'a self,
        _c: String,
    ) -> PinFut<'a, Result<AgentUpdateCancelResponse, String>> {
        panic!("unexpected HeadlessWebOps::agent_update_cancel");
    }

    fn agent_updates_cancel_all<'a>(
        &'a self,
    ) -> PinFut<'a, Result<AgentUpdateCancelAllResponse, String>> {
        panic!("unexpected HeadlessWebOps::agent_updates_cancel_all");
    }

    fn agent_update_overview<'a>(
        &'a self,
        _s: &'a SettingsState,
    ) -> PinFut<'a, Result<Vec<AgentUpdateOverviewRow>, String>> {
        panic!("unexpected HeadlessWebOps::agent_update_overview");
    }

    fn install_coding_agent<'a>(
        &'a self,
        _s: &'a SettingsState,
        _k: String,
    ) -> PinFut<'a, Result<(), String>> {
        panic!("unexpected HeadlessWebOps::install_coding_agent");
    }
}

impl QuestionBoardOperations for HeadlessWebOps {
    fn question_board_list(&self) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_list");
    }

    fn question_board_answer(
        &self,
        _id: i64,
        _p: Vec<String>,
        _t: String,
    ) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_answer");
    }

    fn question_board_close(&self, _id: i64) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_close");
    }

    fn question_board_reopen(&self, _id: i64) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_reopen");
    }

    fn question_board_set_room_hidden(&self, _k: String, _h: bool) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_set_room_hidden");
    }

    fn question_board_status(&self) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_status");
    }

    fn question_board_view_changed(&self, _p: String, _r: String) -> QuestionBoardResult<'_> {
        panic!("unexpected HeadlessWebOps::question_board_view_changed");
    }
}

impl RoomStopsOperations for HeadlessWebOps {
    fn room_stops_list(&self) -> RoomStopsResult<'_> {
        panic!("unexpected HeadlessWebOps::room_stops_list");
    }

    fn room_stops_mark(&self, _path: String, _mark: Value) -> RoomStopsResult<'_> {
        panic!("unexpected HeadlessWebOps::room_stops_mark");
    }
}

impl WebOperations for HeadlessWebOps {
    fn selection(&self) -> &SelectionCoordinator {
        panic!("unexpected HeadlessWebOps::selection");
    }

    fn warnings(&self) -> &SessionWarningState {
        panic!("unexpected HeadlessWebOps::warnings");
    }

    fn purge_guard(&self) -> Option<&Arc<PurgeGuard>> {
        None
    }

    fn response_close(&self) -> Option<&ResponseCloseState> {
        None
    }

    fn detached(&self) -> &DetachedSessionsState {
        panic!("unexpected HeadlessWebOps::detached");
    }

    fn restore(&self) -> Option<&Arc<RestoreInProgress>> {
        None
    }

    fn emit_agent_file_save_events(&self, _reply: &AgentFileSaveReply) {
        panic!("unexpected HeadlessWebOps::emit_agent_file_save_events");
    }

    fn create_session<'a>(
        &'a self,
        _sm: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pm: &'a Arc<Mutex<PtyManager>>,
        _req: WebSessionCreate,
    ) -> PinFut<'a, Result<SessionInfo, String>> {
        panic!("unexpected HeadlessWebOps::create_session");
    }

    fn destroy_session<'a>(&'a self, _id: Uuid) -> PinFut<'a, Result<(), String>> {
        panic!("unexpected HeadlessWebOps::destroy_session");
    }

    fn mark_successful_pty_write_busy<'a>(&'a self, _id: Uuid, _n: usize) -> PinFut<'a, ()> {
        panic!("unexpected HeadlessWebOps::mark_successful_pty_write_busy");
    }

    fn note_user_message_to_session<'a>(&'a self, _id: Uuid, _d: &'a [u8]) -> PinFut<'a, ()> {
        panic!("unexpected HeadlessWebOps::note_user_message_to_session");
    }

    fn apply_coding_agent_profile_selection<'a>(
        &'a self,
        _sm: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pm: &'a Arc<Mutex<PtyManager>>,
        _s: &'a SettingsState,
        _r: ApplyCodingAgentProfileSelectionRequest,
    ) -> BoxFuture<'a, Result<(ApplyCodingAgentProfileSelectionResult, Value), String>> {
        panic!("unexpected HeadlessWebOps::apply_coding_agent_profile_selection");
    }

    fn discover_project<'a>(
        &'a self,
        _sm: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _p: &'a str,
        _s: &'a SettingsState,
    ) -> PinFut<'a, Result<AcDiscoveryResult, String>> {
        panic!("unexpected HeadlessWebOps::discover_project");
    }

    fn open_project<'a>(
        &'a self,
        _s: &'a SettingsState,
        _p: &'a str,
    ) -> PinFut<'a, Result<ProjectRegistration, String>> {
        panic!("unexpected HeadlessWebOps::open_project");
    }

    fn remove_project<'a>(
        &'a self,
        _s: &'a SettingsState,
        _p: &'a str,
    ) -> PinFut<'a, Result<(), String>> {
        panic!("unexpected HeadlessWebOps::remove_project");
    }

    fn archive_project<'a>(
        &'a self,
        _s: &'a SettingsState,
        _sm: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pm: &'a Arc<Mutex<PtyManager>>,
        _p: &'a str,
    ) -> PinFut<'a, Result<(), String>> {
        panic!("unexpected HeadlessWebOps::archive_project");
    }

    fn unarchive_project<'a>(
        &'a self,
        _s: &'a SettingsState,
        _p: &'a str,
    ) -> PinFut<'a, Result<ProjectRegistration, String>> {
        panic!("unexpected HeadlessWebOps::unarchive_project");
    }

    fn agency_status<'a>(&'a self) -> PinFut<'a, Result<Value, String>> {
        panic!("unexpected HeadlessWebOps::agency_status");
    }

    fn agency_update<'a>(&'a self) -> PinFut<'a, Result<Value, String>> {
        panic!("unexpected HeadlessWebOps::agency_update");
    }
}

fn headless_ws_state() -> WsState {
    WsState {
        session_mgr: Arc::new(tokio::sync::RwLock::new(SessionManager::new())),
        pty_mgr: Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
            HeadlessPtyBackend,
        )))),
        settings: new_settings_state(AppSettings::default()),
        broadcaster: WsBroadcaster::new(),
        operations: Arc::new(HeadlessWebOps),
        desktop_events: Arc::new(HeadlessDesktopEvents),
    }
}

#[tokio::test]
async fn browser_ws_bridge_rejects_send_web_remote_url_to_telegram_and_routes_controls() {
    let state = headless_ws_state();

    let rejected = dispatch(&state, 1, "send_web_remote_url_to_telegram", &json!({})).await;
    assert_eq!(
        rejected,
        json!({ "id": 1, "error": "Unknown command: send_web_remote_url_to_telegram" })
    );

    let sessions = dispatch(&state, 2, "list_sessions", &json!({})).await;
    assert_eq!(sessions, json!({ "id": 2, "result": [] }));

    let invalid_update = dispatch(&state, 3, "update_settings", &json!({ "newSettings": 3 })).await;
    assert_eq!(invalid_update["id"], json!(3));
    let update_err = invalid_update["error"]
        .as_str()
        .expect("update_settings error string");
    assert!(
        !update_err.contains("Unknown command"),
        "update_settings must be routed, got: {update_err}"
    );
}
