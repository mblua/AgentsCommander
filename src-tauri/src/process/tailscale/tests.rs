use super::*;

use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::Write;
use std::time::Instant;

const TEST_DNS: &str = "dev-box-1.tail0000.ts.net";
const RUNNER_MODE_ENV: &str = "AC_TAILSCALE_RUNNER_TEST";
const RUNNER_LOCK_ENV: &str = "AC_TAILSCALE_RUNNER_LOCK";

fn status_json_fixture(backend_state: &str, magic_dns_enabled: bool, dns_name: &str) -> String {
    format!(
        r#"{{
  "BackendState": "{backend_state}",
  "CurrentTailnet": {{ "MagicDNSEnabled": {magic_dns_enabled} }},
  "Self": {{
    "HostName": "dev-box",
    "DNSName": "{dns_name}",
    "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"]
  }}
}}"#
    )
}

fn serve_json_fixture(host_port: &str, tcp_port: &str, https: bool, proxy: &str) -> String {
    format!(
        r#"{{
  "TCP": {{ "{tcp_port}": {{ "HTTPS": {https} }} }},
  "Web": {{ "{host_port}": {{ "Handlers": {{ "/": {{ "Proxy": "{proxy}" }} }} }} }}
}}"#
    )
}

fn serve_entry(serve_port: u16, proxy: &str) -> TailscaleServeEntry {
    TailscaleServeEntry {
        serve_port,
        proxy: proxy.to_string(),
    }
}

#[test]
fn parse_status_uses_dns_name_not_hostname() {
    let valid = status_json_fixture("Running", true, "dev-box-1.tail0000.ts.net.");
    let parsed = parse_status_json(&valid);
    let expected_ips = vec![
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V6("fd7a:115c:a1e0::1".parse().unwrap()),
    ];
    assert_eq!(parsed, Some((TEST_DNS.to_string(), expected_ips.clone())));

    let top_level_ips = r#"{
  "BackendState": "Running",
  "TailscaleIPs": ["100.64.0.1", "not-an-ip", "fd7a:115c:a1e0::1"],
  "Self": { "HostName": "dev-box", "DNSName": "dev-box-1.tail0000.ts.net." }
}"#;
    assert_eq!(
        parse_status_json(top_level_ips),
        Some((TEST_DNS.to_string(), expected_ips))
    );

    let missing_dns = r#"{
  "BackendState": "Running",
  "CurrentTailnet": { "MagicDNSEnabled": true },
  "Self": { "HostName": "dev-box.tail0000.ts.net" }
}"#;
    assert_eq!(parse_status_json(missing_dns), None);

    let empty_dns = r#"{
  "BackendState": "Running",
  "CurrentTailnet": { "MagicDNSEnabled": true },
  "Self": { "HostName": "dev-box.tail0000.ts.net", "DNSName": "" }
}"#;
    assert_eq!(parse_status_json(empty_dns), None);
}

#[test]
fn parse_status_rejects_non_running_magic_dns_off_and_bad_dns() {
    let baseline = status_json_fixture("Running", true, "dev-box-1.tail0000.ts.net.");
    assert!(parse_status_json(&baseline).is_some());

    assert_eq!(
        parse_status_json(&status_json_fixture(
            "Stopped",
            true,
            "dev-box-1.tail0000.ts.net.",
        )),
        None
    );
    assert_eq!(
        parse_status_json(&status_json_fixture(
            "Running",
            false,
            "dev-box-1.tail0000.ts.net.",
        )),
        None
    );
    for bad_dns in [
        "",
        "devbox",
        "-a.ts.net",
        ".a.ts.net",
        "a.ts.net-",
        "a..b.ts.net",
        "bad host.ts.net",
    ] {
        let raw = status_json_fixture("Running", true, bad_dns);
        assert_eq!(parse_status_json(&raw), None, "bad_dns={bad_dns}");
    }
}

