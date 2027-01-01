//! What the web layer asks of its host: the `WebOperations`, `AgentUpdateOperations` and
//! `UiAutomationPageOperations` traits, and the session requests that `WebOperations` takes.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use uuid::Uuid;

use super::question_board_dispatch::QuestionBoardOperations;
use super::room_stops_dispatch::RoomStopsOperations;
use crate::agent_update::{
    AgentUpdateCancelAllResponse, AgentUpdateCancelResponse, AgentUpdateOverviewRow,
    AgentUpdateStatus,
};
use crate::commands::ac_discovery::AcDiscoveryResult;
use crate::commands::config::profile_selection::wire::{
    ApplyCodingAgentProfileSelectionRequest, ApplyCodingAgentProfileSelectionResult,
};
use crate::config::projects::ProjectRegistration;
use crate::config::settings::SettingsState;
use crate::pty::manager::PtyManager;
use crate::session::manager::SessionManager;
use crate::session::session::SessionInfo;
use crate::web::broadcast::WsClient;

pub(crate) struct WebSessionCreate {
    pub(crate) shell: String,
    pub(crate) shell_args: Vec<String>,
    pub(crate) cwd: String,
    pub(crate) session_name: Option<String>,
    pub(crate) agent_id: Option<String>,
    pub(crate) agent_label: Option<String>,
    pub(crate) git_repos: Vec<crate::session::session::SessionRepo>,
    pub(crate) skip_auto_resume: bool,
    pub(crate) resolved_spawn: Option<crate::config::agent_command::AgentSpawnCommand>,
    pub(crate) resolved_agent_host_shell: Option<crate::pty::backend::ResolvedAgentHostShell>,
    pub(crate) selection_intent: crate::commands::session::CreateSelectionIntent,
}

pub(crate) struct WebSessionRestart {
    pub(crate) uuid: Uuid,
    pub(crate) agent_id: Option<String>,
    pub(crate) requested_profile: Option<String>,
    pub(crate) skip_auto_resume: Option<bool>,
    pub(crate) activate_after: bool,
}

pub(crate) struct WebRootAgentCreate {
    pub(crate) agent_id: Option<String>,
    pub(crate) requested_profile: Option<String>,
    pub(crate) activate_after: bool,
}

pub(crate) trait AgentUpdateOperations: Send + Sync {
    fn agent_update_status(&self) -> Result<AgentUpdateStatus, String>;
    fn agent_update_answer<'a>(
        &'a self,
        settings: &'a SettingsState,
        command: String,
        enabled: bool,
    ) -> Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>>;
    fn agent_update_cancel<'a>(
        &'a self,
        command: String,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelResponse, String>> + Send + 'a>>;
    fn agent_updates_cancel_all<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<AgentUpdateCancelAllResponse, String>> + Send + 'a>>;
    fn agent_update_overview<'a>(
        &'a self,
        settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<AgentUpdateOverviewRow>, String>> + Send + 'a>>;
    fn install_coding_agent<'a>(
        &'a self,
        settings: &'a SettingsState,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

pub(crate) trait WebOperations:
    AgentUpdateOperations + QuestionBoardOperations + RoomStopsOperations + Send + Sync
{
    /// `None`: automation is off for web clients.
    fn ui_automation_page(&self) -> Option<&dyn UiAutomationPageOperations> {
        None
    }
    fn selection(&self) -> &crate::session::selection::SelectionCoordinator;
    fn warnings(&self) -> &crate::session::warnings::SessionWarningState;
    fn purge_guard(&self) -> Option<&Arc<crate::session::purge_guard::PurgeGuard>>;
    fn response_close(&self) -> Option<&crate::pty::manager::ResponseCloseState>;
    fn detached(&self) -> &crate::app_state::DetachedSessionsState;
    fn restore(&self) -> Option<&Arc<crate::app_state::RestoreInProgress>>;
    /// #3516 - the preflight-test state; `None` when this host has none.
    fn preflight_state(&self) -> Option<Arc<crate::commands::session::PreflightState>> {
        None
    }
    fn emit_agent_file_save_events(&self, reply: &crate::config::settings::AgentFileSaveReply);
    fn create_session<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        request: WebSessionCreate,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>>;
    fn destroy_session<'a>(
        &'a self,
        uuid: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
    fn mark_successful_pty_write_busy<'a>(
        &'a self,
        uuid: Uuid,
        byte_count: usize,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn note_user_message_to_session<'a>(
        &'a self,
        uuid: Uuid,
        data: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn apply_coding_agent_profile_selection<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        settings: &'a SettingsState,
        request: ApplyCodingAgentProfileSelectionRequest,
    ) -> futures::future::BoxFuture<
        'a,
        Result<(ApplyCodingAgentProfileSelectionResult, Value), String>,
    >;
    fn discover_project<'a>(
        &'a self,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        path: &'a str,
        settings: &'a SettingsState,
    ) -> Pin<Box<dyn Future<Output = Result<AcDiscoveryResult, String>> + Send + 'a>>;
    fn open_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>>;
    fn remove_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
    fn archive_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        pty_mgr: &'a Arc<Mutex<PtyManager>>,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
    fn unarchive_project<'a>(
        &'a self,
        settings: &'a SettingsState,
        path: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ProjectRegistration, String>> + Send + 'a>>;
    fn agency_status<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;
    fn agency_update<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;
    fn list_temp_rooms<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async { Err("list_temp_rooms unavailable".into()) })
    }
    fn get_session_context(&self, _uuid: Uuid) -> Result<Option<u8>, String> {
        Err("get_session_context unavailable".into())
    }
    fn telegram_list_bridges<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async { Err("telegram_list_bridges unavailable".into()) })
    }
    fn restart_session<'a>(
        &'a self,
        _session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _settings: &'a SettingsState,
        _request: WebSessionRestart,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async { Err("restart_session unavailable".into()) })
    }
    fn create_root_agent_session<'a>(
        &'a self,
        _session_mgr: &'a Arc<tokio::sync::RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _settings: &'a SettingsState,
        _request: WebRootAgentCreate,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfo, String>> + Send + 'a>> {
        Box::pin(async { Err("create_root_agent_session unavailable".into()) })
    }
}

/// The Questions page side of UI automation (#5921), answered by the host's page slot.
pub(crate) trait UiAutomationPageOperations: Send + Sync {
    fn ui_automation_enabled(&self) -> bool;
    fn ui_automation_page_ready(&self, page: &WsClient, window: Option<&str>)
        -> Result<(), String>;
    fn ui_automation_page_complete(&self, page: &WsClient, result: Value) -> Result<(), String>;
}
