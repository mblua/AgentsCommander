use super::*;
use std::sync::{Arc, Mutex};

use serde_json::json;
use tauri::Listener;
use tokio::sync::mpsc::error::TryRecvError;

use crate::co_managed::CoManagedEvents;
use crate::commands::ac_discovery::{emit_poll_task_updated, TaskUpdatedPayload};
use crate::commands::session::{
    detach_response_close_telegram, emit_destroy_telegram_detached, emit_restart_telegram_detached,
    emit_seed_root_last_prompt, emit_session_renamed, emit_set_last_prompt,
};
use crate::commands::task::{emit_task_updated, TaskUpdateResult};
use crate::loops::delivery::LoopPromptEvents;
use crate::loops::events::{LoopChange, LoopEvents};
use crate::phone::events::MailboxRequestEvents;
use crate::phone::mailbox::refresh::ProjectRefreshEventPayload;
use crate::pty::context_scrape::ContextUsagePayload;
use crate::telegram::manager::{OutputSenderMap, TelegramBridgeManager, TelegramBridgeState};
use crate::telegram::output::TelegramEvents;
use crate::web::broadcast::WsOutMsg;
use crate::web::event_broadcast::{broadcast_all, broadcast_all_r_result};
use uuid::Uuid;

fn listen_desktop(
    app: &tauri::App<tauri::test::MockRuntime>,
    event: &'static str,
) -> Arc<Mutex<Vec<Value>>> {
    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    app.listen_any(event, move |ev| {
        let payload = serde_json::from_str::<Value>(ev.payload()).expect("desktop JSON");
        observed.lock().expect("desktop lock").push(payload);
    });
    desktop
}

fn receive(receiver: &mut tokio::sync::mpsc::Receiver<WsOutMsg>) -> Value {
    match receiver.try_recv().expect("WebSocket event") {
        WsOutMsg::Text(text) => serde_json::from_str(&text).expect("event JSON"),
        other @ WsOutMsg::Binary(_) => panic!("expected text event, got {other:?}"),
    }
}

