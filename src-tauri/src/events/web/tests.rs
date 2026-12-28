use super::*;
use std::sync::{Arc, Mutex};

use serde_json::json;
use tauri::Listener;
use tokio::sync::mpsc::error::TryRecvError;

use crate::co_managed::CoManagedEvents;
use crate::pty::context_scrape::ContextUsagePayload;
use crate::web::broadcast::WsOutMsg;
use crate::web::event_broadcast::broadcast_all;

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
