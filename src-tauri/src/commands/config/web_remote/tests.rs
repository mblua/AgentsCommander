use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::oneshot;

use super::*;
use crate::process::tailscale::TailscaleServeEntry;
use crate::web_server::{ServerTask, WebServerLifecycle};

const TEST_DNS: &str = "dev-box-1.tail0000.ts.net";
const TEST_TOKEN: &str = "example-token-0000";
const TEST_TOKEN_RAW: &str = "example-token-0000\n";

fn sample_observation(entries: Vec<TailscaleServeEntry>) -> TailscaleObservation {
    TailscaleObservation {
        dns_name: TEST_DNS.to_string(),
        tailscale_ips: vec![
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            "fd7a:115c:a1e0::1".parse().unwrap(),
        ],
        https_serve_entries: entries,
    }
}

fn serve_entry(serve_port: u16, proxy: &str) -> TailscaleServeEntry {
    TailscaleServeEntry {
        serve_port,
        proxy: proxy.to_string(),
    }
}

fn settings_for(bind: &str, port: u16, enabled: bool) -> AppSettings {
    AppSettings {
        web_server_enabled: enabled,
        web_server_bind: bind.to_string(),
        web_server_port: port,
        ..AppSettings::default()
    }
}

async fn wait_for_lifecycle(handle: &WebServerHandle, expected: WebServerLifecycle) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if handle.snapshot().lifecycle == expected {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("web lifecycle did not converge");
}

async fn start_running_handle(
    handle: &WebServerHandle,
    bind: &str,
    port: u16,
) -> Arc<crate::web::WebSocketAdmission> {
    let lifecycle = handle.clone();
    let bind = bind.to_string();
    let (admission_tx, admission_rx) = oneshot::channel();
    let waiter = handle.begin_start(
        crate::shutdown::ShutdownSignal::new(),
        |future| drop(tauri::async_runtime::spawn(future)),
        move |generation, admission, generation_token| async move {
            assert!(lifecycle.publish_effective_endpoint(generation, bind, port));
            assert!(admission_tx.send(Arc::clone(&admission)).is_ok());
            Ok::<_, String>(Some(ServerTask::from_native(tauri::async_runtime::spawn(
                async move {
                    generation_token.cancelled().await;
                },
            ))))
        },
    );
    let admission = admission_rx.await.expect("admission exposed");
    assert_eq!(waiter.wait().await, Ok(true));
    wait_for_lifecycle(handle, WebServerLifecycle::Running).await;
    admission
}

async fn stop_running_handle(handle: &WebServerHandle) {
    if let Some(waiter) = handle.begin_stop() {
        waiter.wait().await.expect("handle stopped");
    }
    wait_for_lifecycle(handle, WebServerLifecycle::Stopped).await;
}

fn expected_access(
    display_url: impl Into<String>,
    tailscale_state: WebRemoteTailscaleState,
    serve_command: Option<&str>,
    serve_requires_loopback_bind: bool,
    bind: &str,
    port: u16,
) -> WebRemoteAccessInfo {
    WebRemoteAccessInfo {
        display_url: display_url.into(),
        tailscale_state,
        serve_command: serve_command.map(str::to_string),
        serve_requires_loopback_bind,
        bind: bind.to_string(),
        port,
    }
}

fn assert_access_info(
    info: &WebRemoteAccessInfo,
    expected: WebRemoteAccessInfo,
    expected_state_wire: &str,
) {
    assert_eq!(info, &expected);
    assert_eq!(
        serde_json::to_value(info).unwrap(),
        json!({
            "displayUrl": expected.display_url,
            "tailscaleState": expected_state_wire,
            "serveCommand": expected.serve_command,
            "serveRequiresLoopbackBind": expected.serve_requires_loopback_bind,
            "bind": expected.bind,
            "port": expected.port,
        })
    );
}

