use super::*;
use crate::config::settings::new_settings_state;
use crate::WebServerLifecycle;
use std::future::Future;
use std::time::Duration;
use tokio::sync::oneshot;

const LOCAL: &str = "127.0.0.1";
const EXTERNAL: &str = "0.0.0.0";
const PORT: u16 = 4100;

fn settings_with(port: u16) -> SettingsState {
    new_settings_state(AppSettings {
        web_server_bind: LOCAL.to_string(),
        web_server_port: port,
        ..AppSettings::default()
    })
}

/// Starts a fake generation: publishes the endpoint, runs `work`, and on `Ok(true)` serves
/// until it is stopped. Joins the current generation like the real start does.
fn begin_fake<Fut>(
    handle: &WebServerHandle,
    bind: &str,
    port: u16,
    work: impl FnOnce() -> Fut + Send + 'static,
) -> WebServerStartWaiter
where
    Fut: Future<Output = Result<bool, String>> + Send + 'static,
{
    let lifecycle = handle.clone();
    let bind = bind.to_string();
    handle.begin_start(
        crate::shutdown::ShutdownSignal::new(),
        |future| drop(tauri::async_runtime::spawn(future)),
        move |generation, _admission, generation_token| async move {
            assert!(lifecycle.publish_effective_endpoint(generation, bind, port));
            if !work().await? {
                return Ok(None);
            }
            Ok(Some(crate::web_server::ServerTask::from_native(
                tauri::async_runtime::spawn(async move { generation_token.cancelled().await }),
            )))
        },
    )
}

/// Starts a fake generation that serves once the returned sender fires. Returns when its work
/// is already running, so a stop that follows always lands during the start.
async fn begin_held(
    handle: &WebServerHandle,
    bind: &str,
) -> (WebServerStartWaiter, oneshot::Sender<()>) {
    let (enter, entered) = oneshot::channel::<()>();
    let (release, released) = oneshot::channel::<()>();
    let waiter = begin_fake(handle, bind, PORT, || async {
        enter.send(()).unwrap();
        released.await.unwrap();
        Ok(true)
    });
    entered.await.unwrap();
    (waiter, release)
}

fn unexpected_start(handle: &WebServerHandle) -> WebServerStartWaiter {
    begin_fake(handle, LOCAL, PORT + 1, || async {
        panic!("the click must not start another generation")
    })
}

async fn wait_for(handle: &WebServerHandle, expected: WebServerLifecycle) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while handle.snapshot().lifecycle != expected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("web lifecycle did not converge");
}

async fn click(
    handle: &WebServerHandle,
    port: u16,
    start: WebServerStartWaiter,
) -> Result<(), String> {
    let settings = settings_with(port);
    tokio::time::timeout(
        Duration::from_secs(5),
        wait_for_board_server(handle, &settings, start),
    )
    .await
    .expect("the click did not finish")
}

#[tokio::test]
async fn a_click_joins_an_external_start_without_changing_it() {
    let handle = WebServerHandle::default();
    let (menu, release) = begin_held(&handle, EXTERNAL).await;
    let generation = handle.snapshot().generation;
    let joined = unexpected_start(&handle);
    release.send(()).unwrap();
    assert_eq!(click(&handle, PORT, joined).await, Ok(()));
    assert_eq!(menu.wait().await, Ok(true));
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.lifecycle, WebServerLifecycle::Running);
    assert_eq!(snapshot.generation, generation);
    assert_eq!(snapshot.endpoint, Some((EXTERNAL.to_string(), PORT)));
}

#[tokio::test]
async fn a_stop_during_the_start_reports_stopping() {
    let handle = WebServerHandle::default();
    let (start, release) = begin_held(&handle, LOCAL).await;
    assert!(handle.begin_stop().is_some());
    release.send(()).unwrap();
    assert_eq!(click(&handle, PORT, start).await, Err(STOPPING.to_string()));
}

