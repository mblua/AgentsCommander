//! Embedded web server: `axum` router, WebSocket event broadcast, auth and
//! the command port for the browser client.

pub mod auth;
pub(crate) mod automation_page;
pub mod broadcast;
pub(crate) mod command_port;
pub(crate) mod commands;
mod embedded;
pub(crate) mod event_broadcast;

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Query, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use tokio_util::sync::CancellationToken;
use tower_http::services::ServeDir;

pub use crate::web_server::StartServerError;
pub(super) use crate::web_server::{WebSocketAdmission, WebSocketAdmissionGuard};

use crate::session::manager::SessionManager;
use crate::web_server::ServerTask;

use self::auth::WebAccessToken;
use self::broadcast::{WsBroadcaster, WsClient};
use self::command_port::WebCommandDispatcher;

/// Shared state for the axum server.
#[derive(Clone)]
struct AppState {
    web_token: Arc<WebAccessToken>,
    session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    broadcaster: WsBroadcaster,
    dispatcher: Arc<dyn WebCommandDispatcher>,
    admission: Arc<WebSocketAdmission>,
    generation_token: CancellationToken,
}

#[derive(Clone)]
struct WebSocketConnectionContext {
    broadcaster: WsBroadcaster,
    dispatcher: Arc<dyn WebCommandDispatcher>,
    admission: Arc<WebSocketAdmission>,
    generation_token: CancellationToken,
}

fn acquire_websocket_upgrade_guard(
    admission: &WebSocketAdmission,
) -> Result<WebSocketAdmissionGuard, axum::http::StatusCode> {
    admission
        .try_acquire()
        .ok_or(axum::http::StatusCode::SERVICE_UNAVAILABLE)
}

/// Start the embedded HTTP/WebSocket server.
/// Called from Tauri's `setup()`, runs on the same tokio runtime.
// Wired by a single setup() call with all shared state already in scope; an
// args struct would just rename the same fields.
#[allow(
    clippy::too_many_arguments,
    reason = "server start needs bind, port, token, managers and spawn hook"
)]
pub(super) async fn start_server<F>(
    bind: String,
    port: u16,
    web_token: Arc<WebAccessToken>,
    session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    dispatcher: Arc<dyn WebCommandDispatcher>,
    broadcaster: WsBroadcaster,
    resource_dir: Option<std::path::PathBuf>,
    admission: Arc<WebSocketAdmission>,
    generation_token: CancellationToken,
    shutdown: crate::shutdown::ShutdownSignal,
    spawn_server: F,
) -> Result<ServerTask, StartServerError>
where
    F: FnOnce(Pin<Box<dyn Future<Output = ()> + Send + 'static>>) -> ServerTask,
{
    // Resolve the static file location before constructing the router.
    let dist_path = resolve_dist_path(resource_dir);

    let app = build_router(
        web_token,
        session_mgr,
        dispatcher,
        broadcaster,
        admission,
        generation_token.clone(),
        dist_path,
    );

    // El turbofish es OBLIGATORIO: map_err se interpone entre parse() y el `?`,
    // asi que anotar el `let` no alcanza para inferir el target del parse y
    // rustc emite E0282 (plan 5.2.2 afirmaba lo contrario).
    let addr = format!("{bind}:{port}")
        .parse::<SocketAddr>()
        .map_err(|e| StartServerError::InvalidAddr {
            bind: bind.clone(),
            port,
            detail: e.to_string(),
        })?;

    let listener =
        tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| StartServerError::BindFailed {
                bind: bind.clone(),
                addr,
                detail: e.to_string(),
            })?;

    log::info!("[web-server] Listening on http://{addr}");
    log::info!("[web-server] Listening on http://{addr}");

    Ok(spawn_server_on_listener(
        listener,
        app,
        generation_token,
        shutdown,
        spawn_server,
    ))
}

