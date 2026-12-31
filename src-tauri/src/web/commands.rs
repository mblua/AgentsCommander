//! Web command dispatch: `WsState`, the `WebOperations` and `AgentUpdateOperations` traits
//! the web layer calls into, `WebSessionCreate`, and `WebCommandsDispatcher`. Per-area
//! handlers live in submodules (`session_dispatch`, `settings_dispatch`, `args`, ...).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
#[cfg(test)]
use tauri::Manager;
use uuid::Uuid;

use crate::commands::ac_discovery::AcDiscoveryResult;
use crate::commands::config::{
    ApplyCodingAgentProfileSelectionRequest, ApplyCodingAgentProfileSelectionResult,
};
use crate::commands::session::{
    cancel_preflight_test_inner, describe_preflight_target_inner, get_preflight_test_inner,
    list_preflight_test_targets_inner, start_preflight_test_inner, PreflightState,
    PreflightTestDeps, PreflightTestDraft, PreflightTestSnapshot,
};
use crate::config::projects::ProjectRegistration;
use crate::config::settings::SettingsState;
use crate::pty::manager::PtyManager;
use crate::session::manager::SessionManager;
use crate::session::session::SessionInfo;
#[cfg_attr(
    not(test),
    expect(unused_imports, reason = "preserve the broadcast entry point")
)]
pub use crate::web::event_broadcast::broadcast_all_r;
// #1265: keep private. A `pub use` here would re-expose the emitter under the
// dispatcher's own path and let the deleted arc come back as an import.
use crate::web::event_broadcast::{broadcast_all, DesktopBroadcastEvents};

use super::broadcast::{WsBroadcaster, WsClient};

mod agent_update_dispatch;
mod args;
mod coding_agent_dispatch;
mod protocol;
mod question_board_dispatch;
mod room_stops_dispatch;
mod session_dispatch;
mod settings_dispatch;

use agent_update_dispatch::dispatch_agent_update_command;
#[cfg(test)]
use args::terminal_dimension;
use args::{require_json, require_str};
pub(crate) use question_board_dispatch::{
    BoxResult as QuestionBoardResult, QuestionBoardOperations,
};
pub(crate) use room_stops_dispatch::{BoxResult as RoomStopsResult, RoomStopsOperations};

use protocol::{
    route_web_command, validate_client_broadcast, BrowserProjectCommand, WebCommandRoute,
};

/// Shared state passed to the WS command dispatcher.
#[derive(Clone)]
pub struct WsState {
    pub session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    pub pty_mgr: Arc<Mutex<PtyManager>>,
    pub settings: SettingsState,
    pub broadcaster: WsBroadcaster,
    pub(crate) operations: Arc<dyn WebOperations>,
    pub(crate) desktop_events: Arc<dyn DesktopBroadcastEvents>,
}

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

pub(crate) use agent_update_dispatch::AgentUpdateOperations;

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

pub(crate) struct WebCommandsDispatcher {
    state: WsState,
}

impl WebCommandsDispatcher {
    pub(crate) fn new(state: WsState) -> Self {
        Self { state }
    }
}

impl super::command_port::WebCommandDispatcher for WebCommandsDispatcher {
    fn dispatch<'a>(
        &'a self,
        client: &'a WsClient,
        id: u64,
        cmd: &'a str,
        args: &'a Value,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
        Box::pin(async move {
            if let Some(result) = dispatch_ui_automation_command(
                self.state.operations.ui_automation_page(),
                client,
                cmd,
                args,
            ) {
                return command_reply(id, result);
            }
            dispatch(&self.state, id, cmd, args).await
        })
    }

    fn binary<'a>(&'a self, data: &'a [u8]) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(handle_binary_message(&self.state, data))
    }
}

pub(crate) const UI_AUTOMATION_NOT_ENABLED: &str = "automation_not_enabled";

/// The Questions page side of UI automation (#5921), answered by the host's page slot.
pub(crate) trait UiAutomationPageOperations: Send + Sync {
    fn ui_automation_enabled(&self) -> bool;
    fn ui_automation_page_ready(&self, page: &WsClient, window: Option<&str>)
        -> Result<(), String>;
    fn ui_automation_page_complete(&self, page: &WsClient, result: Value) -> Result<(), String>;
}

