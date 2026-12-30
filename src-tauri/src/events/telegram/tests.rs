use super::*;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::Listener;
use tauri::Manager;
use tokio::sync::mpsc::error::TryRecvError;

use crate::config::settings::{new_settings_state, AppSettings};
use crate::session::manager::SessionManager;
use crate::telegram::bridge::TelegramRuntime;
use crate::web::broadcast::WsBroadcaster;

#[test]
fn bridge_error_matches_legacy_payload_and_synchronous_desktop_delivery() {
    let broadcaster = WsBroadcaster::new();
    let mut websocket = broadcaster.subscribe();
    let app = tauri::test::mock_builder()
        .manage(broadcaster)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let received = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&received);
    app.listen_any("telegram_bridge_error", move |event| {
        let payload: Value = serde_json::from_str(event.payload()).expect("event JSON");
        observed.lock().unwrap().push(payload);
    });
    let error = "falló ñ: https://api.telegram.org/bot***/sendMessage";
    for kind in [Some("network"), None] {
        let expected = match kind {
            Some(_) => json!({
                "sessionId": "sesión-ñ", "error": error, "kind": "network"
            }),
            None => json!({ "sessionId": "sesión-ñ", "error": error }),
        };
        received.lock().unwrap().clear();
        app.handle()
            .emit("telegram_bridge_error", expected.clone())
            .expect("legacy emit");
        assert_eq!(*received.lock().unwrap(), vec![expected.clone()]);
        received.lock().unwrap().clear();

        app.handle().bridge_error("sesión-ñ", error, kind);

        // Delivery finishes before the port returns, exactly once.
        assert_eq!(*received.lock().unwrap(), vec![expected]);
        assert!(matches!(websocket.try_recv(), Err(TryRecvError::Empty)));
    }
}

#[test]
fn incoming_and_prompt_match_legacy_payloads_and_synchronous_order() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let received = Arc::new(Mutex::new(Vec::new()));
    for name in ["telegram_incoming", "last_prompt"] {
        let observed = Arc::clone(&received);
        app.listen_any(name, move |event| {
            let payload: Value = serde_json::from_str(event.payload()).unwrap();
            observed.lock().unwrap().push((name, payload));
        });
    }
    let incoming = json!({ "sessionId": "sesión-ñ", "text": "hola 🦀", "from": "María" });
    let prompt = json!({ "text": "[TG] hola 🦀", "sessionId": "sesión-ñ" });
    let expected = vec![
        ("telegram_incoming", incoming.clone()),
        ("last_prompt", prompt.clone()),
    ];
    app.handle().emit("telegram_incoming", incoming).unwrap();
    app.handle().emit("last_prompt", prompt).unwrap();
    assert_eq!(*received.lock().unwrap(), expected);
    received.lock().unwrap().clear();

    app.handle().incoming("sesión-ñ", "hola 🦀", "María");
    assert_eq!(received.lock().unwrap().len(), 1);
    app.handle().last_prompt("sesión-ñ", "[TG] hola 🦀");
    assert_eq!(*received.lock().unwrap(), expected);
}

#[tokio::test]
async fn runtime_settings_are_read_when_polled_and_voice_values_stay_fresh() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let handle = app.handle();
    // Neither creating the handle nor constructing these futures may read state.
    let policy_future = handle.poll_error_policy();
    let voice_future = handle.voice_settings();
    let state = new_settings_state(AppSettings::default());
    assert!(app.manage(Arc::clone(&state)));
    {
        let mut cfg = state.write().await;
        cfg.gemini_api_key = "synthetic-first".into();
        cfg.gemini_model = String::new();
        cfg.telegram_network_poll_error_logging
            .sustained_after_seconds = 17;
    }
    let policy = policy_future.await;
    assert_eq!(
        voice_future.await,
        ("synthetic-first".into(), String::new())
    );
    let next_voice = handle.voice_settings();
    {
        let mut cfg = state.write().await;
        cfg.gemini_api_key = "synthetic-second".into();
        cfg.gemini_model = "synthetic-model".into();
        cfg.telegram_network_poll_error_logging
            .sustained_after_seconds = 29;
    }
    assert_eq!(
        next_voice.await,
        ("synthetic-second".into(), "synthetic-model".into())
    );
    assert_eq!(
        policy.sustained_after_seconds, 17,
        "returned policy is a clone"
    );
    assert_eq!(handle.poll_error_policy().await.sustained_after_seconds, 29);
}