#[test]
fn explicit_broadcast_preserves_desktop_order_payload_and_supplied_broadcaster() {
    let managed = WsBroadcaster::new();
    let mut managed_receiver = managed.subscribe();
    let explicit = WsBroadcaster::new();
    let receiver = Arc::new(Mutex::new(explicit.subscribe()));
    let app = tauri::test::mock_builder()
        .manage(managed)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    let desktop_receiver = Arc::clone(&receiver);
    app.listen_any("project_archive_changed", move |event| {
        assert!(matches!(
            desktop_receiver.lock().unwrap().try_recv(),
            Err(TryRecvError::Empty)
        ));
        let payload = serde_json::from_str::<Value>(event.payload()).expect("desktop JSON");
        observed.lock().unwrap().push(payload);
    });
    let payload = json!({ "path": "C:/proyecto/ñ", "archived": false, "extra": [null, 3] });

    broadcast_all(app.handle(), &explicit, "project_archive_changed", &payload);

    assert_eq!(*desktop.lock().unwrap(), vec![payload.clone()]);
    assert_eq!(
        receive(&mut receiver.lock().unwrap()),
        json!({ "event": "project_archive_changed", "payload": payload })
    );
    assert!(matches!(
        managed_receiver.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(matches!(
        receiver.lock().unwrap().try_recv(),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn managed_absence_still_emits_exact_desktop_payload_and_returns_false() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    app.listen_any("project_archive_changed", move |event| {
        let payload = serde_json::from_str::<Value>(event.payload()).expect("desktop JSON");
        observed.lock().unwrap().push(payload);
    });
    let payload = json!({ "path": "C:/project", "archived": true });

    assert!(!app
        .handle()
        .managed_event("project_archive_changed", &payload));

    assert_eq!(*desktop.lock().unwrap(), vec![payload]);
}

#[test]
fn managed_lookup_occurs_after_desktop_and_observes_new_registration() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let broadcaster = WsBroadcaster::new();
    let receiver = Arc::new(Mutex::new(broadcaster.subscribe()));
    let desktop_receiver = Arc::clone(&receiver);
    let handle = app.handle().clone();
    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    app.listen_any("project_archive_changed", move |event| {
        assert!(matches!(
            desktop_receiver.lock().unwrap().try_recv(),
            Err(TryRecvError::Empty)
        ));
        let payload = serde_json::from_str::<Value>(event.payload()).expect("desktop JSON");
        observed.lock().unwrap().push(payload);
        assert!(handle.manage(broadcaster.clone()));
    });
    let payload = json!({ "path": "C:/project", "archived": true });

    assert!(app
        .handle()
        .managed_event("project_archive_changed", &payload));

    assert_eq!(*desktop.lock().unwrap(), vec![payload.clone()]);
    assert_eq!(
        receive(&mut receiver.lock().unwrap()),
        json!({ "event": "project_archive_changed", "payload": payload })
    );
    assert!(matches!(
        receiver.lock().unwrap().try_recv(),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn failed_desktop_emission_still_delivers_explicit_and_managed_websocket_events() {
    let managed = WsBroadcaster::new();
    let mut managed_receiver = managed.subscribe();
    let explicit = WsBroadcaster::new();
    let mut explicit_receiver = explicit.subscribe();
    let app = tauri::test::mock_builder()
        .manage(managed)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    // Invalid desktop event names return an error before any desktop delivery.
    let event = "invalid desktop event";
    let payload = json!({ "value": [true, null, "ñ"] });
    assert!(app.handle().emit(event, payload.clone()).is_err());

    broadcast_all(app.handle(), &explicit, event, &payload);

    let expected = json!({ "event": event, "payload": payload });
    assert_eq!(receive(&mut explicit_receiver), expected);
    assert!(matches!(
        managed_receiver.try_recv(),
        Err(TryRecvError::Empty)
    ));
    assert!(app.handle().managed_event(event, &payload));
    assert_eq!(receive(&mut managed_receiver), expected);
    assert!(matches!(
        explicit_receiver.try_recv(),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn context_event_sink_broadcasts_session_context_and_preserves_null_percent() {
    let broadcaster = WsBroadcaster::new();
    let mut receiver = broadcaster.subscribe();
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = listen_desktop(&app, "session_context");
    let session_id = "11111111-2222-3333-4444-555555555555".to_string();

    crate::pty::context_scrape::ContextEventSink::emit(
        app.handle(),
        ContextUsagePayload {
            session_id: session_id.clone(),
            percent: Some(64),
        },
    );
    crate::pty::context_scrape::ContextEventSink::emit(
        app.handle(),
        ContextUsagePayload {
            session_id: session_id.clone(),
            percent: None,
        },
    );

    let expected_some = json!({ "sessionId": session_id, "percent": 64 });
    let expected_none = json!({ "sessionId": session_id, "percent": null });
    let desktop_events = desktop.lock().expect("desktop lock").clone();
    assert_eq!(
        desktop_events,
        vec![expected_some.clone(), expected_none.clone()]
    );
    assert!(desktop_events[1]
        .as_object()
        .expect("desktop object")
        .contains_key("percent"));

    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "session_context", "payload": expected_some })
    );
    let ws_null = receive(&mut receiver);
    assert_eq!(
        ws_null,
        json!({ "event": "session_context", "payload": expected_none })
    );
    let ws_payload = ws_null["payload"].as_object().expect("ws payload object");
    assert!(ws_payload.contains_key("percent"));
    assert!(ws_payload["percent"].is_null());
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn context_event_sink_emits_desktop_without_managed_ws_broadcaster() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = listen_desktop(&app, "session_context");
    let session_id = "11111111-2222-3333-4444-555555555555".to_string();

    crate::pty::context_scrape::ContextEventSink::emit(
        app.handle(),
        ContextUsagePayload {
            session_id: session_id.clone(),
            percent: Some(64),
        },
    );
    crate::pty::context_scrape::ContextEventSink::emit(
        app.handle(),
        ContextUsagePayload {
            session_id: session_id.clone(),
            percent: None,
        },
    );

    let desktop_events = desktop.lock().expect("desktop lock").clone();
    assert_eq!(
        desktop_events,
        vec![
            json!({ "sessionId": session_id, "percent": 64 }),
            json!({ "sessionId": session_id, "percent": null }),
        ]
    );
    assert!(desktop_events[1]
        .as_object()
        .expect("desktop object")
        .contains_key("percent"));
}

#[test]
fn co_managed_events_broadcast_idle_and_state_to_desktop_and_ws() {
    let broadcaster = WsBroadcaster::new();
    let mut receiver = broadcaster.subscribe();
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop_idle = listen_desktop(&app, "session_idle");
    let desktop_state = listen_desktop(&app, "session_comanaged_state");
    let idle_payload = json!({
        "id": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        "comanaged": true,
    });
    let state_payload = json!({
        "id": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        "active": true,
        "reason": "Ready",
    });
    let state_off = json!({
        "id": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        "active": false,
        "reason": null,
    });

    CoManagedEvents::co_managed_event(app.handle(), "session_idle", idle_payload.clone());
    CoManagedEvents::co_managed_event(
        app.handle(),
        "session_comanaged_state",
        state_payload.clone(),
    );
    CoManagedEvents::co_managed_event(app.handle(), "session_comanaged_state", state_off.clone());

    assert_eq!(
        *desktop_idle.lock().expect("idle lock"),
        vec![idle_payload.clone()]
    );
    assert_eq!(
        *desktop_state.lock().expect("state lock"),
        vec![state_payload.clone(), state_off.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "session_idle", "payload": idle_payload })
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "session_comanaged_state", "payload": state_payload })
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "session_comanaged_state", "payload": state_off })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn co_managed_events_emit_desktop_without_managed_ws_broadcaster() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop_idle = listen_desktop(&app, "session_idle");
    let desktop_state = listen_desktop(&app, "session_comanaged_state");
    let idle_payload = json!({
        "id": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        "comanaged": false,
    });
    let state_payload = json!({
        "id": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        "active": false,
        "reason": null,
    });

    CoManagedEvents::co_managed_event(app.handle(), "session_idle", idle_payload.clone());
    CoManagedEvents::co_managed_event(
        app.handle(),
        "session_comanaged_state",
        state_payload.clone(),
    );

    assert_eq!(*desktop_idle.lock().expect("idle lock"), vec![idle_payload]);
    assert_eq!(
        *desktop_state.lock().expect("state lock"),
        vec![state_payload]
    );
}

fn mock_app_with_ws() -> (
    tauri::App<tauri::test::MockRuntime>,
    tokio::sync::mpsc::Receiver<WsOutMsg>,
) {
    let broadcaster = WsBroadcaster::new();
    let receiver = broadcaster.subscribe();
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    (app, receiver)
}

fn mock_app_without_ws() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app")
}

fn seeded_telegram_state(session_id: Uuid, bot_id: &str) -> TelegramBridgeState {
    let mut telegram = TelegramBridgeManager::new(OutputSenderMap::default());
    telegram.insert_test_bridge(session_id, bot_id);
    Arc::new(tokio::sync::Mutex::new(telegram))
}

#[test]
fn broadcast_all_r_result_delivers_desktop_and_ws_and_preserves_desktop_error() {
    let broadcaster = WsBroadcaster::new();
    let receiver = Arc::new(Mutex::new(broadcaster.subscribe()));
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&desktop);
    let desktop_receiver = Arc::clone(&receiver);
    app.listen_any("telegram_bridge_detached", move |ev| {
        assert!(matches!(
            desktop_receiver.lock().expect("rx lock").try_recv(),
            Err(TryRecvError::Empty)
        ));
        let payload = serde_json::from_str::<Value>(ev.payload()).expect("desktop JSON");
        observed.lock().expect("desktop lock").push(payload);
    });
    let payload = json!({ "sessionId": "11111111-2222-3333-4444-555555555555" });

    assert_eq!(
        broadcast_all_r_result(app.handle(), "telegram_bridge_detached", &payload),
        Ok(())
    );
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![payload.clone()]
    );
    assert_eq!(
        receive(&mut receiver.lock().expect("rx lock")),
        json!({ "event": "telegram_bridge_detached", "payload": payload })
    );
    assert!(matches!(
        receiver.lock().expect("rx lock").try_recv(),
        Err(TryRecvError::Empty)
    ));

    let invalid_event = "invalid desktop event";
    let invalid_payload = json!({ "sessionId": "invalid-event-ws-still-delivered" });
    assert!(broadcast_all_r_result(app.handle(), invalid_event, &invalid_payload).is_err());
    assert_eq!(
        receive(&mut receiver.lock().expect("rx lock")),
        json!({ "event": invalid_event, "payload": invalid_payload })
    );
    assert!(matches!(
        receiver.lock().expect("rx lock").try_recv(),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn broadcast_all_r_result_delivers_desktop_without_managed_ws_broadcaster() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let payload = json!({ "sessionId": "11111111-2222-3333-4444-555555555555" });

    assert_eq!(
        broadcast_all_r_result(app.handle(), "telegram_bridge_detached", &payload),
        Ok(())
    );
    assert_eq!(
        app.handle()
            .managed_event_result("telegram_bridge_detached", &payload),
        Ok(false)
    );
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![payload.clone(), payload]
    );
    assert!(broadcast_all_r_result(
        app.handle(),
        "invalid desktop event",
        &json!({ "sessionId": "unmanaged" })
    )
    .is_err());
}