pub(crate) fn dispatch_ui_automation_command(
    page: Option<&dyn UiAutomationPageOperations>,
    client: &WsClient,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if !matches!(
        cmd,
        "ui_automation_enabled" | "ui_automation_frontend_ready" | "ui_automation_complete"
    ) {
        return None;
    }
    let page = page.filter(|p| client.authenticated() && p.ui_automation_enabled());
    if cmd == "ui_automation_enabled" {
        return Some(Ok(Value::Bool(page.is_some())));
    }
    let Some(page) = page else {
        return Some(Err(UI_AUTOMATION_NOT_ENABLED.into()));
    };
    let outcome = if cmd == "ui_automation_frontend_ready" {
        let window = match args.get("window") {
            None | Some(Value::Null) => None,
            Some(Value::String(window)) => Some(window.as_str()),
            _ => return Some(Err("invalid_window".into())),
        };
        page.ui_automation_page_ready(client, window)
    } else {
        let Some(result @ Value::Object(_)) = args.get("result") else {
            return Some(Err("invalid_result".into()));
        };
        page.ui_automation_page_complete(client, result.clone())
    };
    Some(outcome.map(|()| Value::Null))
}

/// Dispatch a WebSocket JSON command and return the result as JSON.
/// Format: { "id": N, "cmd": "`command_name`", "args": { ... } }
/// Returns: { "id": N, "result": ... } or { "id": N, "error": "..." }
pub async fn dispatch(state: &WsState, id: u64, cmd: &str, args: &Value) -> Value {
    command_reply(id, dispatch_inner(state, cmd, args).await)
}

fn command_reply(id: u64, result: Result<Value, String>) -> Value {
    match result {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(e) => json!({ "id": id, "error": e }),
    }
}

async fn dispatch_inner(state: &WsState, cmd: &str, args: &Value) -> Result<Value, String> {
    dispatch_with_target(state, cmd, args, None).await
}

