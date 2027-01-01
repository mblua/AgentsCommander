use std::net::IpAddr;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::super::{
    deliver_web_remote_url_to_telegram_with, redact_telegram_send_error,
    resolve_telegram_web_base_url, resolve_web_remote_access, run_startup_send_with,
    TelegramDeliveryDeps, WebRemoteTelegramSendResult,
};
use super::*;
use crate::config::settings::{new_settings_state, AppSettings};
use crate::telegram::types::TelegramBotConfig;
use crate::web_server::{WebServerHandle, WebServerLifecycle};

fn bot(id: &str, label: &str, token: &str, chat_id: i64) -> TelegramBotConfig {
    TelegramBotConfig {
        id: id.to_string(),
        label: label.to_string(),
        token: token.to_string(),
        chat_id,
        color: "#000000".to_string(),
    }
}

fn res_of(sent: usize, failed: usize, skipped: usize) -> WebRemoteTelegramSendResult {
    WebRemoteTelegramSendResult {
        sent,
        failed,
        skipped,
    }
}

fn cfg_bots(port: u16, enabled: bool, bots: Vec<TelegramBotConfig>) -> AppSettings {
    AppSettings {
        web_server_enabled: enabled,
        web_server_bind: "127.0.0.1".to_string(),
        web_server_port: port,
        web_server_send_url_to_telegram_on_start: true,
        telegram_bots: bots,
        ..AppSettings::default()
    }
}

fn ifaces(entries: &[(&str, &str)]) -> Vec<(String, IpAddr)> {
    entries
        .iter()
        .map(|(n, ip)| ((*n).to_string(), ip.parse().expect("valid test IP")))
        .collect()
}

