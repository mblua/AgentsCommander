//! Web remote browser URL resolution and desktop-only Tauri commands.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};

use tauri::State;

use super::web_server::{ensure_web_remote_open_allowed, local_browser_base_url, parse_bind_ip};
use crate::config::settings::{load_settings, AppSettings, SettingsState};
use crate::process::tailscale::{matching_serve_https_port, probe_tailscale, TailscaleObservation};
use crate::web_server::WebServerHandle;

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

struct AuthorizedWebUrl {
    url: String,
    token: String,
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

pub(crate) fn dispatch_web_remote<R, F>(invoke: tauri::ipc::Invoke<R>, fallback: &F) -> bool
where
    R: tauri::Runtime,
    F: Fn(tauri::ipc::Invoke<R>) -> bool,
{
    let handler: fn(tauri::ipc::Invoke<R>) -> bool =
        tauri::generate_handler![get_web_remote_access_info, copy_web_remote_url];
    match invoke.message.command() {
        "get_web_remote_access_info" | "copy_web_remote_url" => handler(invoke),
        _ => fallback(invoke),
    }
}

#[cfg(test)]
mod tests;