#[test]
fn parsers_tolerate_go_null_collections() {
    let status_with_nulls = r#"{
  "BackendState": "Running",
  "TailscaleIPs": null,
  "CurrentTailnet": null,
  "Peer": null,
  "Self": {
    "DNSName": "dev-box-1.tail0000.ts.net.",
    "TailscaleIPs": null
  }
}"#;
    assert_eq!(
        parse_status_json(status_with_nulls),
        Some((TEST_DNS.to_string(), vec![]))
    );

    let self_null = r#"{ "BackendState": "Running", "Self": null }"#;
    assert_eq!(parse_status_json(self_null), None);

    let serve_with_sibling_nulls = r#"{
  "TCP": { "443": { "HTTPS": true }, "8443": null },
  "Web": {
    "dev-box-1.tail0000.ts.net:443": {
      "Handlers": {
        "/": { "Proxy": "http://127.0.0.1:8765" },
        "/other": null
      }
    },
    "other.ts.net:8443": null
  }
}"#;
    assert_eq!(
        parse_serve_status_json(serve_with_sibling_nulls, TEST_DNS),
        vec![serve_entry(443, "http://127.0.0.1:8765")]
    );

    for null_serve in [
        "",
        "   ",
        "{not-json",
        r#"{ "TCP": null, "Web": {} }"#,
        r#"{ "TCP": {}, "Web": null }"#,
        r#"{
  "TCP": { "443": { "HTTPS": true } },
  "Web": { "dev-box-1.tail0000.ts.net:443": { "Handlers": null } }
}"#,
    ] {
        assert!(
            parse_serve_status_json(null_serve, TEST_DNS).is_empty(),
            "null_serve={null_serve}"
        );
    }
}

const REJECTED_SERVE_CASES: &[(u16, &str, &str, u16)] = &[
    (0, "http://127.0.0.1:8765", "127.0.0.1", 8765),
    (443, "http://127.0.0.1:8765", "127.0.0.1", 0),
    (443, "http://127.0.0.1:8765", "[127.0.0.1]", 8765),
    (443, "http://[127.0.0.1]:8765", "127.0.0.1", 8765),
    (443, "http://10.0.0.5:8765", "0.0.0.0", 8765),
    (443, "http://192.168.1.50:8765", "0.0.0.0", 8765),
    (443, "http://0.0.0.0:8765", "0.0.0.0", 8765),
    (443, "http://[::]:8765", "0.0.0.0", 8765),
    (443, "http://[::1]:8765", "0.0.0.0", 8765),
    (443, "http://[fd7a:115c:a1e0::1]:8765", "0.0.0.0", 8765),
    (443, "http://127.0.0.1:8765", "[::]", 8765),
    (443, "http://100.64.0.1:8765", "[::]", 8765),
    (443, "http://[::]:8765", "[::]", 8765),
    (443, "http://localhost:8765", "127.0.0.2", 8765),
    (443, "https://127.0.0.1:8765", "127.0.0.1", 8765),
    (443, "http://127.0.0.1:8765/?a=1", "127.0.0.1", 8765),
    (443, "http://127.0.0.1:8765/app", "127.0.0.1", 8765),
    (443, "http://127.0.0.1:9999", "127.0.0.1", 8765),
];

const ACCEPTED_SERVE_CASES: &[(&str, &str, u16)] = &[
    ("http://127.0.0.1:8765", "0.0.0.0", 8765),
    ("http://100.64.0.1:8765/", "0.0.0.0", 8765),
    ("HTTP://LOCALHOST:8765", "0.0.0.0", 8765),
    ("http://[::1]:8765", "[::]", 8765),
    ("http://[fd7a:115c:a1e0::1]:8765/", "[::]", 8765),
    ("http://localhost:8765", "[::]", 8765),
    ("http://localhost:8765", "127.0.0.1", 8765),
    ("http://localhost:8765", "[::1]", 8765),
    ("http://[::1]:8765", "[::1]", 8765),
    (
        "http://[fd7a:115c:a1e0::1]:8765",
        "[fd7a:115c:a1e0::1]",
        8765,
    ),
    ("http://127.0.0.1", "127.0.0.1", 80),
];

