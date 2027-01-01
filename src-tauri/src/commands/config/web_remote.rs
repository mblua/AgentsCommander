//! Web remote browser URL resolution and desktop-only Tauri commands.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use tauri::{Manager, State};

use crate::config::settings::{load_settings, AppSettings, SettingsState};
use crate::network::OutboundNetwork;
use crate::process::tailscale::{matching_serve_https_port, probe_tailscale, TailscaleObservation};
use crate::telegram::types::TelegramBotConfig;
use crate::web::auth::WebAccessToken;
use crate::web_server::{
    classify_virtual_interface, enumerate_host_interface_addrs, local_browser_base_url,
    parse_bind_ip, WebServerHandle, WebServerLifecycle, WebServerLifecycleSnapshot,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WebRemoteTailscaleState {
    ServeActive,
    DirectReachable,
    NeedsServe,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebRemoteAccessInfo {
    pub display_url: String,
    pub tailscale_state: WebRemoteTailscaleState,
    pub serve_command: Option<String>,
    pub serve_requires_loopback_bind: bool,
    pub bind: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebRemoteTelegramSendResult {
    pub sent: usize,
    pub failed: usize,
    pub skipped: usize,
}

struct AuthorizedWebUrl {
    url: String,
    token: String,
}

struct TelegramDeliveryDeps<LoadSettings, ReadToken, Probe, ListIfaces, SendMessage> {
    load_settings: LoadSettings,
    read_token: ReadToken,
    probe: Probe,
    list_interfaces: ListIfaces,
    send_message: SendMessage,
}

pub(crate) fn resolve_web_remote_access(
    bind: &str,
    port: u16,
    observation: Option<&TailscaleObservation>,
) -> Result<WebRemoteAccessInfo, String> {
    let bind_ip = parse_bind_ip(bind)?;
    let local_base = local_browser_base_url(bind, port)?;

    let Some(obs) = observation else {
        return Ok(WebRemoteAccessInfo {
            display_url: local_base,
            tailscale_state: WebRemoteTailscaleState::Unavailable,
            serve_command: None,
            serve_requires_loopback_bind: false,
            bind: bind.to_string(),
            port,
        });
    };

    if let Some(serve_port) =
        matching_serve_https_port(&obs.https_serve_entries, &obs.tailscale_ips, bind, port)
    {
        let display_url = if serve_port == 443 {
            format!("https://{}", obs.dns_name)
        } else {
            format!("https://{}:{serve_port}", obs.dns_name)
        };
        return Ok(WebRemoteAccessInfo {
            display_url,
            tailscale_state: WebRemoteTailscaleState::ServeActive,
            serve_command: None,
            serve_requires_loopback_bind: false,
            bind: bind.to_string(),
            port,
        });
    }

    if bind_ip.is_unspecified() || obs.tailscale_ips.contains(&bind_ip) {
        return Ok(WebRemoteAccessInfo {
            display_url: format!("http://{}:{port}", obs.dns_name),
            tailscale_state: WebRemoteTailscaleState::DirectReachable,
            serve_command: None,
            serve_requires_loopback_bind: false,
            bind: bind.to_string(),
            port,
        });
    }

    Ok(WebRemoteAccessInfo {
        display_url: local_base,
        tailscale_state: WebRemoteTailscaleState::NeedsServe,
        serve_command: Some(format!("tailscale serve --bg {port}")),
        serve_requires_loopback_bind: bind_ip != IpAddr::V4(Ipv4Addr::LOCALHOST),
        bind: bind.to_string(),
        port,
    })
}

fn degraded_display_url(bind: &str, port: u16) -> String {
    let already_bracketed = bind.starts_with('[') && bind.ends_with(']');
    if bind.contains(':') && !already_bracketed {
        format!("http://[{bind}]:{port}")
    } else {
        format!("http://{bind}:{port}")
    }
}

pub(crate) fn display_access_info_for_settings(
    bind: &str,
    port: u16,
    observation: Option<&TailscaleObservation>,
) -> WebRemoteAccessInfo {
    match resolve_web_remote_access(bind, port, observation) {
        Ok(info) => info,
        Err(_err) => WebRemoteAccessInfo {
            display_url: degraded_display_url(bind, port),
            tailscale_state: WebRemoteTailscaleState::Unavailable,
            serve_command: None,
            serve_requires_loopback_bind: false,
            bind: bind.to_string(),
            port,
        },
    }
}

fn redact_remote_token_params(input: &str) -> String {
    const PREFIX: &str = "remoteToken=";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(PREFIX) {
        let after_prefix = pos + PREFIX.len();
        out.push_str(&rest[..after_prefix]);
        out.push_str("[REDACTED]");
        let value_and_tail = &rest[after_prefix..];
        let end = value_and_tail
            .find(|ch: char| ch == '&' || ch.is_whitespace() || ch == '"' || ch == '\'')
            .unwrap_or(value_and_tail.len());
        rest = &value_and_tail[end..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn redact_web_remote_error(detail: &str, url: &str, token: &str) -> String {
    let mut redacted = detail.to_string();
    if !url.is_empty() {
        redacted = redacted.replace(url, "[REDACTED]");
    }
    if !token.is_empty() {
        redacted = redacted.replace(token, "[REDACTED]");
    }
    redact_remote_token_params(&redacted)
}

pub(crate) fn ensure_web_remote_open_allowed(
    settings: &AppSettings,
    ws_handle: &WebServerHandle,
) -> Result<WebServerLifecycleSnapshot, String> {
    if !settings.web_server_enabled {
        return Err("Web server is not enabled".into());
    }

    let snapshot = ws_handle.snapshot();
    if snapshot.lifecycle != WebServerLifecycle::Running
        || snapshot.endpoint.as_ref()
            != Some(&(settings.web_server_bind.clone(), settings.web_server_port))
    {
        return Err("Web server is not owned by this app process".into());
    }

    Ok(snapshot)
}

async fn authorized_web_browser_url_with<LoadSettings, ReadToken, Probe, ProbeFut>(
    ws_handle: &WebServerHandle,
    mut load_settings: LoadSettings,
    read_token: ReadToken,
    probe: Probe,
) -> Result<AuthorizedWebUrl, String>
where
    LoadSettings: FnMut() -> AppSettings,
    ReadToken: FnOnce() -> Result<String, String>,
    Probe: FnOnce() -> ProbeFut,
    ProbeFut: Future<Output = Option<TailscaleObservation>>,
{
    let settings = load_settings();
    let authorized = ensure_web_remote_open_allowed(&settings, ws_handle)?;
    let token = read_token()?;
    let trimmed_token = token.trim().to_string();
    let (bind, port) = authorized
        .endpoint
        .as_ref()
        .ok_or_else(|| "Web server is not owned by this app process".to_string())?;
    let observation = probe().await;
    let access = resolve_web_remote_access(bind, *port, observation.as_ref())?;

    let current_settings = load_settings();
    let revalidated = ensure_web_remote_open_allowed(&current_settings, ws_handle)?;
    if revalidated != authorized {
        return Err("Web server is not owned by this app process".into());
    }

    Ok(AuthorizedWebUrl {
        url: format!(
            "{}/?window=browser&remoteToken={trimmed_token}",
            access.display_url
        ),
        token: trimmed_token,
    })
}

async fn open_web_remote_with<LoadSettings, ReadToken, Probe, ProbeFut, OpenFn>(
    ws_handle: &WebServerHandle,
    load_settings: LoadSettings,
    read_token: ReadToken,
    probe: Probe,
    open_url: OpenFn,
) -> Result<(), String>
where
    LoadSettings: FnMut() -> AppSettings,
    ReadToken: FnOnce() -> Result<String, String>,
    Probe: FnOnce() -> ProbeFut,
    ProbeFut: Future<Output = Option<TailscaleObservation>>,
    OpenFn: FnOnce(&str) -> Result<(), String>,
{
    let authorized =
        authorized_web_browser_url_with(ws_handle, load_settings, read_token, probe).await?;
    open_url(&authorized.url).map_err(|err| {
        format!(
            "Failed to open browser: {}",
            redact_web_remote_error(&err, &authorized.url, &authorized.token)
        )
    })
}

async fn copy_web_remote_url_with<LoadSettings, ReadToken, Probe, ProbeFut, CopyFn>(
    ws_handle: &WebServerHandle,
    load_settings: LoadSettings,
    read_token: ReadToken,
    probe: Probe,
    copy_url: CopyFn,
) -> Result<(), String>
where
    LoadSettings: FnMut() -> AppSettings,
    ReadToken: FnOnce() -> Result<String, String>,
    Probe: FnOnce() -> ProbeFut,
    ProbeFut: Future<Output = Option<TailscaleObservation>>,
    CopyFn: FnOnce(&str) -> Result<(), String>,
{
    let authorized =
        authorized_web_browser_url_with(ws_handle, load_settings, read_token, probe).await?;
    copy_url(&authorized.url).map_err(|err| {
        format!(
            "Failed to copy web remote URL: {}",
            redact_web_remote_error(&err, &authorized.url, &authorized.token)
        )
    })
}

fn read_production_web_token() -> Result<String, String> {
    crate::web::auth::read_persisted_web_token(crate::config::config_dir().as_deref())
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn write_clipboard_text<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    text: &str,
) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    app_handle
        .clipboard()
        .write_text(text)
        .map_err(|err| err.to_string())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn write_clipboard_text<R: tauri::Runtime>(
    _app_handle: &tauri::AppHandle<R>,
    _text: &str,
) -> Result<(), String> {
    Err("Clipboard is not supported on this platform".into())
}

#[tauri::command]
pub async fn get_web_remote_access_info(
    settings: State<'_, SettingsState>,
) -> Result<WebRemoteAccessInfo, String> {
    let (bind, port) = {
        let guard = settings.read().await;
        (guard.web_server_bind.clone(), guard.web_server_port)
    };
    let observation = probe_tailscale().await;
    Ok(display_access_info_for_settings(
        &bind,
        port,
        observation.as_ref(),
    ))
}

#[tauri::command]
pub async fn open_web_remote(ws_handle: State<'_, WebServerHandle>) -> Result<(), String> {
    open_web_remote_with(
        &ws_handle,
        load_settings,
        read_production_web_token,
        probe_tailscale,
        |url| open::that(url).map_err(|err| err.to_string()),
    )
    .await
}

#[tauri::command]
pub async fn copy_web_remote_url<R: tauri::Runtime>(
    app_handle: tauri::AppHandle<R>,
    ws_handle: State<'_, WebServerHandle>,
) -> Result<(), String> {
    copy_web_remote_url_with(
        &ws_handle,
        load_settings,
        read_production_web_token,
        probe_tailscale,
        |url| write_clipboard_text(&app_handle, url),
    )
    .await
}

fn is_usable_wildcard_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !ip.is_broadcast()
}

fn is_usable_wildcard_ipv6(ip: Ipv6Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && (ip.segments()[0] & 0xffc0) != 0xfe80
        && ip.to_ipv4_mapped().is_none()
}

fn select_wildcard_lan_ip(bind_ip: IpAddr, ifaces: &[(String, IpAddr)]) -> Option<IpAddr> {
    let mut candidates: Vec<(bool, &str, String, IpAddr)> = ifaces
        .iter()
        .filter_map(|(name, ip)| {
            let usable = match (bind_ip, *ip) {
                (IpAddr::V4(_), IpAddr::V4(v4)) => is_usable_wildcard_ipv4(v4),
                (IpAddr::V6(_), IpAddr::V6(v6)) => is_usable_wildcard_ipv6(v6),
                (IpAddr::V4(_), IpAddr::V6(_)) | (IpAddr::V6(_), IpAddr::V4(_)) => false,
            };
            usable.then(|| {
                (
                    classify_virtual_interface(name),
                    name.as_str(),
                    ip.to_string(),
                    *ip,
                )
            })
        })
        .collect();
    candidates.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    candidates.into_iter().next().map(|(_, _, _, ip)| ip)
}

fn resolve_telegram_web_base_url<ListIfaces>(
    bind: &str,
    port: u16,
    observation: Option<&TailscaleObservation>,
    list_interfaces: ListIfaces,
) -> Result<String, String>
where
    ListIfaces: FnOnce() -> Vec<(String, IpAddr)>,
{
    let bind_ip = parse_bind_ip(bind)?;
    let access = resolve_web_remote_access(bind, port, observation)?;

    if matches!(
        access.tailscale_state,
        WebRemoteTailscaleState::ServeActive | WebRemoteTailscaleState::DirectReachable
    ) || !bind_ip.is_unspecified()
    {
        return Ok(access.display_url);
    }

    let ifaces = list_interfaces();
    if let Some(lan_ip) = select_wildcard_lan_ip(bind_ip, &ifaces) {
        return Ok(format!("http://{}", SocketAddr::new(lan_ip, port)));
    }

    Ok(access.display_url)
}

fn incomplete_bot_reason(bot: &TelegramBotConfig) -> Option<&'static str> {
    match (bot.token.trim().is_empty(), bot.chat_id == 0) {
        (true, true) => Some("missing token and chat ID"),
        (true, false) => Some("missing token"),
        (false, true) => Some("missing chat ID"),
        (false, false) => None,
    }
}

fn partition_telegram_bots(
    bots: &[TelegramBotConfig],
    warn_incomplete: bool,
) -> (Vec<TelegramBotConfig>, usize) {
    let mut eligible = Vec::new();
    let mut skipped = 0usize;
    for bot in bots {
        if let Some(reason) = incomplete_bot_reason(bot) {
            skipped += 1;
            if warn_incomplete {
                log::warn!(
                    "[web-remote] skipping incomplete Telegram bot id={} label={} ({reason})",
                    bot.id,
                    bot.label
                );
            }
        } else {
            eligible.push(bot.clone());
        }
    }
    (eligible, skipped)
}

fn empty_eligible_result(
    require_startup_flag: bool,
    skipped: usize,
) -> Result<WebRemoteTelegramSendResult, String> {
    if require_startup_flag {
        Ok(WebRemoteTelegramSendResult {
            sent: 0,
            failed: 0,
            skipped,
        })
    } else {
        Err("No complete Telegram bots configured (missing token or chat ID).".into())
    }
}

fn precheck_telegram_bots(
    bots: &[TelegramBotConfig],
    require_startup_flag: bool,
) -> Option<Result<WebRemoteTelegramSendResult, String>> {
    if bots.is_empty() {
        return Some(if require_startup_flag {
            Ok(WebRemoteTelegramSendResult {
                sent: 0,
                failed: 0,
                skipped: 0,
            })
        } else {
            Err("No Telegram bots configured.".into())
        });
    }
    let (eligible, _) = partition_telegram_bots(bots, false);
    if eligible.is_empty() {
        let (_, skipped) = partition_telegram_bots(bots, true);
        return Some(empty_eligible_result(require_startup_flag, skipped));
    }
    None
}

fn redact_telegram_send_error(
    detail: &str,
    url: &str,
    remote_token: &str,
    bot_tokens: &[String],
) -> String {
    let mut needles = Vec::with_capacity(bot_tokens.len() + 2);
    if !url.is_empty() {
        needles.push(url.to_string());
    }
    if !remote_token.is_empty() {
        needles.push(remote_token.to_string());
    }
    for token in bot_tokens {
        let trimmed = token.trim();
        if !trimmed.is_empty() {
            needles.push(trimmed.to_string());
        }
    }
    let first = crate::telegram::redact::redact_with_needles(detail, &needles);
    redact_web_remote_error(&first, url, remote_token)
}

async fn send_telegram_url_to_bots<SendMessage, SendFut>(
    eligible: &[TelegramBotConfig],
    skipped: usize,
    url: &str,
    remote_token: &str,
    bot_tokens: &[String],
    send_message: &SendMessage,
) -> Result<WebRemoteTelegramSendResult, String>
where
    SendMessage: Fn(String, i64, String) -> SendFut,
    SendFut: Future<Output = Result<(), String>>,
{
    let message = format!("AgentsCommander web access:\n{url}");
    let futures = eligible.iter().map(|bot| {
        let token = bot.token.trim().to_string();
        send_message(token, bot.chat_id, message.clone())
    });
    let outcomes = futures::future::join_all(futures).await;

    let mut sent = 0usize;
    let mut failed = 0usize;
    let mut first_safe_error: Option<String> = None;

    for (bot, outcome) in eligible.iter().zip(outcomes) {
        match outcome {
            Ok(()) => sent += 1,
            Err(err) => {
                failed += 1;
                let safe_err = redact_telegram_send_error(&err, url, remote_token, bot_tokens);
                log::warn!(
                    "[web-remote] failed to send web URL to Telegram bot id={} label={}: \
                     {safe_err}",
                    bot.id,
                    bot.label
                );
                if first_safe_error.is_none() {
                    first_safe_error = Some(safe_err);
                }
            }
        }
    }

    if sent > 0 {
        log::info!(
            "[web-remote] sent web access URL to {sent}/{} Telegram bot(s)",
            sent + failed
        );
        return Ok(WebRemoteTelegramSendResult {
            sent,
            failed,
            skipped,
        });
    }

    let first_safe = first_safe_error.unwrap_or_else(|| "unknown error".to_string());
    Err(format!(
        "Failed to send URL to Telegram ({failed} bot(s) failed): {first_safe}"
    ))
}

async fn deliver_web_remote_url_to_telegram_with<
    LoadSettings,
    LoadSettingsFut,
    ReadToken,
    Probe,
    ProbeFut,
    ListIfaces,
    SendMessage,
    SendFut,
>(
    ws_handle: &WebServerHandle,
    require_startup_flag: bool,
    mut deps: TelegramDeliveryDeps<LoadSettings, ReadToken, Probe, ListIfaces, SendMessage>,
) -> Result<WebRemoteTelegramSendResult, String>
where
    LoadSettings: FnMut() -> LoadSettingsFut,
    LoadSettingsFut: Future<Output = AppSettings>,
    ReadToken: FnOnce() -> Result<String, String>,
    Probe: FnOnce() -> ProbeFut,
    ProbeFut: Future<Output = Option<TailscaleObservation>>,
    ListIfaces: FnOnce() -> Vec<(String, IpAddr)>,
    SendMessage: Fn(String, i64, String) -> SendFut,
    SendFut: Future<Output = Result<(), String>>,
{
    let settings = (deps.load_settings)().await;
    if require_startup_flag && !settings.web_server_send_url_to_telegram_on_start {
        return Ok(WebRemoteTelegramSendResult {
            sent: 0,
            failed: 0,
            skipped: 0,
        });
    }

    let authorized = ensure_web_remote_open_allowed(&settings, ws_handle)?;
    let (bind, port) = authorized
        .endpoint
        .as_ref()
        .ok_or_else(|| "Web server is not owned by this app process".to_string())?;

    if let Some(early) = precheck_telegram_bots(&settings.telegram_bots, require_startup_flag) {
        return early;
    }

    let trimmed_token = (deps.read_token)()?.trim().to_string();
    if trimmed_token.is_empty() {
        return Err("Web access token is unavailable".into());
    }

    let observation = (deps.probe)().await;
    let base =
        resolve_telegram_web_base_url(bind, *port, observation.as_ref(), deps.list_interfaces)?;
    let url = format!("{base}/?window=browser&remoteToken={trimmed_token}");

    let current_settings = (deps.load_settings)().await;
    if require_startup_flag && !current_settings.web_server_send_url_to_telegram_on_start {
        return Ok(WebRemoteTelegramSendResult {
            sent: 0,
            failed: 0,
            skipped: 0,
        });
    }
    let revalidated = ensure_web_remote_open_allowed(&current_settings, ws_handle)?;
    if revalidated != authorized {
        return Err("Web server is not owned by this app process".into());
    }

    let (eligible, skipped) = partition_telegram_bots(&current_settings.telegram_bots, true);
    if eligible.is_empty() {
        return empty_eligible_result(require_startup_flag, skipped);
    }

    let bot_tokens: Vec<String> = current_settings
        .telegram_bots
        .iter()
        .map(|bot| bot.token.trim().to_string())
        .filter(|token| !token.is_empty())
        .collect();
    send_telegram_url_to_bots(
        &eligible,
        skipped,
        &url,
        &trimmed_token,
        &bot_tokens,
        &deps.send_message,
    )
    .await
}

async fn deliver_web_remote_url_production(
    ws_handle: &WebServerHandle,
    settings: &SettingsState,
    web_token: &Arc<WebAccessToken>,
    network: &OutboundNetwork,
    require_startup_flag: bool,
) -> Result<WebRemoteTelegramSendResult, String> {
    let settings_for_load = Arc::clone(settings);
    let token_for_read = Arc::clone(web_token);
    let network_for_send = network.clone();
    let deps = TelegramDeliveryDeps {
        load_settings: move || {
            let settings = Arc::clone(&settings_for_load);
            async move { settings.read().await.clone() }
        },
        read_token: move || Ok(token_for_read.value().to_string()),
        probe: probe_tailscale,
        list_interfaces: || enumerate_host_interface_addrs().unwrap_or_default(),
        send_message: move |token: String, chat_id: i64, text: String| {
            let network = network_for_send.clone();
            async move {
                crate::telegram::api::send_message(&network, &token, chat_id, &text)
                    .await
                    .map_err(|err| err.to_string())
            }
        },
    };
    deliver_web_remote_url_to_telegram_with(ws_handle, require_startup_flag, deps).await
}

fn handle_startup_send_result(result: Result<WebRemoteTelegramSendResult, String>) {
    if let Err(err) = result {
        log::warn!("[web-remote] startup Telegram URL send aborted: {err}");
    }
}

#[cfg(test)]
async fn run_startup_send_with<
    LoadSettings,
    LoadSettingsFut,
    ReadToken,
    Probe,
    ProbeFut,
    ListIfaces,
    SendMessage,
    SendFut,
>(
    ws_handle: &WebServerHandle,
    deps: TelegramDeliveryDeps<LoadSettings, ReadToken, Probe, ListIfaces, SendMessage>,
) where
    LoadSettings: FnMut() -> LoadSettingsFut,
    LoadSettingsFut: Future<Output = AppSettings>,
    ReadToken: FnOnce() -> Result<String, String>,
    Probe: FnOnce() -> ProbeFut,
    ProbeFut: Future<Output = Option<TailscaleObservation>>,
    ListIfaces: FnOnce() -> Vec<(String, IpAddr)>,
    SendMessage: Fn(String, i64, String) -> SendFut,
    SendFut: Future<Output = Result<(), String>>,
{
    handle_startup_send_result(
        deliver_web_remote_url_to_telegram_with(ws_handle, true, deps).await,
    );
}

async fn run_startup_send(
    ws_handle: WebServerHandle,
    settings: SettingsState,
    web_token: Arc<WebAccessToken>,
    network: OutboundNetwork,
) {
    handle_startup_send_result(
        deliver_web_remote_url_production(&ws_handle, &settings, &web_token, &network, true).await,
    );
}

pub(crate) fn spawn_startup_web_url_telegram_send(
    app_handle: tauri::AppHandle,
    ws_handle: WebServerHandle,
    settings: SettingsState,
    web_token: Arc<WebAccessToken>,
    cancel: tokio_util::sync::CancellationToken,
) {
    let network = app_handle.state::<OutboundNetwork>().inner().clone();
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            () = cancel.cancelled() => {}
            () = run_startup_send(ws_handle, settings, web_token, network) => {}
        }
    });
}

#[tauri::command]
pub async fn send_web_remote_url_to_telegram(
    ws_handle: State<'_, WebServerHandle>,
    settings: State<'_, SettingsState>,
    web_token: State<'_, Arc<WebAccessToken>>,
    network: State<'_, OutboundNetwork>,
) -> Result<WebRemoteTelegramSendResult, String> {
    deliver_web_remote_url_production(&ws_handle, &settings, &web_token, &network, false).await
}

pub(crate) fn dispatch_web_remote<R, F>(invoke: tauri::ipc::Invoke<R>, fallback: &F) -> bool
where
    R: tauri::Runtime,
    F: Fn(tauri::ipc::Invoke<R>) -> bool,
{
    let handler: fn(tauri::ipc::Invoke<R>) -> bool = tauri::generate_handler![
        get_web_remote_access_info,
        copy_web_remote_url,
        send_web_remote_url_to_telegram
    ];
    match invoke.message.command() {
        "get_web_remote_access_info"
        | "copy_web_remote_url"
        | "send_web_remote_url_to_telegram" => handler(invoke),
        _ => fallback(invoke),
    }
}

#[cfg(test)]
mod tests;