fn lock_vec<T>(m: &Mutex<Vec<T>>) -> std::sync::MutexGuard<'_, Vec<T>> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn resolve_telegram_url_prefers_tailscale_and_concrete_binds_without_listing_ifaces() {
    let obs_443 = sample_observation(vec![serve_entry(443, "http://127.0.0.1:8765")]);
    let obs_8443 = sample_observation(vec![serve_entry(8443, "http://127.0.0.1:8765")]);
    let obs_none = sample_observation(Vec::new());
    let https_443 = format!("https://{TEST_DNS}");
    let https_8443 = format!("https://{TEST_DNS}:8443");
    let http_direct = format!("http://{TEST_DNS}:8765");

    let cases: [(&str, Option<&TailscaleObservation>, &str); 11] = [
        ("127.0.0.1", Some(&obs_443), &https_443),
        ("127.0.0.1", Some(&obs_8443), &https_8443),
        ("0.0.0.0", Some(&obs_none), &http_direct),
        ("[::]", Some(&obs_none), &http_direct),
        ("100.64.0.1", Some(&obs_none), &http_direct),
        ("127.0.0.1", Some(&obs_none), "http://127.0.0.1:8765"),
        ("127.0.0.1", None, "http://127.0.0.1:8765"),
        ("[::1]", None, "http://[::1]:8765"),
        ("192.168.1.50", None, "http://192.168.1.50:8765"),
        ("192.168.1.50", Some(&obs_none), "http://192.168.1.50:8765"),
        ("[2001:db8::5]", None, "http://[2001:db8::5]:8765"),
    ];
    for (bind, obs, expected) in cases {
        let calls = AtomicUsize::new(0);
        let url = resolve_telegram_web_base_url(bind, 8765, obs, || {
            calls.fetch_add(1, Ordering::SeqCst);
            ifaces(&[("Ethernet", "192.168.1.99")])
        })
        .expect("resolve URL");
        assert_eq!(url, expected, "bind={bind}");
        assert_eq!(calls.load(Ordering::SeqCst), 0, "bind={bind}");
    }

    let calls = AtomicUsize::new(0);
    let err = resolve_telegram_web_base_url("not-an-ip", 8765, None, || {
        calls.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    })
    .unwrap_err();
    assert!(err.starts_with("Invalid web server bind address '"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn resolve_telegram_url_wildcard_ipv4_prefers_physical_and_falls_back_to_loopback() {
    let calls = AtomicUsize::new(0);
    let mixed = resolve_telegram_web_base_url("0.0.0.0", 8765, None, || {
        calls.fetch_add(1, Ordering::SeqCst);
        ifaces(&[
            ("vEthernet (WSL)", "172.20.0.1"),
            ("docker0", "172.17.0.1"),
            ("lo", "127.0.0.1"),
            ("Ethernet", "169.254.10.20"),
            ("Ethernet", "0.0.0.0"),
            ("Ethernet", "224.0.0.1"),
            ("Ethernet", "255.255.255.255"),
            ("Ethernet", "2001:db8::9"),
            ("Wi-Fi", "192.168.1.10"),
            ("Ethernet", "192.168.1.20"),
        ])
    })
    .expect("wildcard IPv4 physical");
    assert_eq!(mixed, "http://192.168.1.20:8765");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let virtual_only = resolve_telegram_web_base_url("0.0.0.0", 8765, None, || {
        ifaces(&[("docker0", "172.17.0.1"), ("br-net", "172.18.0.1")])
    })
    .expect("wildcard IPv4 virtual-only");
    assert_eq!(virtual_only, "http://172.18.0.1:8765");

    let fallback = resolve_telegram_web_base_url("0.0.0.0", 8765, None, || {
        ifaces(&[
            ("lo", "127.0.0.1"),
            ("Ethernet", "169.254.1.2"),
            ("Ethernet", "0.0.0.0"),
            ("Ethernet", "224.0.0.2"),
            ("Ethernet", "255.255.255.255"),
            ("Ethernet", "2001:db8::9"),
        ])
    })
    .expect("wildcard IPv4 fallback");
    assert_eq!(fallback, "http://127.0.0.1:8765");

    let copy_url = resolve_web_remote_access("0.0.0.0", 8765, None).expect("Copy URL unchanged");
    assert_eq!(copy_url.display_url, "http://127.0.0.1:8765");
}

#[test]
fn resolve_telegram_url_wildcard_ipv6_enforces_strict_address_family_symmetry() {
    let calls = AtomicUsize::new(0);
    let physical_v6 = resolve_telegram_web_base_url("[::]", 8765, None, || {
        calls.fetch_add(1, Ordering::SeqCst);
        ifaces(&[
            ("vEthernet (WSL)", "fd00::1"),
            ("Ethernet", "192.168.1.50"),
            ("Ethernet", "::1"),
            ("Ethernet", "::"),
            ("Ethernet", "ff02::1"),
            ("Ethernet", "fe80::1"),
            ("Ethernet", "febf::1"),
            ("Ethernet", "::ffff:127.0.0.1"),
            ("Ethernet", "::ffff:192.168.1.50"),
            ("eth0", "fd12::1"),
            ("Ethernet", "2001:db8::50"),
        ])
    })
    .expect("wildcard IPv6 physical");
    assert_eq!(physical_v6, "http://[2001:db8::50]:8765");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let virtual_v6 = resolve_telegram_web_base_url("::", 8765, None, || {
        ifaces(&[("Ethernet", "192.168.1.50"), ("docker0", "fd00::2")])
    })
    .expect("wildcard IPv6 virtual-only");
    assert_eq!(virtual_v6, "http://[fd00::2]:8765");

    let ipv4_only_lan = resolve_telegram_web_base_url("[::]", 8765, None, || {
        ifaces(&[
            ("Ethernet", "192.168.1.50"),
            ("Ethernet", "fe80::1"),
            ("Ethernet", "::ffff:127.0.0.1"),
            ("Ethernet", "::ffff:192.168.1.50"),
        ])
    })
    .expect("wildcard IPv6 fallback");
    assert_eq!(ipv4_only_lan, "http://[::1]:8765");
}

async fn deliver_manual<SendFn>(
    handle: &WebServerHandle,
    settings: AppSettings,
    token: &str,
    obs: Option<TailscaleObservation>,
    send: SendFn,
) -> Result<WebRemoteTelegramSendResult, String>
where
    SendFn: Fn(String, i64, String) -> Result<(), String>,
{
    let tok = token.to_string();
    let deps = TelegramDeliveryDeps {
        load_settings: move || {
            let s = settings.clone();
            async move { s }
        },
        read_token: move || Ok(tok),
        probe: move || async move { obs },
        list_interfaces: Vec::new,
        send_message: move |t, chat_id, text| {
            let res = send(t, chat_id, text);
            async move { res }
        },
    };
    deliver_web_remote_url_to_telegram_with(handle, false, deps).await
}

#[tokio::test]
async fn deliver_sends_to_all_complete_bots_including_negative_group_chat_id() {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let bots = vec![
        bot("b1", "Direct", " bot-tok-1 ", 1001),
        bot("b2", "Supergroup", "bot-tok-2", -1_001_234_567_890),
    ];
    let sent = Arc::new(Mutex::new(Vec::<(String, i64, String)>::new()));
    let rec = Arc::clone(&sent);
    let obs = Some(sample_observation(vec![serve_entry(
        443,
        "http://127.0.0.1:8765",
    )]));

    let cfg = cfg_bots(8765, true, bots);
    let result = deliver_manual(&handle, cfg, TEST_TOKEN_RAW, obs, move |t, id, text| {
        lock_vec(&rec).push((t, id, text));
        Ok(())
    })
    .await
    .expect("multi-bot send succeeds");

    assert_eq!(result, res_of(2, 0, 0));
    assert_eq!(
        serde_json::to_value(&result).expect("serialize result"),
        json!({ "sent": 2, "failed": 0, "skipped": 0 })
    );

    let expected = format!(
        "AgentsCommander web access:\nhttps://{TEST_DNS}/?window=browser&remoteToken={TEST_TOKEN}"
    );
    let recorded = lock_vec(&sent).clone();
    assert_eq!(recorded.len(), 2);
    assert!(recorded.contains(&("bot-tok-1".to_string(), 1001, expected.clone())));
    assert!(recorded.contains(&("bot-tok-2".to_string(), -1_001_234_567_890, expected)));
    stop_running_handle(&handle).await;
}

#[tokio::test]
async fn deliver_skips_incomplete_bots_and_handles_partial_and_total_failures() {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;

    let mixed = cfg_bots(
        8765,
        true,
        vec![
            bot("ok", "Valid", "tok-ok", 42),
            bot("empty", "NoTok", "", 43),
            bot("ws", "WsTok", "  \t\n ", 44),
            bot("zero", "ZeroChat", "tok-zero", 0),
        ],
    );
    let attempted = Arc::new(Mutex::new(Vec::<i64>::new()));
    let rec = Arc::clone(&attempted);
    let mixed_res = deliver_manual(&handle, mixed, TEST_TOKEN, None, move |_, id, _| {
        lock_vec(&rec).push(id);
        Ok(())
    })
    .await
    .expect("mixed send succeeds");
    assert_eq!(mixed_res, res_of(1, 0, 3));
    assert_eq!(*lock_vec(&attempted), vec![42]);

    let pair = cfg_bots(
        8765,
        true,
        vec![
            bot("b1", "First", "t1", 101),
            bot("b2", "Second", "t2", 202),
        ],
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let pc = Arc::clone(&calls);
    let partial = deliver_manual(&handle, pair.clone(), TEST_TOKEN, None, move |_, id, _| {
        pc.fetch_add(1, Ordering::SeqCst);
        if id == 101 {
            Ok(())
        } else {
            Err("chat not found".to_string())
        }
    })
    .await
    .expect("partial failure returns Ok");
    assert_eq!(calls.swap(0, Ordering::SeqCst), 2);
    assert_eq!(partial, res_of(1, 1, 0));

    let ac = Arc::clone(&calls);
    let all_err = deliver_manual(&handle, pair, TEST_TOKEN, None, move |_, _, _| {
        ac.fetch_add(1, Ordering::SeqCst);
        Err("timeout".to_string())
    })
    .await
    .unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        all_err,
        "Failed to send URL to Telegram (2 bot(s) failed): timeout"
    );
    stop_running_handle(&handle).await;
}

async fn run_counted_delivery(
    handle: &WebServerHandle,
    startup: bool,
    settings: AppSettings,
    token: &str,
) -> (Result<WebRemoteTelegramSendResult, String>, [usize; 4]) {
    let c = Arc::new([0, 0, 0, 0].map(AtomicUsize::new));
    let [c0, c1, c2, c3] = std::array::from_fn(|_| Arc::clone(&c));
    let tok = token.to_string();
    let deps = TelegramDeliveryDeps {
        load_settings: move || {
            let cfg = settings.clone();
            async move { cfg }
        },
        read_token: move || {
            c0[0].fetch_add(1, Ordering::SeqCst);
            Ok(tok)
        },
        probe: move || async move {
            c1[1].fetch_add(1, Ordering::SeqCst);
            None
        },
        list_interfaces: move || {
            c2[2].fetch_add(1, Ordering::SeqCst);
            Vec::new()
        },
        send_message: move |_, _, _| {
            let cs = Arc::clone(&c3);
            async move {
                cs[3].fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        },
    };
    let res = deliver_web_remote_url_to_telegram_with(handle, startup, deps).await;
    (res, [0, 1, 2, 3].map(|i| c[i].load(Ordering::SeqCst)))
}

#[tokio::test]
async fn deliver_prechecks_empty_and_all_incomplete_bots_before_probing() {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;

    let empty = cfg_bots(8765, true, Vec::new());
    let (res, c) = run_counted_delivery(&handle, false, empty, TEST_TOKEN).await;
    assert_eq!(res, Err("No Telegram bots configured.".to_string()));
    assert_eq!(c, [0, 0, 0, 0]);

    let inc = cfg_bots(
        8765,
        true,
        vec![bot("b1", "Ws", "   ", 111), bot("b2", "NoChat", "tok-2", 0)],
    );
    let (res, c) = run_counted_delivery(&handle, false, inc.clone(), TEST_TOKEN).await;
    assert_eq!(
        res,
        Err("No complete Telegram bots configured (missing token or chat ID).".to_string())
    );
    assert_eq!(c, [0, 0, 0, 0]);

    let (res, c) = run_counted_delivery(&handle, true, inc, TEST_TOKEN).await;
    assert_eq!(res, Ok(res_of(0, 0, 2)));
    assert_eq!(c, [0, 0, 0, 0]);
    stop_running_handle(&handle).await;
}

#[tokio::test]
async fn deliver_enforces_pre_probe_enabled_mismatch_and_token_gates() {
    let bots = vec![bot("b1", "Bot", "tok-1", 101)];
    let running = WebServerHandle::default();
    let _admission = start_running_handle(&running, "127.0.0.1", 8765).await;

    let cases = [
        (
            cfg_bots(8765, false, bots.clone()),
            TEST_TOKEN,
            "Web server is not enabled",
            [0, 0, 0, 0],
        ),
        (
            cfg_bots(9999, true, bots.clone()),
            TEST_TOKEN,
            "Web server is not owned by this app process",
            [0, 0, 0, 0],
        ),
        (
            cfg_bots(8765, true, bots),
            "   \n",
            "Web access token is unavailable",
            [1, 0, 0, 0],
        ),
    ];
    for (cfg, tok, expected_err, expected_c) in cases {
        let (res, c) = run_counted_delivery(&running, false, cfg, tok).await;
        assert_eq!(res, Err(expected_err.to_string()));
        assert_eq!(c, expected_c);
    }
    stop_running_handle(&running).await;
}

#[tokio::test]
async fn deliver_enforces_pre_probe_stopped_starting_and_stopping_lifecycles() {
    let cfg = cfg_bots(8765, true, vec![bot("b1", "Bot", "tok-1", 101)]);
    let expected = Err("Web server is not owned by this app process".to_string());

    let stopped = WebServerHandle::default();
    let (res, c) = run_counted_delivery(&stopped, false, cfg.clone(), TEST_TOKEN).await;
    assert_eq!(res, expected);
    assert_eq!(c, [0, 0, 0, 0]);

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
    entered_rx.await.expect("start entered");
    wait_for_lifecycle(&starting, WebServerLifecycle::Starting).await;
    let (res, c) = run_counted_delivery(&starting, false, cfg.clone(), TEST_TOKEN).await;
    assert_eq!(res, expected);
    assert_eq!(c, [0, 0, 0, 0]);
    let _ = release_tx.send(());
    let _ = start_waiter.wait().await;

    let stopping = WebServerHandle::default();
    let admission = start_running_handle(&stopping, "127.0.0.1", 8765).await;
    let retained = admission.try_acquire().expect("admit work");
    let stop_waiter = stopping.begin_stop().expect("begin stop");
    wait_for_lifecycle(&stopping, WebServerLifecycle::Stopping).await;
    let (res, c) = run_counted_delivery(&stopping, false, cfg, TEST_TOKEN).await;
    assert_eq!(res, expected);
    assert_eq!(c, [0, 0, 0, 0]);
    drop(retained);
    stop_waiter.wait().await.expect("stop completed");
}

#[derive(Clone, Copy)]
enum HandleToctou {
    Stop,
    RestartSameEndpoint,
    ChangeEndpoint,
}

#[tokio::test]
async fn deliver_toctou_rejects_handle_stop_restart_and_endpoint_change() {
    for mutation in [
        HandleToctou::Stop,
        HandleToctou::RestartSameEndpoint,
        HandleToctou::ChangeEndpoint,
    ] {
        let handle = WebServerHandle::default();
        let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
        let port = Arc::new(AtomicU16::new(8765));
        let sends = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered_rx) = oneshot::channel();
        let (resume_tx, resume_rx) = oneshot::channel();
        let (port_ref, sends_ref) = (Arc::clone(&port), Arc::clone(&sends));

        let deps = TelegramDeliveryDeps {
            load_settings: move || {
                let p = port_ref.load(Ordering::SeqCst);
                async move { cfg_bots(p, true, vec![bot("b1", "Bot", "t", 7)]) }
            },
            read_token: || Ok(TEST_TOKEN.to_string()),
            probe: || async move {
                let _ = entered_tx.send(());
                let _ = resume_rx.await;
                None
            },
            list_interfaces: Vec::new,
            send_message: move |_, _, _| {
                let c = Arc::clone(&sends_ref);
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }
            },
        };
        let call_fut = deliver_web_remote_url_to_telegram_with(&handle, false, deps);
        let mutate_fut = async {
            entered_rx.await.expect("probe entered");
            match mutation {
                HandleToctou::Stop => stop_running_handle(&handle).await,
                HandleToctou::RestartSameEndpoint => {
                    stop_running_handle(&handle).await;
                    let _ = start_running_handle(&handle, "127.0.0.1", 8765).await;
                }
                HandleToctou::ChangeEndpoint => {
                    stop_running_handle(&handle).await;
                    port.store(8766, Ordering::SeqCst);
                    let _ = start_running_handle(&handle, "127.0.0.1", 8766).await;
                }
            }
            resume_tx.send(()).expect("resume probe");
        };

        let (res, ()) = tokio::join!(call_fut, mutate_fut);
        assert_eq!(
            res,
            Err("Web server is not owned by this app process".to_string())
        );
        assert_eq!(sends.load(Ordering::SeqCst), 0);
        stop_running_handle(&handle).await;
    }
}

async fn run_real_settings_state_toctou<Mutate>(
    startup: bool,
    mutate: Mutate,
) -> (
    Result<WebRemoteTelegramSendResult, String>,
    Vec<(String, i64)>,
)
where
    Mutate: FnOnce(&mut AppSettings),
{
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let state = new_settings_state(cfg_bots(8765, true, vec![bot("old", "Old", "tok-old", 11)]));
    let (entered_tx, entered_rx) = oneshot::channel();
    let (resume_tx, resume_rx) = oneshot::channel();
    let delivered = Arc::new(Mutex::new(Vec::<(String, i64)>::new()));
    let (del_ref, state_ref) = (Arc::clone(&delivered), Arc::clone(&state));

    let deps = TelegramDeliveryDeps {
        load_settings: move || {
            let s = Arc::clone(&state_ref);
            async move { s.read().await.clone() }
        },
        read_token: || Ok(TEST_TOKEN.to_string()),
        probe: || async move {
            let _ = entered_tx.send(());
            let _ = resume_rx.await;
            None
        },
        list_interfaces: Vec::new,
        send_message: move |token, chat_id, _| {
            let rec = Arc::clone(&del_ref);
            async move {
                lock_vec(&rec).push((token, chat_id));
                Ok(())
            }
        },
    };
    let call_fut = deliver_web_remote_url_to_telegram_with(&handle, startup, deps);
    let mutate_fut = async {
        entered_rx.await.expect("probe entered");
        let mut guard = state.write().await;
        mutate(&mut guard);
        drop(guard);
        resume_tx.send(()).expect("resume probe");
    };

    let (result, ()) = tokio::join!(call_fut, mutate_fut);
    stop_running_handle(&handle).await;
    (result, lock_vec(&delivered).clone())
}

#[tokio::test]
async fn deliver_toctou_re_reads_real_settings_state_and_startup_flag_flip() {
    let (res, sent) = run_real_settings_state_toctou(false, |c| {
        c.web_server_enabled = false;
    })
    .await;
    assert_eq!(res, Err("Web server is not enabled".to_string()));
    assert!(sent.is_empty());

    let (res, sent) = run_real_settings_state_toctou(false, |c| {
        c.telegram_bots = vec![bot("new", "New", "tok-new", -1_009_999)];
    })
    .await;
    assert_eq!(res, Ok(res_of(1, 0, 0)));
    assert_eq!(sent, vec![("tok-new".to_string(), -1_009_999)]);

    let (res, sent) = run_real_settings_state_toctou(true, |c| {
        c.web_server_send_url_to_telegram_on_start = false;
    })
    .await;
    assert_eq!(res, Ok(res_of(0, 0, 0)));
    assert!(sent.is_empty());
}

#[tokio::test]
async fn deliver_and_redactor_scrub_bot_tokens_url_and_remote_tokens() {
    let long_tok = "123456:AAHxxx_yyy_zzz";
    let short_tok = "tok-short";
    let full_url = format!("https://{TEST_DNS}/?window=browser&remoteToken={TEST_TOKEN}");
    let leaked = format!(
        "connection refused calling https://api.telegram.org/bot{long_tok}/sendMessage \
         short={short_tok} url={full_url} raw={TEST_TOKEN} extra=remoteToken=other-secret&x=1"
    );
    let secrets = [
        long_tok,
        short_tok,
        full_url.as_str(),
        TEST_TOKEN,
        "other-secret",
    ];

    let direct = redact_telegram_send_error(
        &leaked,
        &full_url,
        TEST_TOKEN,
        &[long_tok.to_string(), short_tok.to_string()],
    );
    assert!(direct.contains("connection refused"));
    for s in secrets {
        assert!(!direct.contains(s), "direct leaked {s}: {direct}");
    }

    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let cfg = cfg_bots(
        8765,
        true,
        vec![
            bot("b1", "Long", long_tok, 101),
            bot("b2", "Short", short_tok, 202),
        ],
    );
    let obs = Some(sample_observation(vec![serve_entry(
        443,
        "http://127.0.0.1:8765",
    )]));
    let err = deliver_manual(&handle, cfg, TEST_TOKEN, obs, move |_, _, _| {
        Err(leaked.clone())
    })
    .await
    .unwrap_err();
    assert!(err.contains("connection refused"), "lost context: {err}");
    for s in secrets {
        assert!(!err.contains(s), "delivery leaked {s}: {err}");
    }
    stop_running_handle(&handle).await;
}

async fn run_startup_case(
    handle: &WebServerHandle,
    cfg: AppSettings,
    token: &str,
    gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    send_outcome: Result<(), String>,
    sends: Arc<AtomicUsize>,
) {
    let tok = token.to_string();
    let deps = TelegramDeliveryDeps {
        load_settings: move || {
            let c = cfg.clone();
            async move { c }
        },
        read_token: move || Ok(tok),
        probe: move || async move {
            if let Some((entered_tx, release_rx)) = gate {
                let _ = entered_tx.send(());
                let _ = release_rx.await;
            }
            None
        },
        list_interfaces: Vec::new,
        send_message: move |_, _, _| {
            let (c, out) = (Arc::clone(&sends), send_outcome.clone());
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                out
            }
        },
    };
    run_startup_send_with(handle, deps).await;
}