#[test]
fn serve_parser_and_matcher_matrix() {
    let ts_ips = vec![
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V6("fd7a:115c:a1e0::1".parse().unwrap()),
    ];

    let prefer_443 = [
        serve_entry(442, "http://127.0.0.1:8765"),
        serve_entry(443, "http://127.0.0.1:8765"),
        serve_entry(8443, "http://127.0.0.1:8765"),
    ];
    assert_eq!(
        matching_serve_https_port(&prefer_443, &ts_ips, "127.0.0.1", 8765),
        Some(443)
    );
    let min_non_443 = [
        serve_entry(8443, "http://127.0.0.1:8765"),
        serve_entry(8080, "http://127.0.0.1:8765"),
    ];
    assert_eq!(
        matching_serve_https_port(&min_non_443, &ts_ips, "127.0.0.1", 8765),
        Some(8080)
    );

    for &(serve_port, proxy, bind, port) in REJECTED_SERVE_CASES {
        let entries = [serve_entry(serve_port, proxy)];
        assert_eq!(
            matching_serve_https_port(&entries, &ts_ips, bind, port),
            None,
            "expected reject for ({serve_port}, {proxy}, {bind}, {port})"
        );
    }

    for &(proxy, bind, port) in ACCEPTED_SERVE_CASES {
        let entries = [serve_entry(443, proxy)];
        assert_eq!(
            matching_serve_https_port(&entries, &ts_ips, bind, port),
            Some(443),
            "expected accept for ({proxy}, {bind}, {port})"
        );
    }

    let wrong_host = serve_json_fixture(
        "other.tail0000.ts.net:443",
        "443",
        true,
        "http://127.0.0.1:8765",
    );
    let http_only = serve_json_fixture(
        "dev-box-1.tail0000.ts.net:443",
        "443",
        false,
        "http://127.0.0.1:8765",
    );
    let zero_port = serve_json_fixture(
        "dev-box-1.tail0000.ts.net:0",
        "0",
        true,
        "http://127.0.0.1:8765",
    );
    assert!(parse_serve_status_json(&wrong_host, TEST_DNS).is_empty());
    assert!(parse_serve_status_json(&http_only, TEST_DNS).is_empty());
    assert!(parse_serve_status_json(&zero_port, TEST_DNS).is_empty());
    assert!(parse_serve_status_json("{}", TEST_DNS).is_empty());
}

#[test]
fn resolve_program_covers_all_platforms() {
    let pf = PathBuf::from(r"C:\Program Files");
    let pf_x86 = PathBuf::from(r"C:\Program Files (x86)");
    let win_dirs = vec![pf.clone(), pf_x86.clone()];
    let hit = PathBuf::from("/custom/path/tailscale");

    assert_eq!(
        resolve_tailscale_program_from(
            TailscalePlatform::MacOs,
            Some(hit.clone()),
            &win_dirs,
            |_| true,
        ),
        Some(hit)
    );

    let mac_app = PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale");
    let mac_brew = PathBuf::from("/opt/homebrew/bin/tailscale");
    let mac_local = PathBuf::from("/usr/local/bin/tailscale");
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::MacOs, None, &[], |_| true),
        Some(mac_app)
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::MacOs, None, &[], |p| {
            p == mac_brew || p == mac_local
        }),
        Some(mac_brew)
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::MacOs, None, &[], |p| p == mac_local),
        Some(mac_local.clone())
    );

    let linux_usr = PathBuf::from("/usr/bin/tailscale");
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Linux, None, &[], |_| true),
        Some(linux_usr)
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Linux, None, &[], |p| p == mac_local),
        Some(mac_local)
    );

    let win_primary = pf.join("Tailscale").join("tailscale.exe");
    let win_ipn = pf.join("Tailscale IPN").join("tailscale.exe");
    let win_x86_ipn = pf_x86.join("Tailscale IPN").join("tailscale.exe");
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Windows, None, &win_dirs, |p| {
            p == win_primary || p == win_ipn || p == win_x86_ipn
        }),
        Some(win_primary)
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Windows, None, &win_dirs, |p| {
            p == win_ipn || p == win_x86_ipn
        }),
        Some(win_ipn)
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Windows, None, &win_dirs, |p| {
            p == win_x86_ipn
        }),
        Some(win_x86_ipn)
    );

    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Other, None, &win_dirs, |_| true),
        None
    );
    assert_eq!(
        resolve_tailscale_program_from(TailscalePlatform::Linux, None, &win_dirs, |_| false),
        None
    );
}