#[test]
fn emit_destroy_telegram_detached_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let session_id = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        emit_destroy_telegram_detached(app.handle(), session_id),
        Ok(())
    );
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "telegram_bridge_detached", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_destroy_telegram_detached_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let session_id = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        emit_destroy_telegram_detached(app.handle(), session_id),
        Ok(())
    );
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[tokio::test]
async fn detach_response_close_telegram_broadcasts_to_desktop_and_ws() {
    let session_id = Uuid::parse_str("22222222-3333-4444-5555-666666666666").expect("uuid");
    let broadcaster = WsBroadcaster::new();
    let mut receiver = broadcaster.subscribe();
    let telegram = seeded_telegram_state(session_id, "bot-1");
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .manage(Arc::clone(&telegram))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        detach_response_close_telegram(app.handle(), session_id).await,
        Ok(())
    );
    assert!(!telegram.lock().await.has_bridge(session_id));
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "telegram_bridge_detached", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[tokio::test]
async fn detach_response_close_telegram_emits_desktop_without_ws() {
    let session_id = Uuid::parse_str("22222222-3333-4444-5555-666666666666").expect("uuid");
    let telegram = seeded_telegram_state(session_id, "bot-1");
    let app = tauri::test::mock_builder()
        .manage(Arc::clone(&telegram))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        detach_response_close_telegram(app.handle(), session_id).await,
        Ok(())
    );
    assert!(!telegram.lock().await.has_bridge(session_id));
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn emit_restart_telegram_detached_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let session_id = Uuid::parse_str("33333333-4444-5555-6666-777777777777").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        emit_restart_telegram_detached(app.handle(), session_id),
        Ok(())
    );
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "telegram_bridge_detached", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_restart_telegram_detached_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "telegram_bridge_detached");
    let session_id = Uuid::parse_str("33333333-4444-5555-6666-777777777777").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string() });

    assert_eq!(
        emit_restart_telegram_detached(app.handle(), session_id),
        Ok(())
    );
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn emit_session_renamed_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "session_renamed");
    let id = "44444444-5555-6666-7777-888888888888";
    let name = "Renamed Session";
    let expected = json!({ "id": id, "name": name });

    emit_session_renamed(app.handle(), id, name);

    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "session_renamed", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_session_renamed_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "session_renamed");
    let id = "44444444-5555-6666-7777-888888888888";
    let name = "Renamed Session";
    let expected = json!({ "id": id, "name": name });

    emit_session_renamed(app.handle(), id, name);

    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn emit_set_last_prompt_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = "55555555-6666-7777-8888-999999999999";
    let text = "check P02A broadcasts";
    let expected = json!({ "sessionId": session_id, "text": text });

    emit_set_last_prompt(app.handle(), session_id, text);

    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "last_prompt", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_set_last_prompt_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = "55555555-6666-7777-8888-999999999999";
    let text = "check P02A broadcasts";
    let expected = json!({ "sessionId": session_id, "text": text });

    emit_set_last_prompt(app.handle(), session_id, text);

    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn emit_seed_root_last_prompt_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = Uuid::parse_str("66666666-7777-8888-9999-aaaaaaaaaaaa").expect("uuid");
    let text = "seeded root prompt";
    let expected = json!({ "sessionId": session_id.to_string(), "text": text });

    emit_seed_root_last_prompt(app.handle(), session_id, text);

    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "last_prompt", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_seed_root_last_prompt_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = Uuid::parse_str("66666666-7777-8888-9999-aaaaaaaaaaaa").expect("uuid");
    let text = "seeded root prompt";
    let expected = json!({ "sessionId": session_id.to_string(), "text": text });

    emit_seed_root_last_prompt(app.handle(), session_id, text);

    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