async fn dispatch_with_target(
    state: &WsState,
    cmd: &str,
    args: &Value,
    target: Option<crate::config::settings::instance::SettingsFileTarget>,
) -> Result<Value, String> {
    let operations = state.operations.as_ref();
    if let Some(result) =
        dispatch_agent_update_command(operations, &state.settings, cmd, args).await
    {
        return result;
    }
    if let Some(result) =
        question_board_dispatch::dispatch_question_board_command(operations, cmd, args).await
    {
        return result;
    }
    if let Some(result) =
        room_stops_dispatch::dispatch_room_stops_command(operations, cmd, args).await
    {
        return result;
    }
    if operations
        .restore()
        .is_some_and(|restore| restore.0.load(std::sync::atomic::Ordering::SeqCst))
    {
        return Err("selectionCoordinatorBusy".to_string());
    }
    if let WebCommandRoute::BrowserProject(project_cmd) = route_web_command(cmd) {
        return dispatch_browser_project_command(state, project_cmd, args, target).await;
    }
    if let Some(result) = dispatch_configuration_command(state, cmd, args).await {
        return result;
    }
    if let Some(result) = session_dispatch::dispatch_session_command(state, cmd, args).await {
        return result;
    }

    match cmd {
        "get_project_color_palette" | "edit_project_color_palette" => {
            dispatch_project_palette(state, cmd, args, target).await
        }
        "task_get_snapshot" => task_snapshot_command(state, args).await,

        "task_get_snapshot_at" => {
            let root = require_str(args, "workgroupRoot")?;
            crate::commands::ac_discovery::task_snapshot_inner(
                &state.session_mgr,
                &state.settings,
                None,
                Some(&root),
            )
            .await
        }

        // --- PTY commands ---

        // pty_write is handled via binary frames, not JSON commands
        "pty_write" => pty_write_command(state, args).await,

        // --- Role templates ---
        "list_role_templates" => list_role_templates_command(state).await,

        "get_agency_templates_status" => operations.agency_status().await,
        "update_agency_templates" => operations.agency_update().await,

        // --- Screen replay for late-joining clients ---

        // --- Cross-window event broadcast (theme sync, etc.) ---
        "broadcast_event" => {
            let event = require_str(args, "event")?;
            let payload = args.get("payload").cloned().unwrap_or(json!(null));
            validate_client_broadcast(&event, &payload)?;
            broadcast_all(state.desktop_events.as_ref(), &state.broadcaster, &event, &payload);
            Ok(json!(null))
        }

        "list_detached_sessions" => {
            let detached = operations.detached();
            let set = detached.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(json!(set.iter().map(std::string::ToString::to_string).collect::<Vec<_>>()))
        }

        // --- Window commands (no-ops for web clients) ---
        // Browser-remote clients don't have Tauri windows; these all return null.
        // 0.8.0: `close_detached_terminal` removed; `ensure_terminal_window`
        // renamed to `focus_main_window`; `attach_terminal`, `list_detached_sessions`,
        // `set_detached_geometry` added (plan §R.5 / §A2.10).
        "detach_terminal"
        | "attach_terminal"
        | "set_detached_geometry"
        | "open_in_explorer"
        | "focus_main_window"
        | "open_external_url"
        // #943 - Browse is desktop-only: `open_external_url` above is already a
        // no-op here, so the submenu is hidden in web mode (`browseSupported()`
        // = isTauri) and this command has no consumer. A real arm would hand a
        // network client (a) an arbitrary-path existence oracle plus a `git.exe`
        // spawn per request, and (b) the repo's `origin`. Not worth it for a
        // feature that cannot run here. See §9 (Module W) for what it costs to
        // turn Browse on for web.
        | "git_remote_url" => Ok(json!(null)),

        // Home screen Markdown fetch is Tauri-only for v1; browser mode is
        // out of scope (issue #164 §Constraints). The frontend renders this
        // error in the Home view's error state.
        "fetch_home_markdown" => Err("Home is not available in browser mode".to_string()),

        // --- Repos ---
        "search_repos" => search_repos_command(state, args).await,

        // --- Debug ---
        "append_rail_diagnostic" => {
            crate::commands::config::append_rail_diagnostic(args.get("record").cloned())?;
            Ok(Value::Null)
        }
        "save_debug_logs" => {
            let content = require_str(args, "content")?;
            crate::debug_logs::save_debug_logs(crate::config::config_dir(), &content).await?;
            Ok(json!(null))
        }

        _ => Err(format!("Unknown command: {cmd}")),
    }
}

async fn dispatch_configuration_command(
    state: &WsState,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    match cmd {
        // --- Settings ---
        // #2133 - the server owns the config dir; a browser client is a remote view of it.

        // #965 - the rail is live in the browser client (`src/browser/App.tsx`
        // mounts `<SidebarApp embedded>`), so its collapse setter must be routed
        // or every rail header click hits the `Unknown command` fallback at the
        // bottom of this match. Same omission #859 had to fix for the profile
        // commands below. Symptom if unrouted: SILENT non-persistence, not a
        // console error - the frontend catch swallows the rejection.
        "set_rail_collapse"
        | "set_theme_light"
        | "get_agent_help"
        | "list_agent_file_sources"
        | "read_agent_file_source"
        | "save_agent_file_source"
        | "remember_agent_file_source"
        | "get_settings"
        | "update_settings"
        | "save_settings_draft"
        | "set_terminal_snapshots_enabled" => {
            Some(settings_dispatch::dispatch_settings_command(state, cmd, args).await)
        }

        "move_coding_agent"
        | "reorder_coding_agent"
        | "resolve_coding_agent_profile"
        | "set_agent_default_profile"
        | "set_instance_profile_override"
        | "preview_coding_agent_profile_selection"
        | "apply_coding_agent_profile_selection"
        | "preview_selection_lock_removal"
        | "apply_selection_lock_removal"
        | "get_replica_selection_default"
        | "set_replica_selection_default" => {
            Some(coding_agent_dispatch::dispatch_coding_agent_command(state, cmd, args).await)
        }

        "list_preflight_test_targets" => Some(list_preflight_targets(state, args).await),
        "describe_preflight_target" => Some(describe_preflight(state, args).await),
        "start_preflight_test" => Some(start_preflight(state, args).await),
        "get_preflight_test" => Some(preflight_run(state, args, get_preflight_test_inner)),
        "cancel_preflight_test" => Some(preflight_run(state, args, cancel_preflight_test_inner)),

        _ => None,
    }
}