#[tokio::test]
async fn runtime_prompt_finds_state_registered_during_incoming_and_releases_guard() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let handle = app.handle();
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let id = manager
        .read()
        .await
        .create_session(
            "shell".into(),
            Vec::new(),
            "C:/synthetic".into(),
            None,
            None,
            Vec::new(),
            false,
            crate::pty::backend::SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap()
        .id;
    let session = id.to_string();
    let prompt_future = handle.set_last_prompt(&session, "[TG] hola ñ");
    let register_handle = handle.clone();
    let register_manager = Arc::clone(&manager);
    app.listen_any("telegram_incoming", move |_| {
        assert!(register_handle.manage(Arc::clone(&register_manager)));
    });
    let final_calls = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&final_calls);
    let final_manager = Arc::clone(&manager);
    app.listen_any("last_prompt", move |event| {
        let _guard = final_manager
            .try_write()
            .expect("adapter must release manager guard");
        observed
            .lock()
            .unwrap()
            .push(serde_json::from_str::<Value>(event.payload()).unwrap());
    });

    handle.incoming(&session, "hola ñ", "María");
    prompt_future.await;
    handle.last_prompt(&session, "[TG] hola ñ");
    assert_eq!(
        manager
            .read()
            .await
            .get_session(id)
            .await
            .unwrap()
            .last_prompt,
        Some("[TG] hola ñ".into())
    );

    handle.set_last_prompt("inválido-ñ", "[TG] ignored").await;
    handle.last_prompt("inválido-ñ", "[TG] ignored");
    assert_eq!(
        manager
            .read()
            .await
            .get_session(id)
            .await
            .unwrap()
            .last_prompt,
        Some("[TG] hola ñ".into())
    );
    assert_eq!(
        *final_calls.lock().unwrap(),
        vec![
            json!({ "sessionId": session, "text": "[TG] hola ñ" }),
            json!({ "sessionId": "inválido-ñ", "text": "[TG] ignored" }),
        ]
    );
}

async fn create_test_session(manager: &SessionManager, working_directory: &str) -> Uuid {
    manager
        .create_session(
            "shell".into(),
            Vec::new(),
            working_directory.into(),
            None,
            None,
            Vec::new(),
            false,
            crate::pty::backend::SessionBackendKind::LocalProcess,
        )
        .await
        .expect("create test session")
        .id
}

