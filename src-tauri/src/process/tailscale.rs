//! Tailscale CLI discovery, bounded status probe, and HTTPS serve matcher.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncReadExt;

pub(crate) const TAILSCALE_CLI_TIMEOUT: Duration = Duration::from_secs(2);
const TAILSCALE_MAX_OUTPUT_BYTES: usize = 256 * 1024;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MACOS_FALLBACK_PATHS: &[&str] = &[
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
    "/opt/homebrew/bin/tailscale",
    "/usr/local/bin/tailscale",
];
const LINUX_FALLBACK_PATHS: &[&str] = &["/usr/bin/tailscale", "/usr/local/bin/tailscale"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TailscalePlatform {
    Linux,
    MacOs,
    Windows,
    Other,
}

#[allow(dead_code, reason = "wired in P02 commands::config::web_remote")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TailscaleServeEntry {
    pub(crate) serve_port: u16,
    pub(crate) proxy: String,
}

#[allow(dead_code, reason = "wired in P02 commands::config::web_remote")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TailscaleObservation {
    pub(crate) dns_name: String,
    pub(crate) tailscale_ips: Vec<IpAddr>,
    pub(crate) https_serve_entries: Vec<TailscaleServeEntry>,
}

pub(crate) struct TailscaleCommandSpec {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) envs: Vec<(String, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TailscaleRunError {
    Spawn,
    Io,
    NonZeroExit,
    Timeout,
    OutputTooLarge,
    InvalidUtf8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProxyHost {
    Localhost,
    Ip(IpAddr),
}

#[derive(Deserialize)]
struct StatusPayload {
    #[serde(rename = "BackendState")]
    backend_state: Option<String>,
    #[serde(rename = "Self")]
    self_node: Option<StatusSelf>,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Option<Vec<String>>,
    #[serde(rename = "CurrentTailnet")]
    current_tailnet: Option<StatusTailnet>,
}

#[derive(Deserialize)]
struct StatusSelf {
    #[serde(rename = "DNSName")]
    dns_name: Option<String>,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct StatusTailnet {
    #[serde(rename = "MagicDNSEnabled")]
    magic_dns_enabled: Option<bool>,
}

#[derive(Deserialize)]
struct ServeStatusPayload {
    #[serde(rename = "TCP")]
    tcp: Option<HashMap<String, Option<TcpPortHandler>>>,
    #[serde(rename = "Web")]
    web: Option<HashMap<String, Option<WebServerConfig>>>,
}

#[derive(Deserialize)]
struct TcpPortHandler {
    #[serde(rename = "HTTPS")]
    https: Option<bool>,
}

#[derive(Deserialize)]
struct WebServerConfig {
    #[serde(rename = "Handlers")]
    handlers: Option<HashMap<String, Option<HttpHandler>>>,
}

#[derive(Deserialize)]
struct HttpHandler {
    #[serde(rename = "Proxy")]
    proxy: Option<String>,
}

fn current_platform() -> TailscalePlatform {
    if cfg!(target_os = "macos") {
        TailscalePlatform::MacOs
    } else if cfg!(target_os = "linux") {
        TailscalePlatform::Linux
    } else if cfg!(windows) {
        TailscalePlatform::Windows
    } else {
        TailscalePlatform::Other
    }
}

fn resolve_tailscale_program_from(
    platform: TailscalePlatform,
    path_hit: Option<PathBuf>,
    windows_program_files: &[PathBuf],
    mut is_file: impl FnMut(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(path) = path_hit {
        return Some(path);
    }
    match platform {
        TailscalePlatform::MacOs => MACOS_FALLBACK_PATHS
            .iter()
            .map(PathBuf::from)
            .find(|path| is_file(path)),
        TailscalePlatform::Linux => LINUX_FALLBACK_PATHS
            .iter()
            .map(PathBuf::from)
            .find(|path| is_file(path)),
        TailscalePlatform::Windows => {
            for dir in windows_program_files {
                for folder in ["Tailscale", "Tailscale IPN"] {
                    let candidate = dir.join(folder).join("tailscale.exe");
                    if is_file(&candidate) {
                        return Some(candidate);
                    }
                }
            }
            None
        }
        TailscalePlatform::Other => None,
    }
}

fn resolve_tailscale_program() -> Option<PathBuf> {
    #[cfg(windows)]
    let path_hit = which::which("tailscale").ok();
    #[cfg(not(windows))]
    let path_hit = which::which_in(
        "tailscale",
        Some(crate::config::agent_path::effective_search_path()),
        ".",
    )
    .ok();
    let windows_dirs = crate::config::agent_path::windows_program_files_dirs();
    resolve_tailscale_program_from(
        current_platform(),
        path_hit,
        &windows_dirs,
        crate::filesystem::directories::tailscale_cli_is_file,
    )
}

/// Builds a non-interactive `tailscale` process command without spawning it.
fn command_from_spec(spec: TailscaleCommandSpec) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(spec.program);
    command
        .args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command.env("TAILSCALE_BE_CLI", "1");
    for (key, value) in &spec.envs {
        command.env(key, value);
    }
    crate::process::host::credentials::scrub_credentials_from_tokio_command(&mut command);
    crate::config::agent_path::apply_search_path_to_tokio_command(&mut command);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command.as_std_mut(), CREATE_NO_WINDOW);
    command
}

async fn run_spec(
    spec: TailscaleCommandSpec,
    timeout: Duration,
) -> Result<String, TailscaleRunError> {
    let mut child = command_from_spec(spec)
        .spawn()
        .map_err(|_err| TailscaleRunError::Spawn)?;
    let stdout = child.stdout.take().ok_or(TailscaleRunError::Io)?;
    let timed = tokio::time::timeout(timeout, async {
        let mut bytes = Vec::new();
        {
            let mut limited = stdout.take((TAILSCALE_MAX_OUTPUT_BYTES + 1) as u64);
            limited
                .read_to_end(&mut bytes)
                .await
                .map_err(|_err| TailscaleRunError::Io)?;
        }
        if bytes.len() > TAILSCALE_MAX_OUTPUT_BYTES {
            return Err(TailscaleRunError::OutputTooLarge);
        }
        let status = child.wait().await.map_err(|_err| TailscaleRunError::Io)?;
        if !status.success() {
            return Err(TailscaleRunError::NonZeroExit);
        }
        String::from_utf8(bytes).map_err(|_err| TailscaleRunError::InvalidUtf8)
    })
    .await;

    match timed {
        Err(_elapsed) => {
            let _ = child.kill().await;
            Err(TailscaleRunError::Timeout)
        }
        Ok(Err(err @ (TailscaleRunError::OutputTooLarge | TailscaleRunError::Io))) => {
            let _ = child.kill().await;
            Err(err)
        }
        Ok(result) => result,
    }
}

pub(crate) fn parse_bind_ip(bind: &str) -> Option<IpAddr> {
    if let Some(inner) = bind.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().ok().map(IpAddr::V6);
    }
    bind.parse::<IpAddr>().ok()
}

fn is_valid_dns_name(dns_name: &str) -> bool {
    !dns_name.is_empty()
        && dns_name.is_ascii()
        && dns_name.contains('.')
        && !dns_name.starts_with(['.', '-'])
        && !dns_name.ends_with(['.', '-'])
        && !dns_name.contains("..")
        && dns_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

fn parse_ip_list(raw: Option<&[String]>) -> Vec<IpAddr> {
    raw.unwrap_or(&[])
        .iter()
        .filter_map(|item| item.parse::<IpAddr>().ok())
        .collect()
}

fn parse_status_json(raw: &str) -> Option<(String, Vec<IpAddr>)> {
    let payload: StatusPayload = serde_json::from_str(raw).ok()?;
    if payload.backend_state.as_deref() != Some("Running") {
        return None;
    }
    if payload
        .current_tailnet
        .as_ref()
        .and_then(|tailnet| tailnet.magic_dns_enabled)
        == Some(false)
    {
        return None;
    }
    let self_node = payload.self_node?;
    let dns_name = self_node.dns_name?.trim().trim_end_matches('.').to_string();
    if !is_valid_dns_name(&dns_name) {
        return None;
    }
    let mut tailscale_ips = parse_ip_list(self_node.tailscale_ips.as_deref());
    if tailscale_ips.is_empty() {
        tailscale_ips = parse_ip_list(payload.tailscale_ips.as_deref());
    }
    Some((dns_name, tailscale_ips))
}

fn parse_serve_status_json(raw: &str, dns_name: &str) -> Vec<TailscaleServeEntry> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let Ok(payload) = serde_json::from_str::<ServeStatusPayload>(raw) else {
        return Vec::new();
    };
    let (Some(tcp), Some(web)) = (payload.tcp, payload.web) else {
        return Vec::new();
    };
    let expected_dns = dns_name.trim_end_matches('.');
    let mut entries = Vec::new();
    for (host_port, web_config) in web {
        let Some(web_config) = web_config else {
            continue;
        };
        let Some((host, port_str)) = host_port.rsplit_once(':') else {
            continue;
        };
        let Some(serve_port) = parse_port_digits(port_str) else {
            continue;
        };
        if serve_port == 0
            || !host
                .trim_end_matches('.')
                .eq_ignore_ascii_case(expected_dns)
        {
            continue;
        }
        let is_https = tcp
            .get(port_str)
            .and_then(Option::as_ref)
            .and_then(|handler| handler.https)
            == Some(true);
        if !is_https {
            continue;
        }
        let proxy = web_config
            .handlers
            .as_ref()
            .and_then(|handlers| handlers.get("/"))
            .and_then(Option::as_ref)
            .and_then(|handler| handler.proxy.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(proxy) = proxy {
            entries.push(TailscaleServeEntry {
                serve_port,
                proxy: proxy.to_string(),
            });
        }
    }
    entries.sort_by(|left, right| {
        left.serve_port
            .cmp(&right.serve_port)
            .then_with(|| left.proxy.cmp(&right.proxy))
    });
    entries
}

fn parse_port_digits(raw: &str) -> Option<u16> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok()
}

fn parse_proxy_authority(authority: &str) -> Option<(ProxyHost, u16)> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        let ipv6 = inner.parse::<Ipv6Addr>().ok()?;
        let port = if after.is_empty() {
            80
        } else {
            parse_port_digits(after.strip_prefix(':')?)?
        };
        return Some((ProxyHost::Ip(IpAddr::V6(ipv6)), port));
    }
    if authority.contains(['[', ']']) {
        return None;
    }
    let (host_str, port) = match authority.split_once(':') {
        Some((host, port_str)) => (host, parse_port_digits(port_str)?),
        None => (authority, 80),
    };
    let host = if host_str.eq_ignore_ascii_case("localhost") {
        ProxyHost::Localhost
    } else {
        ProxyHost::Ip(IpAddr::V4(host_str.parse::<Ipv4Addr>().ok()?))
    };
    Some((host, port))
}

