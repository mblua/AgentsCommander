use super::*;
use crate::config::settings::{load_settings_from_path, new_settings_state};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;

const LOCAL: &str = "127.0.0.1";
const EXTERNAL: &str = "0.0.0.0";
const PORT: u16 = 4100;

fn settings_with(bind: &str, port: u16, enabled: bool) -> SettingsState {
    new_settings_state(AppSettings {
        web_server_enabled: enabled,
        web_server_bind: bind.to_string(),
        web_server_port: port,
        ..AppSettings::default()
    })
}

fn counting_saver(
    saves: &AtomicUsize,
) -> impl FnOnce(&AppSettings) -> Result<AppSettings, String> + '_ {
    |candidate| {
        saves.fetch_add(1, Ordering::SeqCst);
        Ok(candidate.clone())
    }
}

fn unexpected_start() -> WebServerStartWaiter {
    panic!("the click must not start the server")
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

fn begin_serving(handle: &WebServerHandle, bind: &str, port: u16) -> WebServerStartWaiter {
    begin_fake(handle, bind, port, || async { Ok(true) })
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

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("the click did not finish")
}

#[tokio::test]
async fn a_click_starts_a_stopped_local_server_and_enables_it_once() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let saves = AtomicUsize::new(0);
    let result = within(ensure_board_server(
        &handle,
        &settings,
        || begin_serving(&handle, LOCAL, PORT),
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Ok(false));
    assert_eq!(handle.snapshot().lifecycle, WebServerLifecycle::Running);
    assert_eq!(saves.load(Ordering::SeqCst), 1);
    assert!(settings.read().await.web_server_enabled);
}

#[tokio::test]
async fn a_click_on_a_running_server_neither_starts_nor_saves() {
    for enabled in [true, false] {
        let handle = WebServerHandle::default();
        assert_eq!(
            begin_serving(&handle, LOCAL, PORT).wait().await,
            Ok(true),
            "setup"
        );
        let settings = settings_with(LOCAL, PORT, enabled);
        let saves = AtomicUsize::new(0);
        let result = within(ensure_board_server(
            &handle,
            &settings,
            unexpected_start,
            counting_saver(&saves),
        ))
        .await;
        assert_eq!(result, Ok(true));
        assert_eq!(saves.load(Ordering::SeqCst), 0);
        assert_eq!(settings.read().await.web_server_enabled, enabled);
    }
}

#[tokio::test]
async fn joining_an_external_start_neither_enables_nor_stops_it() {
    let handle = WebServerHandle::default();
    let settings = settings_with(EXTERNAL, PORT, false);
    let (release, released) = oneshot::channel::<()>();
    let menu = begin_fake(&handle, EXTERNAL, PORT, || async {
        released.await.unwrap();
        Ok(true)
    });
    let saves = AtomicUsize::new(0);
    let result = within(ensure_board_server(
        &handle,
        &settings,
        || {
            let joined = begin_serving(&handle, LOCAL, PORT);
            release.send(()).unwrap();
            joined
        },
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Err(ENABLE.to_string()));
    assert_eq!(menu.wait().await, Ok(true));
    assert_eq!(saves.load(Ordering::SeqCst), 0);
    assert!(!settings.read().await.web_server_enabled);
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.lifecycle, WebServerLifecycle::Running);
    assert_eq!(snapshot.endpoint, Some((EXTERNAL.to_string(), PORT)));
}

#[tokio::test]
async fn a_bind_that_turns_external_before_the_save_is_not_enabled() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let edited = settings.clone();
    let saves = AtomicUsize::new(0);
    let result = within(ensure_board_server(
        &handle,
        &settings,
        || {
            begin_fake(&handle, LOCAL, PORT, || async move {
                edited.write().await.web_server_bind = EXTERNAL.to_string();
                Ok(true)
            })
        },
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Err(CHANGED.to_string()));
    assert_eq!(saves.load(Ordering::SeqCst), 0);
    assert!(!settings.read().await.web_server_enabled);
    assert_eq!(handle.snapshot().lifecycle, WebServerLifecycle::Stopped);
}

/// Runs a click whose start ends holding the settings write lock, so the save waits while
/// `meanwhile` acts on the running generation. Returns the click result and the save count.
async fn click_with_the_save_held<Fut>(
    handle: &WebServerHandle,
    settings: &SettingsState,
    meanwhile: impl FnOnce() -> Fut,
) -> (Result<bool, String>, usize)
where
    Fut: Future<Output = ()>,
{
    let (lock_sender, lock_receiver) = oneshot::channel();
    let owner = settings.clone();
    let saves = AtomicUsize::new(0);
    let click = ensure_board_server(
        handle,
        settings,
        || {
            begin_fake(handle, LOCAL, PORT, || async move {
                assert!(lock_sender.send(owner.write_owned().await).is_ok());
                Ok(true)
            })
        },
        counting_saver(&saves),
    );
    let interference = async {
        let held = lock_receiver.await.unwrap();
        wait_for(handle, WebServerLifecycle::Running).await;
        meanwhile().await;
        drop(held);
    };
    let (result, ()) = within(async { tokio::join!(click, interference) }).await;
    (result, saves.into_inner())
}

#[tokio::test]
async fn a_failed_click_does_not_stop_a_generation_it_did_not_start() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let (result, saves) = click_with_the_save_held(&handle, &settings, || async {
        assert_eq!(stop_web_server_handle(&handle).await, Ok(true));
        let restarted = begin_serving(&handle, LOCAL, PORT + 1);
        assert_eq!(restarted.wait().await, Ok(true));
    })
    .await;
    assert_eq!(result, Err(CHANGED.to_string()));
    assert_eq!(saves, 0);
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.lifecycle, WebServerLifecycle::Running);
    assert_eq!(snapshot.endpoint, Some((LOCAL.to_string(), PORT + 1)));
}

