use super::mailbox::{action_requires_orchestrator, response_json};
use super::*;

fn normalized(input: &str) -> String {
    normalize_url(input)
        .expect("url should normalize")
        .to_string()
}

#[test]
fn keeps_http_https_file_and_about_urls() {
    assert_eq!(
        normalized("https://example.com/a?b=1"),
        "https://example.com/a?b=1"
    );
    assert_eq!(
        normalized("http://localhost:3000/"),
        "http://localhost:3000/"
    );
    assert_eq!(normalized("about:blank"), "about:blank");
    assert_eq!(
        normalized("file:///tmp/diagram.html"),
        "file:///tmp/diagram.html"
    );
}

#[test]
fn adds_a_scheme_to_bare_hosts() {
    assert_eq!(
        normalized("  example.com/docs  "),
        "https://example.com/docs"
    );
    assert_eq!(normalized("localhost:5173"), "http://localhost:5173/");
    assert_eq!(normalized("127.0.0.1:8080/x"), "http://127.0.0.1:8080/x");
}

#[cfg(windows)]
#[test]
fn turns_absolute_windows_paths_into_file_urls() {
    assert_eq!(
        normalized(r"C:\diagrams\flow.html"),
        "file:///C:/diagrams/flow.html"
    );
}

#[cfg(not(windows))]
#[test]
fn turns_absolute_unix_paths_into_file_urls() {
    assert_eq!(
        normalized("/tmp/diagrams/flow.html"),
        "file:///tmp/diagrams/flow.html"
    );
}

#[test]
fn rejects_scripts_blanks_and_unknown_input() {
    for input in [
        "",
        "   ",
        "javascript:alert(1)",
        "javascript:a.b",
        "data:text/html,<b>x</b>",
        "ftp://example.com",
        "not a url",
        "intranet",
    ] {
        assert!(
            normalize_url(input).is_err(),
            "{input:?} should be rejected"
        );
    }
}

#[cfg(not(target_os = "linux"))]
#[test]
fn screen_rect_offsets_by_the_client_origin_and_never_collapses() {
    let bounds = PaneBounds {
        x: 10.4,
        y: 20.6,
        width: 300.0,
        height: 0.0,
    };
    assert_eq!(screen_rect((100, -50), bounds), (110, -29, 300, 1));
}

#[cfg(target_os = "linux")]
#[test]
fn logical_rect_divides_by_scale_and_never_collapses() {
    let bounds = PaneBounds {
        x: 21.0,
        y: 41.0,
        width: 600.0,
        height: 0.0,
    };
    assert_eq!(logical_rect(bounds, 2.0), (11, 21, 300, 1));
    assert_eq!(logical_rect(bounds, 0.0), (21, 41, 600, 1));
    // AC-5899-001 at 130 % zoom: CSS rect x devicePixelRatio 1.3, monitor scale 1.
    let measured = PaneBounds {
        x: 0.0,
        y: 89.362,
        width: 2010.814,
        height: 1300.637,
    };
    assert_eq!(logical_rect(measured, 1.0), (0, 89, 2011, 1301));
}

#[test]
fn history_script_moves_one_step_at_most() {
    assert_eq!(history_script(-1), "history.go(-1)");
    assert_eq!(history_script(1), "history.go(1)");
    assert_eq!(history_script(-7), "history.go(-1)");
    assert_eq!(history_script(9), "history.go(1)");
}

#[test]
fn snapshot_defaults_to_a_blank_hidden_page() {
    let snapshot = WebBrowserState::default().with(|model| model.snapshot());
    let expected = WebBrowserSnapshot {
        url: DEFAULT_URL.to_string(),
        title: String::new(),
        loading: false,
        visible: false,
    };
    assert_eq!(snapshot, expected);
}