fn sample_poll_task_payload() -> TaskUpdatedPayload {
    TaskUpdatedPayload {
        workgroup_root: "C:/proj/.ac/room-1".into(),
        source: "poll".into(),
        task: Some("Ship mobile sync".into()),
        task_title: None,
        session_ids: vec!["77777777-8888-9999-aaaa-bbbbbbbbbbbb".into()],
        status: Some("in progress".into()),
        revision: "rev-42".into(),
        tail_incomplete: false,
    }
}

fn sample_task_update_result() -> TaskUpdateResult {
    TaskUpdateResult {
        workgroup_root: "C:/proj/.ac/room-2".into(),
        task: Some("Clean room brief".into()),
        task_title: Some("USER: Clean".into()),
        status: None,
        revision: "rev-43".into(),
        tail_incomplete: true,
    }
}

fn sample_project_refresh_payload() -> ProjectRefreshEventPayload {
    ProjectRefreshEventPayload {
        id: "refresh-1".into(),
        project_path: "C:/proj".into(),
        changed_path: Some("C:/proj/.ac/room-1".into()),
        changed_name: Some("room-1".into()),
        reason: "roomUpdated".into(),
    }
}

#[test]
fn emit_poll_task_updated_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "workgroup_task_updated");
    let payload = sample_poll_task_payload();
    let expected = json!(&payload);

    assert_eq!(emit_poll_task_updated(app.handle(), &payload), Ok(()));
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "workgroup_task_updated", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_poll_task_updated_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "workgroup_task_updated");
    let payload = sample_poll_task_payload();

    assert_eq!(emit_poll_task_updated(app.handle(), &payload), Ok(()));
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![json!(payload)]);
}