fn preflight_deps(state: &WsState) -> Result<PreflightTestDeps, String> {
    Ok(PreflightTestDeps {
        settings: state.settings.clone(),
        session_mgr: state.session_mgr.clone(),
        pty_mgr: state.pty_mgr.clone(),
        state: state
            .operations
            .preflight_state()
            .ok_or_else(|| "Preflight tests are unavailable.".to_string())?,
    })
}

fn profile_letter(args: &Value) -> Option<String> {
    args.get("profileLetter")
        .and_then(Value::as_str)
        .map(String::from)
}

/// #3832 - omitted or null means the saved chain; any other shape must decode exactly.
fn preflight_draft(args: &Value) -> Result<Option<PreflightTestDraft>, String> {
    match args.get("draft") {
        None | Some(Value::Null) => Ok(None),
        Some(_) => require_json(args, "draft").map(Some),
    }
}

async fn list_preflight_targets(state: &WsState, args: &Value) -> Result<Value, String> {
    let deps = preflight_deps(state)?;
    let agent_id = require_str(args, "agentId")?;
    let replica_paths: Vec<String> = require_json(args, "replicaPaths")?;
    let targets = list_preflight_test_targets_inner(&deps, agent_id, replica_paths).await?;
    serde_json::to_value(targets).map_err(|e| e.to_string())
}

async fn describe_preflight(state: &WsState, args: &Value) -> Result<Value, String> {
    let deps = preflight_deps(state)?;
    let (agent_id, replica_path) = (
        require_str(args, "agentId")?,
        require_str(args, "replicaPath")?,
    );
    let draft = preflight_draft(args)?;
    let letter = profile_letter(args);
    let description =
        describe_preflight_target_inner(&deps, agent_id, letter, replica_path, draft).await?;
    serde_json::to_value(description).map_err(|e| e.to_string())
}

async fn start_preflight(state: &WsState, args: &Value) -> Result<Value, String> {
    let deps = preflight_deps(state)?;
    let (agent_id, replica_path) = (
        require_str(args, "agentId")?,
        require_str(args, "replicaPath")?,
    );
    let revision = require_str(args, "settingsRevision")?;
    let (draft, letter) = (preflight_draft(args)?, profile_letter(args));
    let run_id =
        start_preflight_test_inner(deps, agent_id, letter, replica_path, revision, draft).await?;
    serde_json::to_value(run_id).map_err(|e| e.to_string())
}

fn preflight_run(
    state: &WsState,
    args: &Value,
    read: fn(&PreflightState, &str) -> Result<PreflightTestSnapshot, String>,
) -> Result<Value, String> {
    let preflight = preflight_deps(state)?.state;
    let snapshot = read(&preflight, &require_str(args, "runId")?)?;
    serde_json::to_value(snapshot).map_err(|e| e.to_string())
}

async fn pty_write_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let operations = state.operations.as_ref();
    let session_id = require_str(args, "sessionId")?;
    let uuid = Uuid::parse_str(&session_id).map_err(|e| e.to_string())?;
    let data: Vec<u8> = args
        .get("data")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().map(|n| n as u8))
                .collect()
        })
        .unwrap_or_default();
    let permit = crate::pty::manager::PtyManager::acquire_input_writer(&state.pty_mgr, uuid)
        .await
        .map_err(|error| error.to_string())?;
    if operations
        .purge_guard()
        .is_some_and(|guard| guard.blocks_session(uuid))
    {
        return Err("purge-room in progress for this session; input rejected".to_string());
    }
    crate::pty::manager::PtyManager::write_with_permit(&permit, &data)
        .map_err(|error| error.to_string())?;
    operations
        .mark_successful_pty_write_busy(uuid, data.len())
        .await;
    drop(permit);
    // #552 web UI input is a real user message (resets badge + silence).
    operations.note_user_message_to_session(uuid, &data).await;
    Ok(json!(null))
}