pub(super) fn build_router(
    web_token: Arc<WebAccessToken>,
    session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    dispatcher: Arc<dyn WebCommandDispatcher>,
    broadcaster: WsBroadcaster,
    admission: Arc<WebSocketAdmission>,
    generation_token: CancellationToken,
    dist_path: Option<std::path::PathBuf>,
) -> Router {
    let access = Arc::new(HttpAccess {
        token: web_token.clone(),
        cookie_name: format!("sid_{}", uuid::Uuid::new_v4().simple()),
        cookie_value: WebAccessToken::new(uuid::Uuid::new_v4().to_string()),
    });
    let state = AppState {
        web_token,
        session_mgr,
        broadcaster,
        dispatcher,
        admission,
        generation_token,
    };
    let mut app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/api/sessions", get(api_sessions_handler))
        .with_state(state);

    #[cfg(has_embedded_dist)]
    {
        if prefer_embedded_dist() {
            log::info!("[web-server] Serving static files from embedded dist");
            app = app.fallback(embedded::embedded_static_handler);
        } else if let Some(path) = dist_path {
            log::info!("[web-server] Serving static files from {:?}", path);
            app = app.fallback_service(ServeDir::new(path).append_index_html_on_directories(true));
        } else {
            log::warn!("[web-server] No dist/ directory found; static file serving disabled");
        }
    }

    #[cfg(not(has_embedded_dist))]
    {
        if let Some(path) = dist_path {
            log::info!("[web-server] Serving static files from {path:?}");
            app = app.fallback_service(ServeDir::new(path).append_index_html_on_directories(true));
        } else {
            log::warn!("[web-server] No dist/ directory found; static file serving disabled");
        }
    }

    Router::new()
        .fallback_service(app)
        .layer(from_fn_with_state(access, authorize))
}

struct HttpAccess {
    token: Arc<WebAccessToken>,
    cookie_name: String,
    cookie_value: WebAccessToken,
}

const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");

fn rejected() -> Response {
    (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, PRIVATE)]).into_response()
}

impl HttpAccess {
    fn valid_cookie(&self, headers: &HeaderMap) -> bool {
        let mut found = false;
        for field in headers.get_all(header::COOKIE) {
            let Ok(cookies) = field.to_str() else {
                return false;
            };
            for pair in cookies.split(';') {
                let Some((name, value)) = pair.trim().split_once('=') else {
                    return false;
                };
                if name.trim() == self.cookie_name {
                    if found || !self.cookie_value.matches(value.trim()) {
                        return false;
                    }
                    found = true;
                }
            }
        }
        found
    }

    // None denies access. Only an explicit static GET may issue a cookie.
    fn issue_cookie(&self, request: &axum::extract::Request) -> Option<bool> {
        let uri = request.uri();
        let dynamic = matches!(uri.path(), "/ws" | "/api/sessions");
        let key = if dynamic { "token" } else { "remoteToken" };
        let Query(params) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
        let mut credentials = params.iter().filter(|(name, _)| name == key);
        if let Some((_, value)) = credentials.next() {
            if credentials.next().is_some() || value.is_empty() || !self.token.matches(value) {
                return None;
            }
            return Some(!dynamic && request.method() == Method::GET);
        }
        (!dynamic
            && matches!(*request.method(), Method::GET | Method::HEAD)
            && self.valid_cookie(request.headers()))
        .then_some(false)
    }
}

async fn authorize(
    State(access): State<Arc<HttpAccess>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(issue) = access.issue_cookie(&request) else {
        return rejected();
    };
    let mut response = next.run(request).await;
    let status = response.status();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, PRIVATE);
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if issue && (status.is_success() || status == StatusCode::NOT_MODIFIED) {
        let cookie = format!(
            "{}={}; Path=/; HttpOnly; SameSite=Strict",
            access.cookie_name,
            access.cookie_value.value()
        );
        headers.insert(
            header::SET_COOKIE,
            HeaderValue::from_str(&cookie).expect("UUID cookie"),
        );
    }
    response
}

pub(super) fn spawn_server_on_listener<F>(
    listener: tokio::net::TcpListener,
    app: Router,
    generation_token: CancellationToken,
    shutdown: crate::shutdown::ShutdownSignal,
    spawn_server: F,
) -> ServerTask
where
    F: FnOnce(Pin<Box<dyn Future<Output = ()> + Send + 'static>>) -> ServerTask,
{
    spawn_server(Box::pin(async move {
        let global_token = shutdown.token().clone();
        let generation_for_shutdown = generation_token.clone();
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                tokio::select! {
                    () = generation_token.cancelled() => {
                        log::info!("[web-server] Generation stop received, stopping listener");
                    }
                    () = global_token.cancelled() => {
                        generation_for_shutdown.cancel();
                        log::info!("[web-server] Global shutdown received, stopping listener");
                    }
                }
            })
            .await
        {
            log::error!("[web-server] server error: {e}");
        }
    }))
}