fn parse_http_proxy_target(proxy: &str) -> Option<(ProxyHost, u16)> {
    let (scheme, rest) = proxy.split_at_checked(7)?;
    if !scheme.eq_ignore_ascii_case("http://") || rest.contains(['?', '#']) {
        return None;
    }
    let authority = match rest.split_once('/') {
        Some((auth, "")) => auth,
        Some(_) => return None,
        None => rest,
    };
    parse_proxy_authority(authority)
}

fn proxy_host_reaches_bind(
    proxy_host: ProxyHost,
    bind_ip: IpAddr,
    tailscale_ips: &[IpAddr],
) -> bool {
    match proxy_host {
        ProxyHost::Localhost => {
            bind_ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
                || bind_ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
                || bind_ip.is_unspecified()
        }
        ProxyHost::Ip(proxy_ip) => {
            if proxy_ip.is_unspecified() {
                return false;
            }
            if proxy_ip == bind_ip {
                return true;
            }
            match bind_ip {
                IpAddr::V4(ip) if ip.is_unspecified() => {
                    proxy_ip.is_ipv4()
                        && (proxy_ip.is_loopback() || tailscale_ips.contains(&proxy_ip))
                }
                IpAddr::V6(ip) if ip.is_unspecified() => {
                    proxy_ip.is_ipv6()
                        && (proxy_ip.is_loopback() || tailscale_ips.contains(&proxy_ip))
                }
                _ => false,
            }
        }
    }
}