#[test]
fn only_status_is_open_to_every_agent() {
    assert!(is_web_browser_action(Some(WEB_BROWSER_NAVIGATE_ACTION)));
    assert!(is_web_browser_action(Some(WEB_BROWSER_RELOAD_ACTION)));
    assert!(is_web_browser_action(Some(WEB_BROWSER_STATUS_ACTION)));
    assert!(!is_web_browser_action(Some("raise-hand")));
    assert!(!is_web_browser_action(None));
    assert!(action_requires_orchestrator(WEB_BROWSER_NAVIGATE_ACTION));
    assert!(action_requires_orchestrator(WEB_BROWSER_RELOAD_ACTION));
    assert!(!action_requires_orchestrator(WEB_BROWSER_STATUS_ACTION));
}

#[test]
fn response_carries_the_snapshot() {
    let snapshot = WebBrowserSnapshot {
        url: "https://example.com/".to_string(),
        title: "Example".to_string(),
        loading: true,
        visible: true,
    };
    let response = response_json(WEB_BROWSER_STATUS_ACTION, &snapshot);
    assert_eq!(response["action"], WEB_BROWSER_STATUS_ACTION);
    assert_eq!(response["status"], "ok");
    assert_eq!(response["url"], "https://example.com/");
    assert_eq!(response["title"], "Example");
    assert_eq!(response["loading"], true);
    assert_eq!(response["visible"], true);
}

#[test]
fn app_origins_are_refused() {
    let dev = Url::parse("http://localhost:1420").unwrap();
    for input in [
        "http://tauri.localhost/",
        "https://tauri.localhost/x",
        "HTTP://TAURI.LOCALHOST/",
        "http://tauri.localhost./",
        "http://tauri.localhost:8080/",
        "http://ipc.localhost/cmd",
        "http://asset.localhost/f",
        "tauri://localhost/",
        "ipc://localhost/",
        "http://localhost:1420/x",
    ] {
        assert!(
            is_app_origin(&Url::parse(input).unwrap(), Some(&dev)),
            "{input}"
        );
    }
}

#[test]
fn external_pages_stay_allowed() {
    let dev = Url::parse("http://localhost:1420").unwrap();
    for input in [
        "https://example.com/",
        "http://localhost:3000/",
        "http://127.0.0.1:1420/",
        "http://tauri.localhost.example.com/",
        "about:blank",
        "file:///tmp/a.html",
    ] {
        assert!(
            !is_app_origin(&Url::parse(input).unwrap(), Some(&dev)),
            "{input}"
        );
    }
    assert!(!is_app_origin(
        &Url::parse("http://localhost:1420/").unwrap(),
        None
    ));
}

#[test]
fn navigation_entry_points_refuse_the_app_origin() {
    let app = tauri::test::mock_app();
    let h = app.handle();
    assert!(navigate_to(h, "http://tauri.localhost/")
        .unwrap_err()
        .contains("refused"));
    assert!(agent_navigate(h, "http://ipc.localhost/")
        .unwrap_err()
        .contains("refused"));
    assert_eq!(snapshot(h).url, "about:blank");
    assert!(navigate_to(h, "https://example.com/").is_ok());
    assert_eq!(snapshot(h).url, "https://example.com/");
}

#[tauri::command]
fn acl_probe() -> &'static str {
    "ok"
}

fn acl_app() -> tauri::App<tauri::test::MockRuntime> {
    // The real ACL context macro emits process::exit on configuration errors.
    #[expect(clippy::exit, reason = "Tauri context macro expansion")]
    let context = tauri::generate_context!(test = true, assets = tauri::test::noop_assets());
    let app = tauri::test::mock_builder()
        .invoke_handler(tauri::generate_handler![acl_probe])
        .build(context)
        .expect("ACL mock app");
    for label in [WEB_BROWSER_WINDOW_LABEL, "main"] {
        WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap();
    }
    app
}

const LOCAL: &str = crate::test_support::LOCAL_IPC_ORIGIN;