#[tokio::test]
async fn a_stop_between_the_start_and_the_save_is_respected() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let (result, saves) = click_with_the_save_held(&handle, &settings, || async {
        assert_eq!(stop_web_server_handle(&handle).await, Ok(true));
    })
    .await;
    assert_eq!(result, Err(STOPPING.to_string()));
    assert_eq!(saves, 0);
    assert!(!settings.read().await.web_server_enabled);
    assert_eq!(handle.snapshot().lifecycle, WebServerLifecycle::Stopped);
}

#[tokio::test]
async fn a_save_error_stops_the_server_the_click_started() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let result = within(ensure_board_server(
        &handle,
        &settings,
        || begin_serving(&handle, LOCAL, PORT),
        |_| Err("disk full".to_string()),
    ))
    .await;
    assert_eq!(
        result,
        Err("The web server setting could not be saved: disk full".to_string())
    );
    assert_eq!(handle.snapshot().lifecycle, WebServerLifecycle::Stopped);
    assert!(!settings.read().await.web_server_enabled);
}

#[tokio::test]
async fn two_simultaneous_clicks_start_and_save_once() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let (starts, saves) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let click = || {
        ensure_board_server(
            &handle,
            &settings,
            || {
                starts.fetch_add(1, Ordering::SeqCst);
                begin_serving(&handle, LOCAL, PORT)
            },
            counting_saver(&saves),
        )
    };
    let (first, second) = within(async { tokio::join!(click(), click()) }).await;
    assert_eq!((first, second), (Ok(false), Ok(true)));
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(saves.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_stop_during_the_start_reports_stopping() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let saves = AtomicUsize::new(0);
    let (release, released) = oneshot::channel::<()>();
    let result = within(ensure_board_server(
        &handle,
        &settings,
        || {
            let waiter = begin_fake(&handle, LOCAL, PORT, || async {
                released.await.unwrap();
                Ok(true)
            });
            assert!(handle.begin_stop().is_some());
            release.send(()).unwrap();
            waiter
        },
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Err(STOPPING.to_string()));
    assert_eq!(saves.load(Ordering::SeqCst), 0);
    assert!(!settings.read().await.web_server_enabled);
}

#[tokio::test]
async fn a_click_while_stopping_neither_starts_nor_saves() {
    let handle = WebServerHandle::default();
    let settings = settings_with(LOCAL, PORT, false);
    let saves = AtomicUsize::new(0);
    let (release, released) = oneshot::channel::<()>();
    let stopped_start = begin_fake(&handle, LOCAL, PORT, || async {
        released.await.unwrap();
        Ok(true)
    });
    let stop = handle.begin_stop().unwrap();
    let result = within(ensure_board_server(
        &handle,
        &settings,
        unexpected_start,
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Err(STOPPING.to_string()));
    assert_eq!(saves.load(Ordering::SeqCst), 0);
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
    let settings = settings_with(LOCAL, port, false);
    let saves = AtomicUsize::new(0);
    let result = within(ensure_board_server(
        handle,
        &settings,
        || begin_fake(handle, LOCAL, port, || async { outcome }),
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(saves.load(Ordering::SeqCst), 0);
    assert!(!settings.read().await.web_server_enabled);
    result.unwrap_err()
}

#[tokio::test]
async fn a_busy_port_is_named_and_nothing_is_saved() {
    let listener = tokio::net::TcpListener::bind((LOCAL, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let message = failed_start_message(&WebServerHandle::default(), port, Ok(false)).await;
    assert_eq!(
        message,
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

#[tokio::test]
async fn a_personal_overlay_that_keeps_the_server_off_wins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{ "defaultShell": "test-shell" }"#).unwrap();
    std::fs::write(
        dir.path().join("settings.50.personal.no-git.json"),
        r#"{ "webServerEnabled": false }"#,
    )
    .unwrap();
    let settings = new_settings_state(load_settings_from_path(&path));
    let handle = WebServerHandle::default();
    let saves = AtomicUsize::new(0);
    let result = within(ensure_board_server(
        &handle,
        &settings,
        unexpected_start,
        counting_saver(&saves),
    ))
    .await;
    assert_eq!(result, Err(OVERLAY_OFF.to_string()));
    assert_eq!(saves.load(Ordering::SeqCst), 0);
    assert_eq!(handle.snapshot().lifecycle, WebServerLifecycle::Stopped);
}

#[test]
fn the_save_rule_checks_state_endpoint_setting_and_bind_in_order() {
    use WebServerLifecycle::{Running, Starting, Stopped, Stopping};
    let check = |lifecycle, served: &str, saved: &str, enabled| {
        let snapshot = WebServerLifecycleSnapshot {
            generation: Some(1),
            revision: 1,
            lifecycle,
            endpoint: Some((served.to_string(), PORT)),
        };
        let live = AppSettings {
            web_server_enabled: enabled,
            web_server_bind: saved.to_string(),
            web_server_port: PORT,
            ..AppSettings::default()
        };
        check_board_save(&snapshot, &live)
    };
    for lifecycle in [Stopped, Starting, Stopping] {
        assert_eq!(
            check(lifecycle, LOCAL, EXTERNAL, true),
            Err(STOPPING.to_string())
        );
    }
    assert_eq!(
        check(Running, LOCAL, EXTERNAL, true),
        Err(CHANGED.to_string())
    );
    assert_eq!(check(Running, EXTERNAL, EXTERNAL, true), Ok(false));
    assert_eq!(check(Running, LOCAL, LOCAL, true), Ok(false));
    assert_eq!(
        check(Running, EXTERNAL, EXTERNAL, false),
        Err(ENABLE.to_string())
    );
    assert_eq!(check(Running, LOCAL, LOCAL, false), Ok(true));
}