#[test]
fn resolve_covers_all_behavior_table_rows() {
    let https_443 = format!("https://{TEST_DNS}");
    let https_8443 = format!("https://{TEST_DNS}:8443");
    let http_direct = format!("http://{TEST_DNS}:8765");

    let obs_443 = sample_observation(vec![serve_entry(443, "http://127.0.0.1:8765")]);
    assert_access_info(
        &resolve_web_remote_access("127.0.0.1", 8765, Some(&obs_443)).unwrap(),
        expected_access(
            &https_443,
            WebRemoteTailscaleState::ServeActive,
            None,
            false,
            "127.0.0.1",
            8765,
        ),
        "serveActive",
    );

    let obs_8443 = sample_observation(vec![serve_entry(8443, "http://127.0.0.1:8765")]);
    assert_access_info(
        &resolve_web_remote_access("127.0.0.1", 8765, Some(&obs_8443)).unwrap(),
        expected_access(
            &https_8443,
            WebRemoteTailscaleState::ServeActive,
            None,
            false,
            "127.0.0.1",
            8765,
        ),
        "serveActive",
    );

    let obs_ts_ip_serve = sample_observation(vec![serve_entry(443, "http://100.64.0.1:8765")]);
    assert_access_info(
        &resolve_web_remote_access("0.0.0.0", 8765, Some(&obs_ts_ip_serve)).unwrap(),
        expected_access(
            &https_443,
            WebRemoteTailscaleState::ServeActive,
            None,
            false,
            "0.0.0.0",
            8765,
        ),
        "serveActive",
    );

    let obs_foreign = sample_observation(vec![serve_entry(443, "http://192.168.1.50:8765")]);
    assert_access_info(
        &resolve_web_remote_access("0.0.0.0", 8765, Some(&obs_foreign)).unwrap(),
        expected_access(
            &http_direct,
            WebRemoteTailscaleState::DirectReachable,
            None,
            false,
            "0.0.0.0",
            8765,
        ),
        "directReachable",
    );

    let obs_no_serve = sample_observation(Vec::new());
    for bind in ["100.64.0.1", "[fd7a:115c:a1e0::1]", "0.0.0.0", "::", "[::]"] {
        assert_access_info(
            &resolve_web_remote_access(bind, 8765, Some(&obs_no_serve)).unwrap(),
            expected_access(
                &http_direct,
                WebRemoteTailscaleState::DirectReachable,
                None,
                false,
                bind,
                8765,
            ),
            "directReachable",
        );
    }

    for (bind, expected_url, requires_loopback) in [
        ("127.0.0.1", "http://127.0.0.1:8765", false),
        ("192.168.1.50", "http://192.168.1.50:8765", true),
        ("[::1]", "http://[::1]:8765", true),
    ] {
        assert_access_info(
            &resolve_web_remote_access(bind, 8765, Some(&obs_no_serve)).unwrap(),
            expected_access(
                expected_url,
                WebRemoteTailscaleState::NeedsServe,
                Some("tailscale serve --bg 8765"),
                requires_loopback,
                bind,
                8765,
            ),
            "needsServe",
        );
    }

    for (bind, expected_url) in [
        ("127.0.0.1", "http://127.0.0.1:8765"),
        ("[::]", "http://[::1]:8765"),
        ("[::1]", "http://[::1]:8765"),
        ("[fd7a:115c:a1e0::1]", "http://[fd7a:115c:a1e0::1]:8765"),
    ] {
        assert_access_info(
            &resolve_web_remote_access(bind, 8765, None).unwrap(),
            expected_access(
                expected_url,
                WebRemoteTailscaleState::Unavailable,
                None,
                false,
                bind,
                8765,
            ),
            "unavailable",
        );
    }
}