#[tokio::test]
async fn startup_send_quiet_noop_non_blocking_cancel_and_error_handling() {
    let handle = WebServerHandle::default();
    let _admission = start_running_handle(&handle, "127.0.0.1", 8765).await;
    let bots = vec![bot("b1", "Bot", "tok-1", 101)];

    for (flag, list) in [(false, bots.clone()), (true, Vec::new())] {
        let mut cfg = cfg_bots(8765, true, list);
        cfg.web_server_send_url_to_telegram_on_start = flag;
        let (res, c) = run_counted_delivery(&handle, true, cfg, TEST_TOKEN).await;
        assert_eq!(res.expect("quiet startup no-op"), res_of(0, 0, 0));
        assert_eq!((c[1], c[3]), (0, 0));
    }

    let cfg = cfg_bots(8765, true, bots);
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let delivered = Arc::new(AtomicUsize::new(0));
    let (h1, c1, d1) = (handle.clone(), cfg.clone(), Arc::clone(&delivered));
    let gate = Some((entered_tx, release_rx));
    let join = tokio::spawn(async move {
        run_startup_case(&h1, c1, TEST_TOKEN, gate, Ok(()), d1).await;
    });
    entered_rx.await.expect("slow probe started");
    assert!(!join.is_finished());
    assert_eq!(delivered.load(Ordering::SeqCst), 0);
    release_tx.send(()).expect("release slow probe");
    tokio::time::timeout(Duration::from_secs(2), join)
        .await
        .expect("task completed")
        .expect("no panic");
    assert_eq!(delivered.load(Ordering::SeqCst), 1);

    let cancel = CancellationToken::new();
    let (c_tx, c_rx) = oneshot::channel();
    let (_never_tx, never_rx) = oneshot::channel::<()>();
    let c_sends = Arc::new(AtomicUsize::new(0));
    let (h2, c2, s2, cc) = (
        handle.clone(),
        cfg.clone(),
        Arc::clone(&c_sends),
        cancel.clone(),
    );
    let c_gate = Some((c_tx, never_rx));
    let c_join = tokio::spawn(async move {
        tokio::select! {
            () = cc.cancelled() => {}
            () = run_startup_case(&h2, c2, TEST_TOKEN, c_gate, Ok(()), s2) => {}
        }
    });
    c_rx.await.expect("cancel probe entered");
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(2), c_join)
        .await
        .expect("cancelled task exited")
        .expect("no panic");
    assert_eq!(c_sends.load(Ordering::SeqCst), 0);

    let err_sends = Arc::new(AtomicUsize::new(0));
    let s3 = Arc::clone(&err_sends);
    run_startup_case(&handle, cfg.clone(), "", None, Ok(()), s3).await;
    assert_eq!(err_sends.load(Ordering::SeqCst), 0);
    let fail = Err("network unreachable".to_string());
    run_startup_case(&handle, cfg, TEST_TOKEN, None, fail, Arc::clone(&err_sends)).await;
    assert_eq!(err_sends.load(Ordering::SeqCst), 1);
    stop_running_handle(&handle).await;
}