#[test]
fn emit_task_updated_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "workgroup_task_updated");
    let result = sample_task_update_result();
    let expected = json!({
        "workgroupRoot": result.workgroup_root,
        "source": "manual",
        "task": result.task,
        "taskTitle": result.task_title,
        "status": result.status,
        "revision": result.revision,
        "tailIncomplete": result.tail_incomplete,
    });

    assert_eq!(emit_task_updated(app.handle(), &result), Ok(()));
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "workgroup_task_updated", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn emit_task_updated_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "workgroup_task_updated");
    let result = sample_task_update_result();
    let expected = json!({
        "workgroupRoot": result.workgroup_root,
        "source": "manual",
        "task": result.task,
        "taskTitle": result.task_title,
        "status": result.status,
        "revision": result.revision,
        "tailIncomplete": result.tail_incomplete,
    });

    assert_eq!(emit_task_updated(app.handle(), &result), Ok(()));
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn telegram_events_last_prompt_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let expected = json!({ "text": "[TG] status", "sessionId": "session-tg-1" });

    TelegramEvents::last_prompt(app.handle(), "session-tg-1", "[TG] status");

    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "last_prompt", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn telegram_events_last_prompt_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let expected = json!({ "text": "[TG] status", "sessionId": "session-tg-1" });

    TelegramEvents::last_prompt(app.handle(), "session-tg-1", "[TG] status");

    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn loop_events_loop_changed_broadcasts_refresh_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop_loop = listen_desktop(&app, "loop_event");
    let desktop_refresh = listen_desktop(&app, "ac_project_refresh_requested");
    let tmp = tempfile::tempdir().expect("tempdir");
    let project = tmp.path().join("missing-project");
    let changed = tmp.path().join("missing-loop");

    LoopEvents::loop_changed(
        app.handle(),
        LoopChange {
            project_path: &project,
            changed_path: &changed,
            loop_id: "daily",
            kind: "updated",
            summary: None,
            message: Some("Saved".into()),
        },
    );

    assert_eq!(desktop_loop.lock().expect("loop lock").len(), 1);
    let desktop_events = desktop_refresh.lock().expect("refresh lock").clone();
    assert_eq!(desktop_events.len(), 1);
    let expected_id = desktop_events[0]["id"].as_str().expect("refresh id");
    Uuid::parse_str(expected_id).expect("valid uuid");
    let expected = json!({
        "id": expected_id,
        "projectPath": project.to_string_lossy(),
        "changedPath": changed.to_string_lossy(),
        "changedName": "daily",
        "reason": "loopUpdated",
    });
    assert_eq!(desktop_events[0], expected);
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "ac_project_refresh_requested", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn loop_events_loop_changed_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop_loop = listen_desktop(&app, "loop_event");
    let desktop_refresh = listen_desktop(&app, "ac_project_refresh_requested");
    let tmp = tempfile::tempdir().expect("tempdir");
    let project = tmp.path().join("missing-project");
    let changed = tmp.path().join("missing-loop");

    LoopEvents::loop_changed(
        app.handle(),
        LoopChange {
            project_path: &project,
            changed_path: &changed,
            loop_id: "daily",
            kind: "updated",
            summary: None,
            message: None,
        },
    );

    assert_eq!(desktop_loop.lock().expect("loop lock").len(), 1);
    let desktop_events = desktop_refresh.lock().expect("refresh lock").clone();
    assert_eq!(desktop_events.len(), 1);
    let expected_id = desktop_events[0]["id"].as_str().expect("refresh id");
    Uuid::parse_str(expected_id).expect("valid uuid");
    assert_eq!(
        desktop_events[0],
        json!({
            "id": expected_id,
            "projectPath": project.to_string_lossy(),
            "changedPath": changed.to_string_lossy(),
            "changedName": "daily",
            "reason": "loopUpdated",
        })
    );
}