#[tokio::test]
async fn display_open_and_copy_agree_across_all_rows() {
    let cases = [
        (
            "127.0.0.1",
            8765,
            Some(sample_observation(vec![serve_entry(
                443,
                "http://127.0.0.1:8765",
            )])),
        ),
        (
            "127.0.0.1",
            8765,
            Some(sample_observation(vec![serve_entry(
                8443,
                "http://127.0.0.1:8765",
            )])),
        ),
        ("0.0.0.0", 8765, Some(sample_observation(Vec::new()))),
        ("127.0.0.1", 8765, Some(sample_observation(Vec::new()))),
        ("127.0.0.1", 8765, None),
    ];

    for (bind, port, obs) in cases {
        let handle = WebServerHandle::default();
        let _admission = start_running_handle(&handle, bind, port).await;
        let info = display_access_info_for_settings(bind, port, obs.as_ref());
        let display_json = serde_json::to_string(&info).unwrap();
        assert!(!display_json.contains(TEST_TOKEN));
        assert!(!display_json.contains("remoteToken"));

        let expected = format!(
            "{}/?window=browser&remoteToken={TEST_TOKEN}",
            info.display_url
        );
        let mut opened = Vec::new();
        let obs_open = obs.clone();
        open_web_remote_with(
            &handle,
            || settings_for(bind, port, true),
            || Ok(TEST_TOKEN_RAW.to_string()),
            || async move { obs_open },
            |url| {
                opened.push(url.to_string());
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(opened, vec![expected.clone()]);

        let mut copied = Vec::new();
        let obs_copy = obs.clone();
        copy_web_remote_url_with(
            &handle,
            || settings_for(bind, port, true),
            || Ok(TEST_TOKEN_RAW.to_string()),
            || async move { obs_copy },
            |url| {
                copied.push(url.to_string());
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(copied, vec![expected]);

        stop_running_handle(&handle).await;
    }
}

async fn assert_both_rejected_before_token_or_probe(
    handle: &WebServerHandle,
    settings: AppSettings,
    expected_err: &str,
) {
    for is_copy in [false, true] {
        let token_calls = AtomicUsize::new(0);
        let probe_calls = AtomicUsize::new(0);
        let sink_calls = AtomicUsize::new(0);
        let result = if is_copy {
            copy_web_remote_url_with(
                handle,
                || settings.clone(),
                || {
                    token_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(TEST_TOKEN_RAW.to_string())
                },
                || async {
                    probe_calls.fetch_add(1, Ordering::SeqCst);
                    None
                },
                |_url| {
                    sink_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .await
        } else {
            open_web_remote_with(
                handle,
                || settings.clone(),
                || {
                    token_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(TEST_TOKEN_RAW.to_string())
                },
                || async {
                    probe_calls.fetch_add(1, Ordering::SeqCst);
                    None
                },
                |_url| {
                    sink_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .await
        };
        assert_eq!(result, Err(expected_err.to_string()));
        assert_eq!(token_calls.load(Ordering::SeqCst), 0);
        assert_eq!(probe_calls.load(Ordering::SeqCst), 0);
        assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn open_and_copy_enforce_ownership_and_enabled_gates() {
    let running = WebServerHandle::default();
    let _admission = start_running_handle(&running, "127.0.0.1", 8765).await;
    assert_both_rejected_before_token_or_probe(
        &running,
        settings_for("127.0.0.1", 8765, false),
        "Web server is not enabled",
    )
    .await;
    assert_both_rejected_before_token_or_probe(
        &running,
        settings_for("127.0.0.1", 9999, true),
        "Web server is not owned by this app process",
    )
    .await;
    stop_running_handle(&running).await;

    let stopped = WebServerHandle::default();
    assert_both_rejected_before_token_or_probe(
        &stopped,
        settings_for("127.0.0.1", 8765, true),
        "Web server is not owned by this app process",
    )
    .await;

    let starting = WebServerHandle::default();
    let starting_clone = starting.clone();
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let start_waiter = starting.begin_start(
        crate::shutdown::ShutdownSignal::new(),
        |future| drop(tauri::async_runtime::spawn(future)),
        move |generation, _admission, _token| async move {
            assert!(starting_clone.publish_effective_endpoint(
                generation,
                "127.0.0.1".to_string(),
                8765,
            ));
            let _ = entered_tx.send(());
            let _ = release_rx.await;
            Ok::<_, String>(None)
        },
    );
    entered_rx.await.unwrap();
    wait_for_lifecycle(&starting, WebServerLifecycle::Starting).await;
    assert_both_rejected_before_token_or_probe(
        &starting,
        settings_for("127.0.0.1", 8765, true),
        "Web server is not owned by this app process",
    )
    .await;
    let _ = release_tx.send(());
    let _ = start_waiter.wait().await;

    let stopping = WebServerHandle::default();
    let admission = start_running_handle(&stopping, "127.0.0.1", 8765).await;
    let retained = admission.try_acquire().expect("admit work");
    let stop_waiter = stopping.begin_stop().expect("begin stop");
    wait_for_lifecycle(&stopping, WebServerLifecycle::Stopping).await;
    assert_both_rejected_before_token_or_probe(
        &stopping,
        settings_for("127.0.0.1", 8765, true),
        "Web server is not owned by this app process",
    )
    .await;
    drop(retained);
    stop_waiter.wait().await.unwrap();
}

#[derive(Clone, Copy)]
enum ToctouMutation {
    Stop,
    RestartSameEndpoint,
    ChangeEndpoint,
    DisableSettings,
}

async fn run_toctou_case(is_copy: bool, mutation: ToctouMutation) {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let enabled = Arc::new(AtomicBool::new(true));
    let port = Arc::new(AtomicU16::new(8765));
    let sink_calls = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = oneshot::channel();
    let (resume_tx, resume_rx) = oneshot::channel();

    let call_enabled = Arc::clone(&enabled);
    let call_port = Arc::clone(&port);
    let call_sink = Arc::clone(&sink_calls);
    let load = move || {
        settings_for(
            "127.0.0.1",
            call_port.load(Ordering::SeqCst),
            call_enabled.load(Ordering::SeqCst),
        )
    };
    let probe = || async move {
        let _ = entered_tx.send(());
        let _ = resume_rx.await;
        Some(sample_observation(Vec::new()))
    };
    let sink = move |_url: &str| {
        call_sink.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };

    let call_fut = async {
        if is_copy {
            copy_web_remote_url_with(
                &handle,
                load,
                || Ok(TEST_TOKEN_RAW.to_string()),
                probe,
                sink,
            )
            .await
        } else {
            open_web_remote_with(
                &handle,
                load,
                || Ok(TEST_TOKEN_RAW.to_string()),
                probe,
                sink,
            )
            .await
        }
    };

    let mutate_fut = async {
        entered_rx.await.expect("probe entered");
        match mutation {
            ToctouMutation::Stop => {
                stop_running_handle(&handle).await;
            }
            ToctouMutation::RestartSameEndpoint => {
                stop_running_handle(&handle).await;
                let _ = start_running_handle(&handle, "127.0.0.1", 8765).await;
            }
            ToctouMutation::ChangeEndpoint => {
                stop_running_handle(&handle).await;
                port.store(8766, Ordering::SeqCst);
                let _ = start_running_handle(&handle, "127.0.0.1", 8766).await;
            }
            ToctouMutation::DisableSettings => {
                enabled.store(false, Ordering::SeqCst);
            }
        }
        resume_tx.send(()).expect("resume probe");
    };

    let (result, ()) = tokio::join!(call_fut, mutate_fut);
    let expected = match mutation {
        ToctouMutation::DisableSettings => "Web server is not enabled",
        ToctouMutation::Stop
        | ToctouMutation::RestartSameEndpoint
        | ToctouMutation::ChangeEndpoint => "Web server is not owned by this app process",
    };
    assert_eq!(result, Err(expected.to_string()));
    assert_eq!(sink_calls.load(Ordering::SeqCst), 0);
    stop_running_handle(&handle).await;
}

#[tokio::test]
async fn toctou_revalidation_rejects_stop_or_drift_during_probe() {
    for is_copy in [false, true] {
        for mutation in [
            ToctouMutation::Stop,
            ToctouMutation::RestartSameEndpoint,
            ToctouMutation::ChangeEndpoint,
            ToctouMutation::DisableSettings,
        ] {
            run_toctou_case(is_copy, mutation).await;
        }
    }
}

#[tokio::test]
async fn sink_failures_redact_url_and_token() {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let obs = sample_observation(vec![serve_entry(443, "http://127.0.0.1:8765")]);
    let expected_url = format!("https://{TEST_DNS}/?window=browser&remoteToken={TEST_TOKEN}");

    let open_err = open_web_remote_with(
        &handle,
        || settings_for("127.0.0.1", 8765, true),
        || Ok(TEST_TOKEN_RAW.to_string()),
        || {
            let obs = obs.clone();
            async move { Some(obs) }
        },
        |url| Err(format!("sink failed for {url} token={TEST_TOKEN}")),
    )
    .await
    .unwrap_err();
    assert!(open_err.starts_with("Failed to open browser: "));
    assert!(open_err.contains("sink failed"));
    assert!(open_err.contains("[REDACTED]"));
    assert!(!open_err.contains(&expected_url));
    assert!(!open_err.contains(TEST_TOKEN));
    assert!(!open_err.contains(&format!("remoteToken={TEST_TOKEN}")));

    let copy_err = copy_web_remote_url_with(
        &handle,
        || settings_for("127.0.0.1", 8765, true),
        || Ok(TEST_TOKEN_RAW.to_string()),
        || {
            let obs = obs.clone();
            async move { Some(obs) }
        },
        |url| Err(format!("sink failed for {url} token={TEST_TOKEN}")),
    )
    .await
    .unwrap_err();
    assert!(copy_err.starts_with("Failed to copy web remote URL: "));
    assert!(copy_err.contains("sink failed"));
    assert!(copy_err.contains("[REDACTED]"));
    assert!(!copy_err.contains(&expected_url));
    assert!(!copy_err.contains(TEST_TOKEN));
    assert!(!copy_err.contains(&format!("remoteToken={TEST_TOKEN}")));

    assert_eq!(
        redact_web_remote_error(
            "leak remoteToken=other-secret&keep=1",
            "https://unused",
            "unused-token",
        ),
        "leak remoteToken=[REDACTED]&keep=1"
    );
    assert_eq!(
        redact_web_remote_error("plain error", "", ""),
        "plain error"
    );
    stop_running_handle(&handle).await;
}

#[test]
fn invalid_bind_degrades_in_display_and_errors_in_resolve() {
    let obs = sample_observation(Vec::new());
    for bad_bind in ["not-an-ip", "[127.0.0.1]"] {
        let err = resolve_web_remote_access(bad_bind, 8765, Some(&obs)).unwrap_err();
        assert!(
            err.starts_with("Invalid web server bind address '"),
            "unexpected error for {bad_bind}: {err}"
        );
    }

    for (bind, expected_url) in [
        ("not-an-ip", "http://not-an-ip:8765"),
        ("bad::ipv6", "http://[bad::ipv6]:8765"),
        ("[bad::ipv6]", "http://[bad::ipv6]:8765"),
    ] {
        let info = display_access_info_for_settings(bind, 8765, Some(&obs));
        assert_eq!(
            info,
            WebRemoteAccessInfo {
                display_url: expected_url.to_string(),
                tailscale_state: WebRemoteTailscaleState::Unavailable,
                serve_command: None,
                serve_requires_loopback_bind: false,
                bind: bind.to_string(),
                port: 8765,
            }
        );
    }
}

#[test]
fn dispatch_web_remote_routes_new_commands_and_preserves_fallback() {
    for (cmd, expected_field) in [
        ("get_web_remote_access_info", "`settings`"),
        ("copy_web_remote_url", "`wsHandle`"),
    ] {
        let (response, calls) = crate::test_support::invoke_counting_fallback(
            tauri::test::mock_builder(),
            |invoke, fallback| dispatch_web_remote(invoke, &fallback),
            cmd,
            json!({}),
        );
        assert_eq!(calls, 0, "{cmd} handled by dispatch_web_remote");
        let err = response.unwrap_err();
        let message = err.as_str().expect("string error");
        assert!(message.contains("state not managed"), "{cmd}: {message}");
        assert!(message.contains(expected_field), "{cmd}: {message}");
        assert!(message.contains(&format!("`{cmd}`")), "{cmd}: {message}");
    }

    for cmd in [
        "list_sessions",
        "get_web_remote_access_inf",
        "Get_web_remote_access_info",
        "copy_web_remote_ur",
        "copy_web_remote_url_x",
    ] {
        let (response, calls) = crate::test_support::invoke_counting_fallback(
            tauri::test::mock_builder(),
            |invoke, fallback| dispatch_web_remote(invoke, &fallback),
            cmd,
            json!({}),
        );
        assert!(response.is_err(), "{cmd} stays unhandled");
        assert_eq!(calls, 1, "{cmd} reaches fallback once");
    }

    for result in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let fallback = move |invoke: tauri::ipc::Invoke<tauri::test::MockRuntime>| {
            counted.fetch_add(1, Ordering::SeqCst);
            if result {
                invoke.resolver.resolve("fallback");
            }
            result
        };
        let response = crate::test_support::mock_ipc_response(
            tauri::test::mock_builder()
                .invoke_handler(move |invoke| dispatch_web_remote(invoke, &fallback)),
            "list_sessions",
            json!({}),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        if result {
            assert_eq!(
                response.unwrap().deserialize::<String>().unwrap(),
                "fallback"
            );
        } else {
            assert!(response.is_err(), "an unhandled command stays unhandled");
        }
    }
}

#[test]
fn lib_routes_web_remote_between_audio_sink_and_history() {
    let lib = include_str!("../../../lib.rs");
    let start = lib.find("fn observe_invokes").expect("observer");
    let observer = &lib[start..start + lib[start..].find("\n    }\n").expect("end")];
    let audio_sink = observer
        .find("commands::audio_sink::dispatch(")
        .expect("audio sink dispatch");
    let web_remote = observer
        .find("commands::config::dispatch_web_remote(")
        .expect("web remote dispatch");
    let history = observer
        .find("commands::context_history::dispatch(")
        .expect("history dispatch");
    assert!(audio_sink < web_remote, "after audio sink");
    assert!(web_remote < history, "before history");
    assert_eq!(
        lib.matches("commands::config::dispatch_web_remote(")
            .count(),
        1
    );
}