/// WebSocket upgrade handler with token validation.
async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    let authenticated = state
        .web_token
        .matches(params.get("token").map_or("", String::as_str));
    if !authenticated {
        return rejected();
    }

    let connection_guard = match acquire_websocket_upgrade_guard(&state.admission) {
        Ok(guard) => guard,
        Err(status) => return (status, "Web server is stopping").into_response(),
    };
    let context = WebSocketConnectionContext {
        broadcaster: state.broadcaster,
        dispatcher: state.dispatcher,
        admission: state.admission,
        generation_token: state.generation_token,
    };

    ws.on_upgrade(move |socket| {
        handle_ws_connection(socket, context, connection_guard, authenticated)
    })
}

/// Public session view for the HTTP API, omits sensitive fields like `token`.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiSessionView {
    id: String,
    name: String,
    working_directory: String,
    status: crate::session::session::SessionStatus,
    waiting_for_input: bool,
    created_at: String,
    shell: String,
    git_branch: Option<String>,
    last_prompt: Option<String>,
}

/// HTTP GET /api/sessions, returns JSON array of all sessions.
async fn api_sessions_handler(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if !state
        .web_token
        .matches(params.get("token").map_or("", String::as_str))
    {
        return rejected();
    }

    let mgr = state.session_mgr.read().await;
    let sessions = mgr.list_sessions().await;

    // Project to public view (no token) and apply optional status filter
    let status_filter = params.get("status").map(|s| s.to_lowercase());
    let views: Vec<ApiSessionView> = sessions
        .into_iter()
        .filter(|s| {
            if let Some(ref filter) = status_filter {
                let s_status = match &s.status {
                    crate::session::session::SessionStatus::Active => "active",
                    crate::session::session::SessionStatus::Running => "running",
                    crate::session::session::SessionStatus::Idle => "idle",
                    crate::session::session::SessionStatus::Exited(_) => "exited",
                };
                s_status == filter.as_str()
            } else {
                true
            }
        })
        .map(|s| ApiSessionView {
            id: s.id,
            name: s.name,
            working_directory: s.working_directory,
            status: s.status,
            waiting_for_input: s.waiting_for_input,
            created_at: s.created_at,
            shell: s.shell,
            // Back-compat: present each repo as "<label>/<branch>" (or bare label when
            // branch unknown), joined with ", ". Comma, not newline, so single-line
            // JSON clients don't truncate.
            git_branch: if s.git_repos.is_empty() {
                None
            } else {
                Some(
                    s.git_repos
                        .iter()
                        .map(|r| match &r.branch {
                            Some(b) => format!("{}/{}", r.label, b),
                            None => r.label.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            },
            last_prompt: s.last_prompt,
        })
        .collect();

    Json(views).into_response()
}

/// Handle an authenticated WebSocket connection.
async fn handle_ws_connection(
    socket: WebSocket,
    context: WebSocketConnectionContext,
    connection_guard: WebSocketAdmissionGuard,
    authenticated: bool,
) {
    let (mut ws_sender, mut ws_receiver) = socket.split();
    let connection_token = context.generation_token.child_token();

    // Subscribe to broadcasts
    let (client, mut broadcast_rx) = context.broadcaster.subscribe_client(authenticated);

    // Forward broadcasts to this client
    let send_token = connection_token.clone();
    let send_task = tokio::spawn(async move {
        loop {
            let msg = tokio::select! {
                () = send_token.cancelled() => break,
                msg = broadcast_rx.recv() => match msg {
                    Some(msg) => msg,
                    None => break,
                },
            };
            let ws_msg = match msg {
                broadcast::WsOutMsg::Text(text) => Message::Text(text.into()),
                broadcast::WsOutMsg::Binary(data) => Message::Binary(data.into()),
            };
            let send = SinkExt::send(&mut ws_sender, ws_msg);
            tokio::pin!(send);
            tokio::select! {
                () = send_token.cancelled() => break,
                result = &mut send => {
                    if result.is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Read commands from client
    let recv_token = connection_token.clone();
    let recv_context = context.clone();
    let recv_task = tokio::spawn(async move {
        loop {
            let next = tokio::select! {
                () = recv_token.cancelled() => break,
                next = StreamExt::next(&mut ws_receiver) => next,
            };
            let Some(Ok(msg)) = next else {
                break;
            };
            if !handle_ws_frame(&recv_context, &client, msg).await {
                break;
            }
        }
    });

    reap_websocket_halves(send_task, recv_task, connection_token, connection_guard).await;
}

async fn handle_ws_frame(
    context: &WebSocketConnectionContext,
    client: &WsClient,
    msg: Message,
) -> bool {
    match msg {
        Message::Text(text) => {
            run_admitted_websocket_frame(&context.admission, || {
                handle_text_message(context, client, &text)
            })
            .await
        }
        Message::Binary(data) => {
            run_admitted_websocket_frame(&context.admission, || context.dispatcher.binary(&data))
                .await
        }
        Message::Close(_) => false,
        _ => true,
    }
}

async fn reap_websocket_halves(
    mut send_task: tokio::task::JoinHandle<()>,
    mut recv_task: tokio::task::JoinHandle<()>,
    connection_token: CancellationToken,
    _connection_guard: WebSocketAdmissionGuard,
) {
    // Wait for either half, cooperatively cancel I/O in the other, and reap it.
    // An admitted handler does not select on the token, so it always completes.
    let send_finished = tokio::select! {
        _ = &mut send_task => {
            true
        }
        _ = &mut recv_task => {
            false
        }
    };
    connection_token.cancel();
    if send_finished {
        let _ = recv_task.await;
    } else {
        let _ = send_task.await;
    }
}

async fn run_admitted_websocket_frame<F, Fut>(admission: &WebSocketAdmission, handler: F) -> bool
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let Some(_frame_guard) = admission.try_acquire() else {
        return false;
    };
    handler().await;
    true
}

/// Handle a JSON text command from a WS client.
async fn handle_text_message(state: &WebSocketConnectionContext, client: &WsClient, text: &str) {
    let parsed: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return,
    };

    let id = parsed
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let cmd = match parsed.get("cmd").and_then(|v| v.as_str()) {
        Some(c) => c,
        None => return,
    };
    let args = parsed.get("args").cloned().unwrap_or(serde_json::json!({}));

    let response = state.dispatcher.dispatch(client, id, cmd, &args).await;

    // Replies go only to the requesting connection (#5921). A reply that does not fit
    // drops the connection (WsClient::send_event); the client rejects its pending calls
    // when the socket closes.
    let _ = client.send_event(
        "__cmd_response",
        &serde_json::json!({"id":id,"data":response}),
    );
}

#[cfg(has_embedded_dist)]
fn prefer_embedded_dist() -> bool {
    crate::config::profile::BUILD_PROFILE != "dev"
}

/// Resolve the dist/ directory for static file serving.
fn resolve_dist_path(resource_dir: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    // 1. Tauri resource dir (production NSIS bundle)
    if let Some(resource_dir) = resource_dir {
        let dist = resource_dir.join("dist");
        if crate::filesystem::directories::web_dist_candidate_is_directory(&dist) {
            log::info!("[web-server] Found dist via resource_dir: {dist:?}");
            return Some(dist);
        }
    }

    // 2. Relative to executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dist = parent.join("dist");
            if crate::filesystem::directories::web_dist_candidate_is_directory(&dist) {
                log::info!("[web-server] Found dist next to exe: {dist:?}");
                return Some(dist);
            }
            // Dev mode: target/debug/exe to project root/dist.
            if let Some(grandparent) = parent.parent() {
                let dist = grandparent.join("dist");
                if crate::filesystem::directories::web_dist_candidate_is_directory(&dist) {
                    return Some(dist);
                }
                if let Some(ggparent) = grandparent.parent() {
                    let dist = ggparent.join("dist");
                    if crate::filesystem::directories::web_dist_candidate_is_directory(&dist) {
                        return Some(dist);
                    }
                }
            }
        }
    }

    // 3. CWD fallbacks (dev mode)
    for path in &["dist", "../dist"] {
        let p = std::path::PathBuf::from(path);
        if crate::filesystem::directories::web_dist_candidate_is_directory(&p) {
            return Some(crate::filesystem::directories::resolve_web_dist_candidate(
                p,
            ));
        }
    }

    None
}

#[cfg(test)]
mod tests;