#[allow(dead_code, reason = "wired in P02 commands::config::web_remote")]
pub(crate) fn matching_serve_https_port(
    entries: &[TailscaleServeEntry],
    tailscale_ips: &[IpAddr],
    bind: &str,
    port: u16,
) -> Option<u16> {
    if port == 0 {
        return None;
    }
    let bind_ip = parse_bind_ip(bind)?;
    let mut best: Option<u16> = None;
    for entry in entries {
        if entry.serve_port == 0 {
            continue;
        }
        let Some((proxy_host, proxy_port)) = parse_http_proxy_target(&entry.proxy) else {
            continue;
        };
        if proxy_port == 0 || proxy_port != port {
            continue;
        }
        if !proxy_host_reaches_bind(proxy_host, bind_ip, tailscale_ips) {
            continue;
        }
        if entry.serve_port == 443 {
            return Some(443);
        }
        best = Some(best.map_or(entry.serve_port, |current| current.min(entry.serve_port)));
    }
    best
}

async fn probe_tailscale_with_runner<F, Fut>(
    program: &Path,
    timeout: Duration,
    mut runner: F,
) -> Option<TailscaleObservation>
where
    F: FnMut(TailscaleCommandSpec, Duration) -> Fut,
    Fut: Future<Output = Result<String, TailscaleRunError>>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    let status_spec = TailscaleCommandSpec {
        program: program.to_path_buf(),
        args: vec![
            "status".to_string(),
            "--json".to_string(),
            "--peers=false".to_string(),
        ],
        envs: Vec::new(),
    };
    let status_raw = runner(status_spec, timeout).await.ok()?;
    let (dns_name, tailscale_ips) = parse_status_json(&status_raw)?;
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    let https_serve_entries = if remaining.is_zero() {
        Vec::new()
    } else {
        let serve_spec = TailscaleCommandSpec {
            program: program.to_path_buf(),
            args: vec![
                "serve".to_string(),
                "status".to_string(),
                "--json".to_string(),
            ],
            envs: Vec::new(),
        };
        match runner(serve_spec, remaining).await {
            Ok(raw) => parse_serve_status_json(&raw, &dns_name),
            Err(_err) => Vec::new(),
        }
    };
    Some(TailscaleObservation {
        dns_name,
        tailscale_ips,
        https_serve_entries,
    })
}

pub(crate) async fn probe_tailscale_with_program(
    program: &Path,
    timeout: Duration,
) -> Option<TailscaleObservation> {
    probe_tailscale_with_runner(program, timeout, run_spec).await
}

#[allow(dead_code, reason = "wired in P02 commands::config::web_remote")]
pub(crate) async fn probe_tailscale() -> Option<TailscaleObservation> {
    let program = resolve_tailscale_program()?;
    probe_tailscale_with_program(&program, TAILSCALE_CLI_TIMEOUT).await
}

#[cfg(test)]
mod tests;
