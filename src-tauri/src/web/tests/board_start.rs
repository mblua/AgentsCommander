use super::*;
use crate::commands::config::WEB_SERVER_NOT_LOCAL;
use crate::commands::question_board::start_board_page;
use crate::config::settings::{load_settings, settings_fixture_path, AppSettings, SettingsState};
use std::collections::BTreeMap;
use std::path::Path;

// One app per test process: GTK refuses a second one.

async fn configure(settings: &SettingsState, bind: &str, port: u16, enabled: bool) {
    let mut settings = settings.write().await;
    settings.web_server_enabled = enabled;
    settings.web_server_bind = bind.to_string();
    settings.web_server_port = port;
}

async fn within<T>(click: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), click)
        .await
        .expect("the click did not finish")
}

async fn free_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

fn board_url(port: u16) -> Result<String, String> {
    Ok(format!(
        "http://127.0.0.1:{port}/?window=questions&remoteToken={TOKEN}"
    ))
}

async fn stop(handle: &crate::WebServerHandle) {
    assert_eq!(handle.begin_stop().unwrap().wait().await, Ok(()));
    stopped_generation(handle).await;
}

#[tokio::test]
async fn a_board_click_never_opens_a_bind_that_is_not_loopback() {
    let (app, state) = real_adapter_state();
    let handle = manage_board_states(&app, &state);
    for (bind, enabled) in [
        ("0.0.0.0", false),
        ("0.0.0.0", true),
        ("::", false),
        ("192.168.1.50", false),
        ("not-an-ip", false),
    ] {
        let port = free_port().await;
        configure(&state.settings, bind, port, enabled).await;
        let result = within(start_board_page(app.handle())).await;
        assert_eq!(result, Err(WEB_SERVER_NOT_LOCAL.to_string()), "{bind}");
        stopped_generation(&handle).await;
        assert!(handle.last_bind_failure().is_none(), "{bind}");
        tokio::net::TcpListener::bind(("0.0.0.0", port))
            .await
            .unwrap_or_else(|error| panic!("{bind} left a listener: {error}"));
    }
}

#[tokio::test]
async fn a_board_click_opens_the_running_server_whatever_the_settings_say() {
    let (app, state) = real_adapter_state();
    let handle = manage_board_states(&app, &state);
    let port = free_port().await;
    configure(&state.settings, "127.0.0.1", port, false).await;
    let menu = begin_test_generation(&handle, &state, app.handle());
    assert_eq!(menu.wait().await, Ok(true));
    let before = handle.snapshot();
    configure(&state.settings, "0.0.0.0", free_port().await, false).await;
    assert_eq!(
        within(start_board_page(app.handle())).await,
        board_url(port)
    );
    assert_eq!(handle.snapshot(), before);
    stop(&handle).await;
}

/// Name and bytes of every file in the settings folder.
fn folder_files(folder: &Path) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
    let entries = std::fs::read_dir(folder).unwrap().map(Result::unwrap);
    entries
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| (entry.file_name(), std::fs::read(entry.path()).unwrap()))
        .collect()
}

// Runs in child processes: the app resolves its settings folder once per process.
#[tokio::test]
async fn board_clicks_start_one_server_and_change_no_settings_file() {
    const NAME: &str = concat!(
        module_path!(),
        "::board_clicks_start_one_server_and_change_no_settings_file"
    );
    const CASES: [&str; 2] = ["personal-bind", "personal-bind-and-off"];
    let Some(scenario) = crate::test_support::case_child(NAME, &CASES) else {
        for scenario in CASES {
            crate::test_support::run_case(NAME, scenario, Vec::new(), |_| {});
        }
        return;
    };
    let folder = crate::config::config_dir().unwrap();
    let configured = std::env::var_os("AGENTSCOMMANDER_TEST_CONFIG_DIR").unwrap();
    assert_eq!(
        folder.canonicalize().unwrap(),
        Path::new(&configured).canonicalize().unwrap()
    );
    let port = free_port().await;
    let base = AppSettings {
        web_server_bind: "0.0.0.0".to_string(),
        web_server_port: port,
        ..AppSettings::default()
    };
    let base_path = settings_fixture_path(&folder);
    std::fs::write(&base_path, serde_json::to_vec_pretty(&base).unwrap()).unwrap();
    // Without `webServerEnabled` here, a save of `true` would show in the base file.
    let personal = match scenario {
        "personal-bind" => r#"{"webServerBind":"127.0.0.1"}"#,
        _ => r#"{"webServerBind":"127.0.0.1","webServerEnabled":false}"#,
    };
    let personal_path = folder.join("settings.50.personal.no-git.json");
    std::fs::write(&personal_path, personal).unwrap();

    let (app, state) = real_adapter_state();
    let handle = manage_board_states(&app, &state);
    let loaded = load_settings();
    assert_eq!(loaded.web_server_bind, "127.0.0.1");
    assert!(!loaded.web_server_enabled);
    *state.settings.write().await = loaded;

    let before = folder_files(&folder);
    for path in [&base_path, &personal_path] {
        assert!(before.contains_key(path.file_name().unwrap()), "{path:?}");
    }
    let click = || within(start_board_page(app.handle()));
    let (first, second) = tokio::join!(click(), click());
    assert_eq!(first, board_url(port));
    assert_eq!(second, first);
    assert_eq!(click().await, first);
    assert_eq!(handle.snapshot().generation, Some(1));
    drop(TcpStream::connect(("127.0.0.1", port)).await.unwrap());

    assert!(folder_files(&folder) == before, "a settings file changed");
    assert!(!state.settings.read().await.web_server_enabled);
    assert!(!load_settings().web_server_enabled);
    stop(&handle).await;
    crate::test_support::case_done(NAME, scenario);
}