async fn dispatch_project_palette(
    state: &WsState,
    cmd: &str,
    args: &Value,
    target: Option<crate::config::settings::instance::SettingsFileTarget>,
) -> Result<Value, String> {
    use crate::commands::project_settings::{
        edit_project_color_palette_inner, get_project_color_palette_inner, palette_updated,
    };
    let (result, changed) = if cmd == "get_project_color_palette" {
        get_project_color_palette_inner(&state.settings, target).await?
    } else {
        edit_project_color_palette_inner(
            &state.settings,
            target,
            require_json(args, "action")?,
            require_json(args, "color")?,
        )
        .await?
    };
    palette_updated(state.desktop_events.as_ref(), &state.broadcaster, changed);
    Ok(json!(result))
}

async fn get_project_color_value(
    state: &WsState,
    args: &Value,
    target: Option<crate::config::settings::instance::SettingsFileTarget>,
) -> Result<Value, String> {
    let path = require_str(args, "path")?;
    let (result, changed) =
        crate::commands::project_settings::get_project_color_inner(&state.settings, &path, target)
            .await?;
    crate::commands::project_settings::palette_updated(
        state.desktop_events.as_ref(),
        &state.broadcaster,
        changed,
    );
    Ok(json!(result))
}

async fn dispatch_browser_project_command(
    state: &WsState,
    cmd: BrowserProjectCommand,
    args: &Value,
    target: Option<crate::config::settings::instance::SettingsFileTarget>,
) -> Result<Value, String> {
    let operations = state.operations.as_ref();
    match cmd {
        BrowserProjectCommand::CheckProjectPath => {
            let path = require_str(args, "path")?;
            Ok(json!(
                crate::commands::ac_discovery::check_project_path_inner(&path)
            ))
        }

        BrowserProjectCommand::DiscoverProject => {
            let path = require_str(args, "path")?;
            let result = operations
                .discover_project(&state.session_mgr, &path, &state.settings)
                .await?;

            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        BrowserProjectCommand::GetProjectFileDifference => {
            project_file_difference_value(args).await
        }

        BrowserProjectCommand::GetProjectColor => {
            get_project_color_value(state, args, target).await
        }

        BrowserProjectCommand::SetProjectColor => {
            use crate::commands::project_settings::{
                project_color_updated_payload, set_project_color_inner, PROJECT_COLOR_UPDATED_EVENT,
            };
            let path = require_str(args, "path")?;
            let color = require_json(args, "color")?;
            let result = set_project_color_inner(&state.settings, &path, color, target).await?;
            let payload = project_color_updated_payload(&path, &result);
            broadcast_all(
                state.desktop_events.as_ref(),
                &state.broadcaster,
                PROJECT_COLOR_UPDATED_EVENT,
                &payload,
            );
            Ok(json!(result))
        }

        BrowserProjectCommand::GetProjectGroups => {
            let path = require_str(args, "path")?;
            let result = crate::commands::project_settings::get_project_groups_inner(&path)?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        BrowserProjectCommand::UpdateProjectGroups => {
            let path = require_str(args, "path")?;
            let config: crate::config::project_settings::WorkgroupGroupsConfig =
                require_json(args, "config")?;
            let result =
                crate::commands::project_settings::update_project_groups_inner(&path, config)?;
            let payload =
                crate::commands::project_settings::project_groups_updated_payload(&path, &result);
            broadcast_all(
                state.desktop_events.as_ref(),
                &state.broadcaster,
                crate::commands::project_settings::PROJECT_GROUPS_UPDATED_EVENT,
                &payload,
            );
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        BrowserProjectCommand::OpenProject => {
            let path = require_str(args, "path")?;
            let result = operations.open_project(&state.settings, &path).await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        BrowserProjectCommand::RemoveProject => {
            let path = require_str(args, "path")?;
            operations.remove_project(&state.settings, &path).await?;
            Ok(json!(null))
        }

        BrowserProjectCommand::ArchiveProject => {
            let path = require_str(args, "path")?;
            operations
                .archive_project(&state.settings, &state.session_mgr, &state.pty_mgr, &path)
                .await?;
            Ok(json!(null))
        }

        BrowserProjectCommand::UnarchiveProject => {
            let path = require_str(args, "path")?;
            let result = operations.unarchive_project(&state.settings, &path).await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }

        BrowserProjectCommand::ListArchivedProjects => {
            let result =
                crate::commands::ac_discovery::list_archived_projects_inner(&state.settings)
                    .await?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
    }
}

// --- Arg helpers ---

/// Same helper as the Tauri command; a failed read is `{count: null}`, not an error.
async fn project_file_difference_value(args: &Value) -> Result<Value, String> {
    let path = require_str(args, "path")?;
    let result = crate::commands::ac_discovery::get_project_file_difference_inner(&path).await;
    serde_json::to_value(result).map_err(|e| e.to_string())
}

/// Handle a binary PTY write from a WS client.
/// Format: [36 bytes UUID ASCII][raw PTY input bytes]
async fn handle_binary_message(state: &WsState, data: &[u8]) {
    let operations = state.operations.as_ref();
    if data.len() < 36 {
        return;
    }

    let session_id_str = match std::str::from_utf8(&data[..36]) {
        Ok(s) => s.trim(),
        Err(_) => return,
    };

    let uuid = match uuid::Uuid::parse_str(session_id_str) {
        Ok(u) => u,
        Err(_) => return,
    };

    let pty_data = &data[36..];
    let write_result =
        match crate::pty::manager::PtyManager::acquire_input_writer(&state.pty_mgr, uuid).await {
            Ok(permit) => {
                if operations
                    .purge_guard()
                    .is_some_and(|guard| guard.blocks_session(uuid))
                {
                    return;
                }
                let result = crate::pty::manager::PtyManager::write_with_permit(&permit, pty_data);
                if result.is_ok() {
                    operations
                        .mark_successful_pty_write_busy(uuid, pty_data.len())
                        .await;
                }
                result
            }
            Err(error) => Err(error),
        };
    if !binary_pty_write_succeeded(write_result, uuid) {
        return;
    }

    // #552 web UI keystrokes (binary frame) are the real web input path and a
    // genuine user message: reset the badge clock + auto-close silence.
    operations
        .note_user_message_to_session(uuid, pty_data)
        .await;
}

pub(crate) fn binary_pty_write_succeeded(
    result: Result<(), crate::errors::AppError>,
    uuid: uuid::Uuid,
) -> bool {
    match result {
        Ok(()) => true,
        Err(err) => {
            log::warn!("[web-server] PTY binary write failed for session {uuid}: {err}");
            false
        }
    }
}

async fn task_snapshot_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let id = require_str(args, "sessionId")?;
    crate::commands::ac_discovery::task_snapshot_inner(
        &state.session_mgr,
        &state.settings,
        Some(&id),
        None,
    )
    .await
}

async fn list_role_templates_command(state: &WsState) -> Result<Value, String> {
    let snapshot = state.settings.read().await.clone();
    match crate::config::config_dir() {
        Some(config_dir) => serde_json::to_value(
            crate::commands::role_templates::collect_role_templates(&snapshot, &config_dir),
        )
        .map_err(|e| e.to_string()),
        None => {
            log::warn!(
                "[role-templates] could not resolve config dir; returning no role templates"
            );
            Ok(json!([]))
        }
    }
}

async fn search_repos_command(state: &WsState, args: &Value) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let cfg = state.settings.read().await;
    let repo_paths = cfg.project_paths.clone();
    drop(cfg);

    let results = crate::repos::search_repositories(&repo_paths, &query);
    serde_json::to_value(results).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