#[test]
fn startup_hook_source_guards_enforce_setup_placement_and_no_manual_trigger() {
    let setup = include_str!("../../../../app_run/setup.rs");
    let fn_start = setup
        .find("pub(super) fn start_web_server(")
        .expect("start_web_server in setup.rs");
    let fn_end = fn_start + setup[fn_start..].find("\n}\n").expect("end of fn");
    let start_fn = &setup[fn_start..fn_end];

    let call = "commands::config::spawn_startup_web_url_telegram_send";
    assert_eq!(setup.matches(call).count(), 1);
    assert_eq!(start_fn.matches(call).count(), 1);

    let ok_true = start_fn.find("Ok(true) =>").expect("Ok(true) arm");
    let spawn_pos = start_fn.find(call).expect("startup send call");
    let ok_false = start_fn.find("Ok(false) =>").expect("Ok(false) arm");
    assert!(ok_true < spawn_pos && spawn_pos < ok_false);

    let ok_true_arm = &start_fn[ok_true..ok_false];
    assert!(ok_true_arm.contains("web_server_send_url_to_telegram_on_start"));
    assert!(ok_true_arm.contains("!web_settings.telegram_bots.is_empty()"));
    assert!(!start_fn[ok_false..].contains("spawn_startup_web_url_telegram_send"));

    let web_server = include_str!("../../web_server.rs");
    assert!(!web_server.contains("spawn_startup_web_url_telegram_send"));
}