#[tokio::test]
async fn a_click_while_stopping_starts_nothing() {
    let handle = WebServerHandle::default();
    let (stopped_start, release) = begin_held(&handle, LOCAL).await;
    let generation = handle.snapshot().generation;
    let stop = handle.begin_stop().unwrap();
    let start = unexpected_start(&handle);
    assert_eq!(click(&handle, PORT, start).await, Err(STOPPING.to_string()));
    assert_eq!(handle.snapshot().generation, generation);
    release.send(()).unwrap();
    assert!(stopped_start.wait().await.is_err());
    assert_eq!(stop.wait().await, Ok(()));
}

/// Clicks with a start that ends as `outcome` and returns the message shown to the user.
async fn failed_start_message(
    handle: &WebServerHandle,
    port: u16,
    outcome: Result<bool, String>,
) -> String {
    let start = begin_fake(handle, LOCAL, port, || async { outcome });
    click(handle, port, start).await.unwrap_err()
}

#[tokio::test]
async fn a_busy_port_is_named() {
    let listener = tokio::net::TcpListener::bind((LOCAL, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(
        failed_start_message(&WebServerHandle::default(), port, Ok(false)).await,
        format!(
            "Port {port} is already in use by another program. Change it in the web server menu."
        )
    );
}

#[tokio::test]
async fn a_start_without_a_listener_shows_the_recorded_cause_or_asks_to_retry() {
    let listener = tokio::net::TcpListener::bind((LOCAL, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let handle = WebServerHandle::default();
    assert_eq!(
        failed_start_message(&handle, addr.port(), Ok(false)).await,
        NOT_STARTED
    );
    wait_for(&handle, WebServerLifecycle::Stopped).await;
    handle.record_bind_failure(crate::web::StartServerError::BindFailed {
        bind: LOCAL.to_string(),
        addr,
        detail: "access denied".to_string(),
    });
    assert_eq!(
        failed_start_message(&handle, addr.port(), Ok(false)).await,
        format!("The web server could not start on {addr}: access denied")
    );
}

#[tokio::test]
async fn an_unexpected_start_error_is_shown_with_its_detail() {
    let outcome = Err("no dispatcher".to_string());
    assert_eq!(
        failed_start_message(&WebServerHandle::default(), PORT, outcome).await,
        "The web server did not start: no dispatcher"
    );
}

const BOARD_URL: &str = "http://127.0.0.1:4100/?window=questions&remoteToken=a-b_c";

fn query_of(url: &str) -> Vec<(String, String)> {
    let url = tauri::Url::parse(url).unwrap();
    url.query_pairs().into_owned().collect()
}

#[test]
fn a_focused_url_keeps_the_page_and_token_and_round_trips_the_names() {
    let (project, room) = ("Diseño & Añil", "room-1-x=y #ó+%26");
    let url = focused_board_url(BOARD_URL, Some(project), Some(room)).unwrap();
    assert!(url.starts_with(BOARD_URL), "{url}");
    let expected = [
        ("window", "questions"),
        ("remoteToken", "a-b_c"),
        ("project", project),
        ("room", room),
        ("view", "app"),
    ];
    assert_eq!(
        query_of(&url),
        expected.map(|(key, value)| (key.to_string(), value.to_string()))
    );
}

#[test]
fn a_project_alone_is_a_filter_without_a_room() {
    let project = "Diseño & Añil";
    let url = focused_board_url(BOARD_URL, Some(project), None).unwrap();
    assert!(url.starts_with(BOARD_URL), "{url}");
    let expected = [
        ("window", "questions"),
        ("remoteToken", "a-b_c"),
        ("project", project),
        ("view", "app"),
    ];
    assert_eq!(
        query_of(&url),
        expected.map(|(key, value)| (key.to_string(), value.to_string()))
    );
}

#[test]
fn a_url_without_names_is_unchanged_and_a_room_alone_is_an_error() {
    assert_eq!(
        focused_board_url(BOARD_URL, None, None).as_deref(),
        Ok(BOARD_URL)
    );
    assert!(focused_board_url(BOARD_URL, None, Some("r")).is_err());
}