fn invoke(
    webview: &WebviewWindow<tauri::test::MockRuntime>,
    command: &str,
    url: &str,
) -> Result<tauri::ipc::InvokeResponseBody, serde_json::Value> {
    tauri::test::get_ipc_response(
        webview,
        tauri::webview::InvokeRequest {
            cmd: command.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: url.parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(serde_json::json!({})),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
}

#[test]
fn remote_pages_in_the_browser_cannot_call_commands() {
    let app = acl_app();
    let browser = app.get_webview_window(WEB_BROWSER_WINDOW_LABEL).unwrap();
    for command in ["acl_probe", "plugin:app|version", "plugin:dialog|message"] {
        let error = invoke(&browser, command, "https://example.com/").unwrap_err();
        assert!(
            error.to_string().contains("not allowed"),
            "{command}: {error}"
        );
    }
}

#[test]
fn local_origin_is_the_positive_control() {
    let app = acl_app();
    let browser = app.get_webview_window(WEB_BROWSER_WINDOW_LABEL).unwrap();
    let body = invoke(&browser, "acl_probe", LOCAL).unwrap();
    assert_eq!(body.deserialize::<String>().unwrap(), "ok");
    let main = app.get_webview_window("main").unwrap();
    assert!(invoke(&main, "plugin:app|version", LOCAL).is_ok());
}

#[test]
fn a_remote_capability_flips_the_rejection() {
    let app = acl_app();
    app.add_capability(
        r#"{
        "identifier":"probe-remote", "windows":["web-browser"],
        "remote":{"urls":["https://example.com/*"]},
        "permissions":["core:app:allow-version","dialog:allow-message"]
    }"#,
    )
    .unwrap();
    let browser = app.get_webview_window(WEB_BROWSER_WINDOW_LABEL).unwrap();
    assert!(invoke(&browser, "plugin:app|version", "https://example.com/").is_ok());
    let error = invoke(&browser, "plugin:dialog|message", "https://example.com/").unwrap_err();
    assert!(!error.to_string().contains("not allowed"), "{error}");
    // Without an app ACL manifest, no capability can grant app commands remotely.
    let error = invoke(&browser, "acl_probe", "https://example.com/").unwrap_err();
    assert!(error.to_string().contains("not allowed"), "{error}");
}

#[test]
fn redact_remote_token_drops_only_the_token() {
    let token = uuid::Uuid::new_v4();
    assert_eq!(
        redact_remote_token(&format!(
            "http://127.0.0.1:7777/?window=questions&remoteToken={token}"
        )),
        "http://127.0.0.1:7777/?window=questions"
    );
    assert_eq!(
        redact_remote_token("http://127.0.0.1:7777/?remoteToken=x"),
        "http://127.0.0.1:7777/"
    );
    assert_eq!(
        redact_remote_token("https://example.com/p?a=1&b=2"),
        "https://example.com/p?a=1&b=2"
    );
}

fn token_snapshot() -> WebBrowserSnapshot {
    let token = uuid::Uuid::new_v4();
    BrowserModel {
        url: Some(format!(
            "http://127.0.0.1:7777/?window=questions&remoteToken={token}"
        )),
        ..Default::default()
    }
    .snapshot()
}

#[test]
fn the_snapshot_url_carries_no_remote_token() {
    assert_eq!(
        token_snapshot().url,
        "http://127.0.0.1:7777/?window=questions"
    );
}

#[test]
fn the_agent_visible_status_reply_carries_no_remote_token() {
    let reply =
        crate::phone::mailbox::browser::response_json("web-browser-status", &token_snapshot());
    let url = reply["url"].as_str().expect("url is a string");
    assert!(!url.contains("remoteToken"), "{url}");
}

#[test]
fn board_requires_http_ip_root_and_first_window_questions() {
    for (url, addr) in [
        (
            "http://127.0.0.1:4111/?window=questions&remoteToken=x",
            "127.0.0.1:4111",
        ),
        ("http://[::1]:4111/?window=questions", "[::1]:4111"),
        ("http://192.168.1.5/?window=questions", "192.168.1.5:80"),
    ] {
        assert_eq!(
            board_page_address(&Url::parse(url).unwrap()),
            Some(addr.parse().unwrap())
        );
    }
    for url in [
        "https://127.0.0.1:4111/?window=questions",
        "http://localhost:4111/?window=questions",
        "http://127.0.0.1.evil.example:4111/?window=questions",
        "http://evil.example:4111/?window=questions",
        "http://127.0.0.1:4111/x?window=questions",
        "http://127.0.0.1:4111/?window=browser&window=questions",
        "http://127.0.0.1:4111/",
        "file:///?window=questions",
        "about:blank",
    ] {
        assert_eq!(board_page_address(&Url::parse(url).unwrap()), None, "{url}");
    }
}

#[test]
fn loads_update_optional_automation_page() {
    use crate::testability::ui_automation::UiAutomationState;
    use crate::web::broadcast::WsBroadcaster;
    let tmp = tempfile::tempdir().unwrap();
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let board = Url::parse("http://127.0.0.1:4111/?window=questions").unwrap();
    record_page_load(app.handle(), &board, PageLoadEvent::Finished);
    app.manage(AutomationPage::new(UiAutomationState::new(
        true,
        tmp.path().into(),
    )));
    let page = app.state::<AutomationPage>();
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    page.ready(&a, None).unwrap();
    let ep = Some(("127.0.0.1", 4111));
    record_page_load(app.handle(), &board, PageLoadEvent::Finished);
    assert!(page.is_live(ep));
    record_page_load(app.handle(), &board, PageLoadEvent::Started);
    assert!(!page.is_live(ep));
    let away = Url::parse("https://example.com/").unwrap();
    record_page_load(app.handle(), &away, PageLoadEvent::Finished);
    assert!(!page.is_live(ep));
}

const BOARD: &str = "http://127.0.0.1:4111/?window=questions&remoteToken=x";

/// A running web server that publishes `bind:port` without opening a socket.
async fn running_server(bind: &'static str, port: u16) -> WebServerHandle {
    let server = WebServerHandle::default();
    let lifecycle = server.clone();
    let start = server.begin_start(
        crate::shutdown::ShutdownSignal::new(),
        |future| drop(tauri::async_runtime::spawn(future)),
        move |generation, _admission, token| async move {
            assert!(lifecycle.publish_effective_endpoint(generation, bind.into(), port));
            Ok(Some(crate::web_server::ServerTask::from_native(
                tauri::async_runtime::spawn(async move { token.cancelled().await }),
            )))
        },
    );
    assert_eq!(start.wait().await, Ok(true));
    server
}

fn app_with_server(server: WebServerHandle) -> tauri::App<tauri::test::MockRuntime> {
    let app = tauri::test::mock_app();
    app.manage(server);
    app
}

fn load(app: &tauri::App<tauri::test::MockRuntime>, url: &str, event: PageLoadEvent) {
    record_page_load(app.handle(), &Url::parse(url).unwrap(), event);
}

/// Where a new-window link to `url` opens, with the dev server on `localhost:1420`.
fn link_target(app: &tauri::App<tauri::test::MockRuntime>, url: &str) -> NewWindowTarget {
    let dev = Url::parse("http://localhost:1420").unwrap();
    new_window_target(app.handle(), &Url::parse(url).unwrap(), Some(&dev))
}

#[tokio::test]
async fn board_links_open_in_the_default_browser() {
    let app = app_with_server(running_server("127.0.0.1", 4111).await);
    load(&app, BOARD, PageLoadEvent::Started);
    for url in [
        "https://example.com/",
        "http://127.0.0.1:5361/es/",
        "http://localhost:1420/",
    ] {
        assert_eq!(
            link_target(&app, url),
            NewWindowTarget::DefaultBrowser,
            "{url}"
        );
    }
    for url in [
        "file:///etc/passwd",
        "mailto:a@b.c",
        "about:blank",
        "tauri://localhost/",
    ] {
        assert_eq!(link_target(&app, url), NewWindowTarget::Refused, "{url}");
    }
}

#[tokio::test]
async fn a_wildcard_bind_serves_the_board_on_loopback() {
    let app = app_with_server(running_server("0.0.0.0", 4111).await);
    load(&app, BOARD, PageLoadEvent::Started);
    assert_eq!(
        link_target(&app, "https://example.com/"),
        NewWindowTarget::DefaultBrowser
    );
}

#[tokio::test]
async fn links_of_other_pages_keep_loading_in_place() {
    let app = app_with_server(running_server("127.0.0.1", 4111).await);
    for page in [
        "https://example.com/",
        "http://127.0.0.1:4112/?window=questions",
        "http://192.168.1.5:4111/?window=questions",
        "http://127.0.0.1:4111/?window=browser",
    ] {
        load(&app, page, PageLoadEvent::Started);
        assert_eq!(
            link_target(&app, "https://example.org/"),
            NewWindowTarget::InPlace,
            "{page}"
        );
        assert_eq!(
            link_target(&app, "http://tauri.localhost/"),
            NewWindowTarget::Refused,
            "{page}"
        );
    }
}

#[test]
fn a_board_needs_a_running_server() {
    for app in [
        tauri::test::mock_app(),
        app_with_server(WebServerHandle::default()),
    ] {
        load(&app, BOARD, PageLoadEvent::Started);
        assert_eq!(
            link_target(&app, "https://example.com/"),
            NewWindowTarget::InPlace
        );
    }
}

#[tokio::test]
async fn only_a_committed_page_changes_who_opens_links() {
    let away = "https://example.com/";
    let server = running_server("127.0.0.1", 4111).await;
    let app = app_with_server(server.clone());
    let target = || link_target(&app, "https://example.org/");

    load(&app, away, PageLoadEvent::Started);
    navigate_to(app.handle(), BOARD).unwrap();
    assert_eq!(target(), NewWindowTarget::InPlace, "board requested");
    // WebKitGTK sends this when the board is requested while the old page still loads.
    load(&app, BOARD, PageLoadEvent::Finished);
    assert_eq!(target(), NewWindowTarget::InPlace, "finished, no commit");
    load(&app, BOARD, PageLoadEvent::Started);
    assert_eq!(target(), NewWindowTarget::DefaultBrowser, "board committed");

    load(&app, BOARD, PageLoadEvent::Finished);
    assert_eq!(target(), NewWindowTarget::DefaultBrowser, "board finished");
    assert!(server.begin_stop().is_some());
    assert_eq!(target(), NewWindowTarget::DefaultBrowser, "server stopped");
    navigate_to(app.handle(), away).unwrap();
    assert_eq!(target(), NewWindowTarget::DefaultBrowser, "away requested");
    load(&app, away, PageLoadEvent::Started);
    assert_eq!(target(), NewWindowTarget::InPlace, "away committed");
}

#[cfg(target_os = "linux")]
#[test]
fn embed_outcomes() {
    if std::env::var_os("AC_5995_EMBED_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("web_browser::tests::embed_outcomes")
            .env("AC_5995_EMBED_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    #[derive(Default)]
    struct Capture(std::sync::Arc<Mutex<Vec<String>>>);
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, r: &log::Record) {
            let line = r.args().to_string();
            if let Some((prefix, fields)) = line.split_once(" operation=") {
                assert!(prefix.starts_with("[main-embed] label=main atMs="));
                self.0.lock().unwrap().push(fields.to_owned());
            }
        }
        fn flush(&self) {}
    }
    let capture = Capture::default();
    let lines = capture.0.clone();
    log::set_boxed_logger(Box::new(capture)).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    exercise_embed_operations();
    assert_eq!(
        *lines.lock().unwrap(),
        [
            "show stage=scale outcome=error",
            "show stage=lookup outcome=main-absent",
            "show stage=dispatch outcome=error",
            "show stage=await outcome=callback-dropped",
            "show stage=gtk outcome=error",
            "hide stage=lookup outcome=browser-absent",
            "hide stage=lookup outcome=main-absent",
            "hide stage=dispatch outcome=skip",
            "hide stage=lookup outcome=main-absent",
            "hide stage=dispatch outcome=skip",
            "hide stage=lookup outcome=browser-absent",
            "hide stage=dispatch outcome=skip",
            "hide stage=dispatch outcome=before",
            "hide stage=dispatch outcome=accepted",
            "hide stage=gtk outcome=entry",
            "hide stage=page-hide outcome=skip",
            "hide stage=gtk outcome=entry",
            "hide stage=focus-transfer outcome=skip",
            "hide stage=page-hide outcome=before",
            "hide stage=page-hide outcome=done",
            "hide stage=gtk outcome=entry",
            "hide stage=focus-transfer outcome=missing",
            "hide stage=page-hide outcome=before",
            "hide stage=page-hide outcome=done",
            "hide stage=gtk outcome=entry",
            "hide stage=focus-transfer outcome=before",
            "hide stage=focus-transfer outcome=done",
            "hide stage=page-hide outcome=before",
            "hide stage=page-hide outcome=done",
            "show stage=gtk outcome=entry",
            "show stage=vbox-remove outcome=before",
            "show stage=vbox-remove outcome=done",
            "show stage=vbox-wrap outcome=before",
            "show stage=vbox-wrap outcome=done",
            "show stage=focus-restore outcome=before",
            "show stage=focus-restore outcome=done",
            "show stage=page-detach outcome=before",
            "show stage=page-detach outcome=done",
            "show stage=page-attach outcome=before",
            "show stage=page-attach outcome=done",
            "show stage=vbox-remove outcome=before",
            "show stage=vbox-remove outcome=done",
            "show stage=vbox-wrap outcome=before",
            "show stage=vbox-wrap outcome=done",
            "show stage=focus-restore outcome=skip",
            "show stage=gtk outcome=entry",
            "show stage=page-show outcome=before",
            "show stage=page-show outcome=done",
        ]
    );
}

#[cfg(target_os = "linux")]
fn exercise_embed_operations() {
    let trace = EmbedLog("show");
    assert_eq!(trace.scale(Err("bad scale")).unwrap_err(), "bad scale");
    let mut rollbacks = 0;
    tauri::async_runtime::block_on(async {
        let (tx, rx) = tokio::sync::oneshot::channel();
        drop(tx);
        for (result, error) in [
            (trace.lookup(None), "Main window is not available"),
            (
                trace.dispatch(Err("dispatch failed".into())),
                "dispatch failed",
            ),
            (Ok(Some(rx)), "embed callback dropped"),
        ] {
            assert_eq!(
                trace.finish(result, || rollbacks += 1).await.unwrap_err(),
                error
            );
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(trace.complete(Err("inner".into()))).unwrap();
        assert_eq!(
            trace
                .finish(Ok(Some(rx)), || rollbacks += 1)
                .await
                .unwrap_err(),
            "inner"
        );
        trace
            .finish(Ok(None), || panic!("no bounds"))
            .await
            .unwrap();
    });
    assert_eq!(rollbacks, 4);
    let hide = EmbedLog("hide");
    hide.hide(None::<()>, None, |_, _| panic!()).unwrap();
    hide.hide(Some(()), None, |_, _| panic!()).unwrap();
    hide.hide(None, Some(()), |_, _| panic!()).unwrap();
    hide.hide(Some(()), Some(()), |_, _| hide.dispatch(Ok(())))
        .unwrap();
    let mut calls = 0;
    hide.hide_page::<fn()>(|| false, || panic!(), || panic!())
        .unwrap();
    let actions = std::cell::RefCell::new(Vec::new());
    let act = |name| actions.borrow_mut().push(name);
    for focus in [
        Focus::Skip,
        Focus::Missing,
        Focus::Transfer(|| act("focus")),
    ] {
        hide.hide_page(|| true, || Ok(focus), || act("hide"))
            .unwrap();
    }
    trace.enter(false, true);
    trace.overlay(|| act("remove"), || act("wrap"), Some(|| act("restore")));
    trace.attach(Some(|| act("detach")), || act("attach"));
    trace.overlay(|| act("remove"), || act("wrap"), None::<fn()>);
    assert_eq!(
        actions.into_inner(),
        [
            "hide", "hide", "focus", "hide", "remove", "wrap", "restore", "detach", "attach",
            "remove", "wrap",
        ]
    );
    for visible in [false, true, true] {
        trace.enter(true, visible);
        trace.show_page(true, visible, || calls += 1);
    }
    assert_eq!(calls, 3);
}