#[test]
fn windows_program_files_dirs_dedups_and_falls_back() {
    let default = vec![PathBuf::from(r"C:\Program Files")];
    assert_eq!(
        crate::config::agent_path::windows_program_files_dirs_from(None, None),
        default
    );
    assert_eq!(
        crate::config::agent_path::windows_program_files_dirs_from(
            Some(OsString::from("")),
            Some(OsString::from("")),
        ),
        default
    );
    assert_eq!(
        crate::config::agent_path::windows_program_files_dirs_from(
            Some(OsString::from(r"D:\PF")),
            Some(OsString::from(r"D:\PF")),
        ),
        vec![PathBuf::from(r"D:\PF")]
    );
    assert_eq!(
        crate::config::agent_path::windows_program_files_dirs_from(
            Some(OsString::from(r"D:\PF")),
            Some(OsString::from(r"D:\PF86")),
        ),
        vec![PathBuf::from(r"D:\PF"), PathBuf::from(r"D:\PF86")]
    );
}

#[test]
fn command_from_spec_sets_cli_env_and_scrubs_credentials() {
    let _path = crate::config::agent_path::SearchPathOverrideGuard::new("tailscale-owner-path");
    let spec = TailscaleCommandSpec {
        program: PathBuf::from("tailscale"),
        args: vec![
            "status".to_string(),
            "--json".to_string(),
            "--peers=false".to_string(),
        ],
        envs: vec![("AC_TAILSCALE_EXTRA".to_string(), "1".to_string())],
    };
    let command = command_from_spec(spec);
    let std_cmd = command.as_std();
    assert_eq!(std_cmd.get_program(), OsStr::new("tailscale"));
    assert_eq!(
        std_cmd.get_args().collect::<Vec<_>>(),
        ["status", "--json", "--peers=false"]
    );
    let envs: Vec<_> = std_cmd.get_envs().collect();
    assert!(envs.contains(&(OsStr::new("TAILSCALE_BE_CLI"), Some(OsStr::new("1")))));
    assert!(envs.contains(&(OsStr::new("AC_TAILSCALE_EXTRA"), Some(OsStr::new("1")))));

    let mut removed: Vec<_> = envs
        .iter()
        .filter(|(_, value)| value.is_none())
        .map(|(key, _)| key.to_str().unwrap())
        .collect();
    removed.sort_unstable();
    let mut expected = crate::process::host::credentials::CREDENTIAL_ENV_KEYS.to_vec();
    expected.sort_unstable();
    assert_eq!(removed, expected, "whole-vector credential scrub equality");

    if cfg!(windows) {
        assert!(!envs.iter().any(|(key, _)| *key == "PATH"));
    } else {
        assert!(envs.contains(&(OsStr::new("PATH"), Some(OsStr::new("tailscale-owner-path")))));
    }
}

fn runner_child_spec(mode: &str, lock_path: Option<&Path>) -> TailscaleCommandSpec {
    let mut envs = vec![(RUNNER_MODE_ENV.to_string(), mode.to_string())];
    if let Some(path) = lock_path {
        envs.push((
            RUNNER_LOCK_ENV.to_string(),
            path.to_str().expect("utf8 lock path").to_string(),
        ));
    }
    TailscaleCommandSpec {
        program: std::env::current_exe().unwrap(),
        args: vec![
            "--exact".to_string(),
            "process::tailscale::tests::tailscale_runner_child".to_string(),
            "--nocapture".to_string(),
            "--test-threads=1".to_string(),
        ],
        envs,
    }
}

fn acquire_and_mark_lock_from_env() -> std::fs::File {
    let lock_path = std::env::var(RUNNER_LOCK_ENV).expect("lock env var");
    let mut lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock_file.lock().unwrap();
    lock_file.write_all(b"locked").unwrap();
    lock_file.flush().unwrap();
    lock_file
}

fn assert_child_released_locked_file(lock_path: &Path) {
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    assert!(
        lock_file.try_lock().is_ok(),
        "child must be terminated and release lock"
    );
    drop(lock_file);
    assert_eq!(std::fs::read_to_string(lock_path).unwrap(), "locked");
}

