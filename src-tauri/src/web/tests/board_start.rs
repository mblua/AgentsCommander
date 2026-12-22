use super::*;
use crate::commands::config::WEB_SERVER_NOT_LOCAL;
use crate::commands::question_board::start_board_server;
use crate::config::settings::{AppSettings, SettingsState};

async fn configure(settings: &SettingsState, bind: &str, port: u16, enabled: bool) {
    let mut settings = settings.write().await;
    settings.web_server_enabled = enabled;
    settings.web_server_bind = bind.to_string();
    settings.web_server_port = port;
}

fn counting_saver(
    saves: &AtomicUsize,
) -> impl FnOnce(&AppSettings) -> Result<AppSettings, String> + '_ {
    |candidate| {
        saves.fetch_add(1, Ordering::SeqCst);
        Ok(candidate.clone())
    }
}

async fn within(click: impl Future<Output = Result<bool, String>>) -> Result<bool, String> {
    tokio::time::timeout(Duration::from_secs(5), click)
        .await
        .expect("the click did not finish")
}

async fn free_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

// One app for every case: GTK refuses a second one in the same process.
#[tokio::test]
async fn a_board_click_never_opens_a_bind_that_is_not_loopback() {
    let (app, state) = real_adapter_state();
    let handle = manage_board_states(&app, &state);
    let saves = AtomicUsize::new(0);
    for (bind, enabled) in [
        ("0.0.0.0", false),
        ("0.0.0.0", true),
        ("::", false),
        ("192.168.1.50", false),
        ("not-an-ip", false),
    ] {
        let port = free_port().await;
        configure(&state.settings, bind, port, enabled).await;
        let result = within(start_board_server(app.handle(), counting_saver(&saves))).await;
        assert_eq!(result, Err(WEB_SERVER_NOT_LOCAL.to_string()), "{bind}");
        stopped_generation(&handle).await;
        assert!(handle.last_bind_failure().is_none(), "{bind}");
        assert_eq!(saves.load(Ordering::SeqCst), 0, "{bind}");
        let saved = state.settings.read().await.web_server_enabled;
        assert_eq!(saved, enabled, "{bind}");
        tokio::net::TcpListener::bind(("0.0.0.0", port))
            .await
            .unwrap_or_else(|error| panic!("{bind} left a listener: {error}"));
    }
}

#[tokio::test]
async fn a_board_click_opens_the_configured_loopback_endpoint() {
    let (app, state) = real_adapter_state();
    let handle = manage_board_states(&app, &state);
    let saves = AtomicUsize::new(0);
    let port = free_port().await;
    configure(&state.settings, "127.0.0.1", port, false).await;
    let result = within(start_board_server(app.handle(), counting_saver(&saves))).await;
    assert_eq!(result, Ok(false));
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.lifecycle, crate::WebServerLifecycle::Running);
    assert_eq!(snapshot.endpoint, Some(("127.0.0.1".to_string(), port)));
    assert_eq!(saves.load(Ordering::SeqCst), 1);
    assert!(state.settings.read().await.web_server_enabled);
    drop(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    assert_eq!(handle.begin_stop().unwrap().wait().await, Ok(()));
    stopped_generation(&handle).await;
}