#[tokio::test]
async fn outbound_prefix_formats_all_five_session_kinds_and_legacy_wg() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let cfg_dir = crate::config::config_dir().expect("config_dir");
    let temp_room_cwd = cfg_dir
        .join("temp-room-tr07")
        .to_string_lossy()
        .into_owned();

    let (root_id, temp_id, room_id, wg_id, proj_custom_id, plain_id) = {
        let mgr = manager.read().await.clone();
        let root_id = create_test_session(&mgr, "/repos/P/.ac/room-1-team").await;
        mgr.set_is_root_agent(root_id, true).await;
        mgr.set_context_percent(root_id, Some(42)).await;

        let temp_id = create_test_session(&mgr, &temp_room_cwd).await;
        mgr.set_context_percent(temp_id, Some(15)).await;

        let room_id = create_test_session(
            &mgr,
            "/repos/AgentsCommander_iac/.ac/room-28-ac-dev-team/__agent_coord",
        )
        .await;
        mgr.set_context_percent(room_id, Some(42)).await;

        let wg_id =
            create_test_session(&mgr, "/repos/AgentsCommander_iac/.ac/wg-5-legacy/__agent_a").await;

        let proj_custom_id =
            create_test_session(&mgr, "/repos/AgentsCommander_iac/.ac/plans").await;
        mgr.rename_session(proj_custom_id, "Planner".into())
            .await
            .expect("rename proj custom");
        mgr.set_context_percent(proj_custom_id, Some(8)).await;

        let plain_id = create_test_session(&mgr, "/tmp/custom-work").await;
        mgr.rename_session(plain_id, "Scratch Shell".into())
            .await
            .expect("rename plain");

        (root_id, temp_id, room_id, wg_id, proj_custom_id, plain_id)
    };

    let app = tauri::test::mock_builder()
        .manage(Arc::clone(&manager))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let handle = app.handle();

    assert_eq!(
        handle
            .outbound_prefix(&root_id.to_string())
            .await
            .as_deref(),
        Some("Root Agent - CTX 42%: ")
    );
    assert_eq!(
        handle
            .outbound_prefix(&temp_id.to_string())
            .await
            .as_deref(),
        Some("tr07 - CTX 15%: ")
    );
    assert_eq!(
        handle
            .outbound_prefix(&room_id.to_string())
            .await
            .as_deref(),
        Some("AgentsCommander_iac - room-28 - CTX 42%: ")
    );
    assert_eq!(
        handle.outbound_prefix(&wg_id.to_string()).await.as_deref(),
        Some("AgentsCommander_iac - wg-5 - CTX --%: ")
    );
    assert_eq!(
        handle
            .outbound_prefix(&proj_custom_id.to_string())
            .await
            .as_deref(),
        Some("AgentsCommander_iac - Planner - CTX 8%: ")
    );
    assert_eq!(
        handle
            .outbound_prefix(&plain_id.to_string())
            .await
            .as_deref(),
        Some("Scratch Shell - CTX --%: ")
    );
}

#[tokio::test]
async fn outbound_prefix_tracks_live_context_and_rename_and_releases_g1() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let id = {
        let mgr = manager.read().await.clone();
        let id = create_test_session(&mgr, "/tmp/live-work").await;
        mgr.rename_session(id, "Initial Name".into())
            .await
            .expect("initial rename");
        id
    };

    let app = tauri::test::mock_builder()
        .manage(Arc::clone(&manager))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app");
    let handle = app.handle();
    let sid = id.to_string();

    assert_eq!(
        handle.outbound_prefix(&sid).await.as_deref(),
        Some("Initial Name - CTX --%: ")
    );
    // Confirm G1 read guard is released immediately after outbound_prefix completes.
    drop(
        manager
            .try_write()
            .expect("G1 must be released after outbound_prefix"),
    );

    let mgr = manager.read().await.clone();
    mgr.set_context_percent(id, Some(42)).await;
    assert_eq!(
        handle.outbound_prefix(&sid).await.as_deref(),
        Some("Initial Name - CTX 42%: ")
    );

    mgr.set_context_percent(id, Some(67)).await;
    mgr.rename_session(id, "Renamed Live".into())
        .await
        .expect("live rename");
    assert_eq!(
        handle.outbound_prefix(&sid).await.as_deref(),
        Some("Renamed Live - CTX 67%: ")
    );

    mgr.set_context_percent(id, None).await;
    assert_eq!(
        handle.outbound_prefix(&sid).await.as_deref(),
        Some("Renamed Live - CTX --%: ")
    );
    drop(
        manager
            .try_write()
            .expect("G1 must stay released after repeated outbound_prefix calls"),
    );
}

#[tokio::test]
async fn outbound_prefix_returns_none_for_invalid_uuid_pending_create_or_missing_manager() {
    let app_without_manager = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app without manager");
    let valid_uuid = Uuid::new_v4().to_string();
    assert_eq!(
        app_without_manager
            .handle()
            .outbound_prefix(&valid_uuid)
            .await,
        None
    );

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pending_id = manager
        .read()
        .await
        .insert_pending_session_for_test("/repos/Proj/.ac/room-1-team".into())
        .await;

    let app = tauri::test::mock_builder()
        .manage(Arc::clone(&manager))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build app with manager");
    let handle = app.handle();

    assert_eq!(handle.outbound_prefix("not-a-uuid").await, None);
    assert_eq!(handle.outbound_prefix(&pending_id.to_string()).await, None);
    assert_eq!(handle.outbound_prefix(&valid_uuid).await, None);
}