#[test]
fn tailscale_runner_child() {
    match std::env::var(RUNNER_MODE_ENV).as_deref() {
        Ok("ok") => {
            println!("tailscale-runner-ok");
            let _ = std::io::stdout().flush();
        }
        Ok("exit_nonzero") => {
            #[expect(
                clippy::exit,
                reason = "Child fixture supplies the tested nonzero process status"
            )]
            std::process::exit(9);
        }
        Ok("invalid_utf8") => {
            let mut out = std::io::stdout();
            let _ = out.write_all(&[0xff, 0xfe, 0xfd]);
            let _ = out.flush();
        }
        Ok("oversize_then_hang") => {
            let lock_file = acquire_and_mark_lock_from_env();
            let payload = vec![b'a'; 300 * 1024];
            let mut out = std::io::stdout();
            let _ = out.write_all(&payload);
            let _ = out.flush();
            std::thread::sleep(Duration::from_secs(30));
            drop(lock_file);
        }
        Ok("hang") => {
            let lock_file = acquire_and_mark_lock_from_env();
            std::thread::sleep(Duration::from_secs(30));
            drop(lock_file);
        }
        _ => {}
    }
}

#[tokio::test]
async fn run_spec_real_process_bounds_and_errors() {
    let out = run_spec(runner_child_spec("ok", None), Duration::from_secs(10))
        .await
        .unwrap();
    assert!(out.contains("tailscale-runner-ok"));

    assert_eq!(
        run_spec(
            runner_child_spec("exit_nonzero", None),
            Duration::from_secs(10),
        )
        .await,
        Err(TailscaleRunError::NonZeroExit)
    );
    assert_eq!(
        run_spec(
            runner_child_spec("invalid_utf8", None),
            Duration::from_secs(10),
        )
        .await,
        Err(TailscaleRunError::InvalidUtf8)
    );

    let dir = tempfile::tempdir().unwrap();
    let missing_spec = TailscaleCommandSpec {
        program: dir.path().join("absent-tailscale"),
        args: vec!["status".to_string()],
        envs: Vec::new(),
    };
    assert_eq!(
        run_spec(missing_spec, Duration::from_secs(5)).await,
        Err(TailscaleRunError::Spawn)
    );

    let oversize_lock = dir.path().join("oversize.lock");
    std::fs::write(&oversize_lock, b"").unwrap();
    let started = Instant::now();
    let oversize = run_spec(
        runner_child_spec("oversize_then_hang", Some(&oversize_lock)),
        Duration::from_secs(5),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(oversize, Err(TailscaleRunError::OutputTooLarge));
    assert!(
        elapsed < Duration::from_secs(2),
        "oversize took {elapsed:?}"
    );
    assert_child_released_locked_file(&oversize_lock);

    let hang_lock = dir.path().join("hang.lock");
    std::fs::write(&hang_lock, b"").unwrap();
    let started = Instant::now();
    let timed_out = run_spec(
        runner_child_spec("hang", Some(&hang_lock)),
        Duration::from_millis(750),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(timed_out, Err(TailscaleRunError::Timeout));
    assert!(elapsed < Duration::from_secs(3), "hang took {elapsed:?}");
    assert_child_released_locked_file(&hang_lock);
}

#[tokio::test(start_paused = true)]
async fn probe_combined_deadline_degrades_serve_timeout_to_row2() {
    let program = Path::new("tailscale-stub");
    let valid_status = status_json_fixture("Running", true, "dev-box-1.tail0000.ts.net.");
    let expected_ips = vec![
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V6("fd7a:115c:a1e0::1".parse().unwrap()),
    ];

    let timeout = Duration::from_millis(300);
    let mut calls: Vec<(Vec<String>, Duration)> = Vec::new();
    let status_copy = valid_status.clone();
    let obs = probe_tailscale_with_runner(program, timeout, |spec, step_timeout| {
        let index = calls.len();
        calls.push((spec.args, step_timeout));
        let status_body = status_copy.clone();
        async move {
            if index == 0 {
                tokio::time::sleep(Duration::from_millis(150)).await;
                Ok(status_body)
            } else {
                Err(TailscaleRunError::Timeout)
            }
        }
    })
    .await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, ["status", "--json", "--peers=false"]);
    assert_eq!(calls[1].0, ["serve", "status", "--json"]);
    assert!(calls[1].1 < timeout && calls[1].1 <= Duration::from_millis(200));
    assert_eq!(
        obs,
        Some(TailscaleObservation {
            dns_name: TEST_DNS.to_string(),
            tailscale_ips: expected_ips.clone(),
            https_serve_entries: Vec::new(),
        })
    );

    let mut exhausted_calls = Vec::new();
    let status_copy = valid_status.clone();
    let exhausted = probe_tailscale_with_runner(program, timeout, |spec, step_timeout| {
        exhausted_calls.push((spec.args, step_timeout));
        let status_body = status_copy.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(status_body)
        }
    })
    .await;
    assert_eq!(exhausted_calls.len(), 1);
    assert_eq!(
        exhausted,
        Some(TailscaleObservation {
            dns_name: TEST_DNS.to_string(),
            tailscale_ips: expected_ips,
            https_serve_entries: Vec::new(),
        })
    );

    let mut failed_calls = Vec::new();
    let failed = probe_tailscale_with_runner(program, timeout, |spec, step_timeout| {
        failed_calls.push((spec.args, step_timeout));
        async { Err(TailscaleRunError::NonZeroExit) }
    })
    .await;
    assert_eq!(failed_calls.len(), 1);
    assert_eq!(failed, None);
}