#[test]
fn loop_prompt_events_last_prompt_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = Uuid::parse_str("88888888-9999-aaaa-bbbb-cccccccccccc").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string(), "text": "loop report" });

    LoopPromptEvents::last_prompt(app.handle(), session_id, "loop report");

    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "last_prompt", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn loop_prompt_events_last_prompt_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "last_prompt");
    let session_id = Uuid::parse_str("88888888-9999-aaaa-bbbb-cccccccccccc").expect("uuid");
    let expected = json!({ "sessionId": session_id.to_string(), "text": "loop report" });

    LoopPromptEvents::last_prompt(app.handle(), session_id, "loop report");

    assert_eq!(*desktop.lock().expect("desktop lock"), vec![expected]);
}

#[test]
fn phone_project_refresh_broadcasts_to_desktop_and_ws() {
    let (app, mut receiver) = mock_app_with_ws();
    let desktop = listen_desktop(&app, "ac_project_refresh_requested");
    let payload = sample_project_refresh_payload();
    let expected = json!(&payload);

    assert!(MailboxRequestEvents::project_refresh(
        app.handle(),
        &payload
    ));
    assert_eq!(
        *desktop.lock().expect("desktop lock"),
        vec![expected.clone()]
    );
    assert_eq!(
        receive(&mut receiver),
        json!({ "event": "ac_project_refresh_requested", "payload": expected })
    );
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn phone_project_refresh_emits_desktop_without_ws() {
    let app = mock_app_without_ws();
    let desktop = listen_desktop(&app, "ac_project_refresh_requested");
    let payload = sample_project_refresh_payload();

    assert!(MailboxRequestEvents::project_refresh(
        app.handle(),
        &payload
    ));
    assert_eq!(*desktop.lock().expect("desktop lock"), vec![json!(payload)]);
}