#[cfg(unix)]
fn write_probe_stub(
    dir: &Path,
    name: &str,
    status_file: &str,
    serve_file: Option<&str>,
) -> PathBuf {
    let serve_arm = match serve_file {
        Some(file) => format!(r#"serve) cat "$DIR/{file}" ;;"#),
        None => "serve) exit 1 ;;".to_string(),
    };
    let body = format!(
        "DIR=$(dirname \"$0\")\n\
         case \"$1\" in\n\
         \x20 status) cat \"$DIR/{status_file}\" ;;\n\
         \x20 {serve_arm}\n\
         \x20 *) exit 2 ;;\n\
         esac"
    );
    crate::process::host::login::fake_shell::fake_shell(dir, name, &body)
}

#[cfg(windows)]
fn write_probe_stub(
    dir: &Path,
    name: &str,
    status_file: &str,
    serve_file: Option<&str>,
) -> PathBuf {
    let serve_branch = match serve_file {
        Some(file) => format!(
            "if \"%1\"==\"serve\" (\r\n\
             \x20 type \"%~dp0{file}\"\r\n\
             \x20 exit /b 0\r\n\
             )\r\n"
        ),
        None => "if \"%1\"==\"serve\" exit /b 1\r\n".to_string(),
    };
    let body = format!(
        "@echo off\r\n\
         if \"%1\"==\"status\" (\r\n\
         \x20 type \"%~dp0{status_file}\"\r\n\
         \x20 exit /b 0\r\n\
         )\r\n\
         {serve_branch}\
         exit /b 2\r\n"
    );
    let path = dir.join(format!("{name}.cmd"));
    std::fs::write(&path, body).unwrap();
    path
}

#[tokio::test]
async fn probe_with_program_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let status = status_json_fixture("Running", true, "dev-box-1.tail0000.ts.net.");
    let serve = serve_json_fixture(
        "dev-box-1.tail0000.ts.net:443",
        "443",
        true,
        "http://127.0.0.1:8765",
    );
    std::fs::write(dir.path().join("status.json"), &status).unwrap();
    std::fs::write(dir.path().join("serve.json"), &serve).unwrap();
    std::fs::write(dir.path().join("bad.json"), "{invalid").unwrap();

    let expected_ips = vec![
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V6("fd7a:115c:a1e0::1".parse().unwrap()),
    ];

    let ok_both = write_probe_stub(dir.path(), "ts-ok", "status.json", Some("serve.json"));
    assert_eq!(
        probe_tailscale_with_program(&ok_both, Duration::from_secs(5)).await,
        Some(TailscaleObservation {
            dns_name: TEST_DNS.to_string(),
            tailscale_ips: expected_ips.clone(),
            https_serve_entries: vec![serve_entry(443, "http://127.0.0.1:8765")],
        })
    );

    let serve_fails = write_probe_stub(dir.path(), "ts-serve-fail", "status.json", None);
    assert_eq!(
        probe_tailscale_with_program(&serve_fails, Duration::from_secs(5)).await,
        Some(TailscaleObservation {
            dns_name: TEST_DNS.to_string(),
            tailscale_ips: expected_ips,
            https_serve_entries: Vec::new(),
        })
    );

    let bad_json = write_probe_stub(dir.path(), "ts-bad", "bad.json", Some("serve.json"));
    assert_eq!(
        probe_tailscale_with_program(&bad_json, Duration::from_secs(5)).await,
        None
    );

    let missing = dir.path().join("absent-tailscale");
    assert_eq!(
        probe_tailscale_with_program(&missing, Duration::from_secs(5)).await,
        None
    );
}
