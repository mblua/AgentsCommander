use super::container_shutdown::{
    assert_pending_container_shutdown_waits_for_stop,
    assert_real_pending_container_start_shutdown_waits_for_stop, await_pending_rows_rolled_back,
    build_selection_test_app, container_pty, gated_stop_container_backend,
};
use super::*;

async fn create_live_local_pending(
    coordinator: &SelectionCoordinator,
    manager_handle: &SessionManager,
    backend: &LifecycleTestBackend,
    pty: &Mutex<PtyManager>,
    working_directory: &str,
) -> (CreateFinalizationTicket, crate::session::session::Session) {
    use crate::pty::backend::SessionBackendKind;

    let mut ticket = coordinator
        .reserve_create(TrustedCreateIntent::Background)
        .await
        .unwrap();
    let session = manager_handle
        .create_pending_session(
            &mut ticket,
            "shell".to_string(),
            Vec::new(),
            working_directory.to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    backend.set_live(session.id, true);
    pty.lock()
        .unwrap()
        .record_route(session.id, SessionBackendKind::LocalProcess);
    (ticket, session)
}

async fn wait_for_create_rollback(
    manager_handle: &SessionManager,
    pty: &Mutex<PtyManager>,
    session_id: Uuid,
    label: &str,
) {
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let aggregate = manager_handle.aggregate_snapshot().await;
            if !aggregate.pending_ids.contains(&session_id)
                && !pty.lock().unwrap().has_session(session_id)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect(label);
}

#[tokio::test]
async fn shutdown_drain_runs_common_resource_rollback_for_finalize_and_drop_jobs() {
    use crate::pty::backend::{PtyBackend, SessionBackendKind};

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(&manager))
        .manage(Arc::clone(&pty))
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build shutdown-drain app");
    coordinator.start(app.handle().clone()).unwrap();
    let guard = coordinator.submit_restore_first().await.unwrap();
    let manager_handle = manager.read().await.clone();

    let mut finalizer_ticket = coordinator
        .reserve_create(TrustedCreateIntent::Background)
        .await
        .unwrap();
    let finalizer_session = manager_handle
        .create_pending_session(
            &mut finalizer_ticket,
            "shell".to_string(),
            Vec::new(),
            "C:/shutdown-finalizer".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    backend.set_live(finalizer_session.id, true);
    pty.lock()
        .unwrap()
        .record_route(finalizer_session.id, SessionBackendKind::LocalProcess);

    let mut drop_ticket = coordinator
        .reserve_create(TrustedCreateIntent::Background)
        .await
        .unwrap();
    let drop_session = manager_handle
        .create_pending_session(
            &mut drop_ticket,
            "shell".to_string(),
            Vec::new(),
            "C:/shutdown-drop".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    backend.set_live(drop_session.id, true);
    pty.lock()
        .unwrap()
        .record_route(drop_session.id, SessionBackendKind::LocalProcess);

    let finalizer = tokio::spawn(async move { finalizer_ticket.finalize(Vec::new()).await });
    drop(drop_ticket);
    tokio::task::yield_now().await;
    let close = {
        let coordinator = coordinator.clone();
        tokio::spawn(async move { coordinator.close_and_join().await })
    };
    tokio::time::timeout(Duration::from_secs(1), async {
        while !coordinator.inner.shutdown.is_cancelled() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("shutdown signal becomes visible");
    guard.finish();
    close.await.expect("join close task");

    assert_eq!(
        finalizer
            .await
            .expect("join finalizer caller")
            .expect_err("queued finalizer is unavailable during shutdown"),
        SelectionCoordinatorError::Unavailable.to_string()
    );
    assert_eq!(backend.kill_count(finalizer_session.id), 1);
    assert_eq!(backend.kill_count(drop_session.id), 1);
    assert!(!backend.has_session(finalizer_session.id));
    assert!(!backend.has_session(drop_session.id));
    assert!(!pty.lock().unwrap().has_session(finalizer_session.id));
    assert!(!pty.lock().unwrap().has_session(drop_session.id));
    let aggregate = manager_handle.aggregate_snapshot().await;
    assert!(aggregate.pending_ids.is_empty());
    assert!(aggregate.sessions.is_empty());
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    assert!(coordinator.inner.worker.lock().unwrap().is_none());
}

#[tokio::test]
async fn normal_shutdown_drain_joins_pending_container_stop_exactly_once() {
    assert_pending_container_shutdown_waits_for_stop(false).await;
}

#[tokio::test]
async fn normal_shutdown_drain_joins_real_pending_container_start_and_stop_exactly_once() {
    assert_real_pending_container_start_shutdown_waits_for_stop(
        false,
        false,
        CanceledStartStopOutcome::Success,
    )
    .await;
}

#[tokio::test]
async fn cancelled_and_panicked_post_spawn_creates_roll_back_without_ghost_events() {
    use tauri::Listener;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = build_selection_test_app(&manager, &pty, "build cancellation rollback app");
    coordinator.start(app.handle().clone()).unwrap();
    coordinator.submit_restore_first().await.unwrap().finish();
    let manager_handle = manager.read().await.clone();
    let (events_tx, events_rx) = std::sync::mpsc::channel();
    for event_name in ["session_created", "session_switched"] {
        let events_tx = events_tx.clone();
        app.listen_any(event_name, move |_| {
            let _ = events_tx.send(event_name);
        });
    }

    let (cancelled_ticket, cancelled_session) = create_live_local_pending(
        &coordinator,
        &manager_handle,
        &backend,
        &pty,
        "C:/cancelled-create",
    )
    .await;
    let (cancel_started, cancel_started_rx) = oneshot::channel();
    let cancelled_task = tokio::spawn(async move {
        let ticket = cancelled_ticket;
        let _ = cancel_started.send(());
        std::future::pending::<()>().await;
        drop(ticket);
    });
    cancel_started_rx.await.unwrap();
    cancelled_task.abort();
    assert!(cancelled_task.await.unwrap_err().is_cancelled());

    wait_for_create_rollback(
        &manager_handle,
        &pty,
        cancelled_session.id,
        "cancelled create rollback completes",
    )
    .await;
    assert_eq!(backend.kill_count(cancelled_session.id), 1);

    let (panicked_ticket, panicked_session) = create_live_local_pending(
        &coordinator,
        &manager_handle,
        &backend,
        &pty,
        "C:/panicked-create",
    )
    .await;
    let panicked_task = tokio::spawn(async move {
        let _ticket = panicked_ticket;
        panic!("synthetic create task panic");
    });
    assert!(panicked_task.await.unwrap_err().is_panic());

    wait_for_create_rollback(
        &manager_handle,
        &pty,
        panicked_session.id,
        "panicked create rollback completes",
    )
    .await;
    assert_eq!(backend.kill_count(panicked_session.id), 1);
    assert!(manager_handle
        .aggregate_snapshot()
        .await
        .sessions
        .is_empty());
    assert!(events_rx.try_recv().is_err());
    await_state_eq(
        "create ticket and admission permits return after rollback",
        Duration::from_secs(1),
        || {
            (
                coordinator.inner.create_tickets.available_permits(),
                coordinator.inner.admission.available_permits(),
            )
        },
        (CREATE_TICKET_CAPACITY, COORDINATOR_ADMISSION_CAPACITY),
        String::new,
    )
    .await;
    coordinator.close_and_join().await;
}

#[tokio::test]
async fn capped_shutdown_aborts_a_held_worker_then_cleans_pending_resources_and_keys() {
    use crate::pty::backend::PtyBackend;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = build_selection_test_app(&manager, &pty, "build capped shutdown app");
    coordinator.start(app.handle().clone()).unwrap();
    let guard = coordinator.submit_restore_first().await.unwrap();
    let manager_handle = manager.read().await.clone();

    let (ticket, pending) = create_live_local_pending(
        &coordinator,
        &manager_handle,
        &backend,
        &pty,
        "C:/aborted-shutdown",
    )
    .await;
    let finalizer = tokio::spawn(async move { ticket.finalize(Vec::new()).await });
    let route_waiter = {
        let sender = coordinator.container_lifecycle_sender();
        tokio::spawn(async move { sender.route_lost(pending.id, 9).await })
    };
    await_state_eq(
        "route-loss key is registered behind the held worker",
        Duration::from_secs(1),
        || coordinator.inner.critical_keys.lock().unwrap().is_empty(),
        false,
        String::new,
    )
    .await;

    let started = std::time::Instant::now();
    coordinator
        .close_and_join_with_budget(Duration::from_millis(25))
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "capped coordinator shutdown must not wait for the held transaction"
    );
    guard.finish();

    assert_eq!(
        finalizer.await.unwrap().unwrap_err(),
        SelectionCoordinatorError::Unavailable.to_string()
    );
    assert_eq!(
        route_waiter.await.unwrap().unwrap_err(),
        SelectionCoordinatorError::Unavailable.to_string()
    );
    await_state_eq(
        "capped close cleanup kills the pending session",
        Duration::from_secs(1),
        || {
            (
                backend.kill_count(pending.id),
                backend.has_session(pending.id),
                pty.lock().unwrap().has_session(pending.id),
            )
        },
        (1, false, false),
        String::new,
    )
    .await;
    assert_eq!(backend.kill_count(pending.id), 1);
    assert!(!backend.has_session(pending.id));
    assert!(!pty.lock().unwrap().has_session(pending.id));
    await_pending_rows_rolled_back(
        &manager_handle,
        "retained pending-create rollback reaches terminal manager state",
    )
    .await;
    let aggregate = manager_handle.aggregate_snapshot().await;
    assert!(aggregate.pending_ids.is_empty());
    assert!(aggregate.sessions.is_empty());
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    assert!(coordinator.inner.worker.lock().unwrap().is_none());
}

#[tokio::test]
async fn capped_shutdown_abort_joins_pending_container_stop_exactly_once() {
    // The restore barrier forces capped close; the later sweep owns immediate cleanup.
    // Worker counters are accounting, not proof of physical joins or deadline races.
    assert_pending_container_shutdown_waits_for_stop(true).await;
}

#[tokio::test]
async fn capped_shutdown_abort_joins_real_pending_container_start_and_stop_exactly_once() {
    assert_real_pending_container_start_shutdown_waits_for_stop(
        true,
        false,
        CanceledStartStopOutcome::Success,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canceled_real_start_worker_spawn_failure_falls_back_without_losing_handle() {
    assert_real_pending_container_start_shutdown_waits_for_stop(
        true,
        true,
        CanceledStartStopOutcome::Success,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canceled_real_start_stop_error_retains_and_retries_the_deterministic_handle() {
    assert_real_pending_container_start_shutdown_waits_for_stop(
        true,
        true,
        CanceledStartStopOutcome::Error,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canceled_real_start_stop_panic_retains_and_retries_the_deterministic_handle() {
    assert_real_pending_container_start_shutdown_waits_for_stop(
        true,
        true,
        CanceledStartStopOutcome::Panic,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installed_handle_cleanup_worker_spawn_failure_falls_back_without_panic() {
    use crate::pty::backend::SessionBackendKind;
    use crate::pty::container_runtime::ContainerRuntimeHandle;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let (runtime, stop_started_rx, container_backend) =
        gated_stop_container_backend(Duration::from_secs(30));
    container_backend.inject_shutdown_worker_spawn_failure_for_test();
    let pty = container_pty(&container_backend);
    let session_id = Uuid::new_v4();
    let _transport_receiver =
        container_backend.insert_active_runtime_handle_for_test(ContainerRuntimeHandle {
            session_id,
            container_id: format!("container-{session_id}"),
        });
    pty.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .record_route(session_id, SessionBackendKind::ContainerTransport);

    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = build_selection_test_app(
        &manager,
        &pty,
        "build installed-handle admission-failure app",
    );
    coordinator
        .start(app.handle().clone())
        .expect("start installed-handle admission-failure coordinator");
    coordinator
        .submit_restore_first()
        .await
        .expect("submit installed-handle restore")
        .finish();

    let kill_pty = Arc::clone(&pty);
    let kill = tokio::task::spawn_blocking(move || {
        match catch_unwind(AssertUnwindSafe(|| {
            kill_pty
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .kill(session_id)
        })) {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(_) => Err("cleanup admission failure panicked".to_string()),
        }
    });
    tokio::time::timeout(Duration::from_secs(1), stop_started_rx)
        .await
        .expect("installed-handle fallback stop starts")
        .expect("installed-handle fallback stop witness is delivered");
    assert_eq!(runtime.stop_calls.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.active_stops.load(Ordering::SeqCst), 1);
    assert!(!container_backend.contains_transport_state_for_test(session_id));
    assert_eq!(
        container_backend.shutdown_work_state_for_test(),
        (false, 1, 1)
    );
    assert_eq!(container_backend.shutdown_worker_count_for_test(), 0);

    let close_budget = Duration::from_millis(200);
    let close_started = Instant::now();
    coordinator.close_and_join_with_budget(close_budget).await;
    assert!(
        close_started.elapsed() <= close_budget + Duration::from_millis(550),
        "installed-handle close must consume the shared deadline"
    );
    tokio::time::timeout(Duration::from_secs(1), kill)
        .await
        .expect("installed-handle fallback kill finishes after shutdown cancellation")
        .expect("join installed-handle fallback kill")
        .expect("cleanup admission failure must not panic or lose the stop");

    assert_installed_handle_cleanup_drained(
        &manager,
        &runtime,
        &container_backend,
        &pty,
        session_id,
    )
    .await;
}

async fn assert_installed_handle_cleanup_drained(
    manager: &tokio::sync::RwLock<SessionManager>,
    runtime: &GatedStopRuntime,
    container_backend: &crate::pty::container_backend::ContainerTransportBackend,
    pty: &Mutex<PtyManager>,
    session_id: Uuid,
) {
    let manager_handle = manager.read().await.clone();
    let aggregate = manager_handle.aggregate_snapshot().await;
    assert!(aggregate.sessions.is_empty());
    assert!(aggregate.pending_ids.is_empty());
    assert_eq!(runtime.stop_calls.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.active_stops.load(Ordering::SeqCst), 0);
    assert!(runtime.deadline_seen.load(Ordering::SeqCst));
    assert!(!container_backend.contains_transport_state_for_test(session_id));
    assert!(!pty
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .has_session(session_id));
    await_state_eq(
        "installed-handle cleanup drains shutdown work",
        Duration::from_secs(1),
        || container_backend.shutdown_observation_for_test(),
        (true, 0, 0, 0),
        String::new,
    )
    .await;
    assert_eq!(
        container_backend.shutdown_work_state_for_test(),
        (true, 0, 0)
    );
    assert_eq!(container_backend.shutdown_worker_count_for_test(), 0);
    pty.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .stop_all_started_containers_blocking(Duration::from_secs(1));
    assert_eq!(
        runtime.stop_calls.load(Ordering::SeqCst),
        1,
        "later global sweep must not repeat the recovered stop"
    );
}

fn build_retention_app(
    manager: &Arc<tokio::sync::RwLock<SessionManager>>,
    pty: &Arc<Mutex<PtyManager>>,
) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(manager))
        .manage(Arc::clone(pty))
        .manage(crate::config::settings::new_settings_state(
            crate::config::settings::AppSettings::default(),
        ))
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build retention test app")
}

fn background_restart_request() -> crate::commands::session::RestartJobRequest {
    crate::commands::session::RestartJobRequest {
        session_id: Uuid::new_v4(),
        agent_id: None,
        requested_profile: None,
        skip_auto_resume: None,
        activate_after: false,
        intent: TrustedRestartIntent::Background,
        communication_override: None,
        enforcement: crate::config::sessions_persistence::default_creation_gate_enforcement(),
    }
}

async fn assert_rejected_restarts_reclaim_admission(
    coordinator: &SelectionCoordinator,
    app: &tauri::App<tauri::test::MockRuntime>,
) {
    // Real entry admission, worker return, source lease release and result
    // publication must reclaim capacity before the next accepted entry.
    for _ in 0..(COORDINATOR_ADMISSION_CAPACITY + 1) {
        let error = coordinator
            .restart_lifecycle(app.handle().clone(), background_restart_request())
            .await
            .unwrap_err();
        assert_eq!(error, "Session not found");
        assert!(coordinator
            .inner
            .retained_replacements
            .lock()
            .unwrap()
            .entries
            .is_empty());
    }
}

#[tokio::test]
async fn joined_worker_retains_no_coordinator_or_extra_pty_owner() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let weak_inner = Arc::downgrade(&coordinator.inner);
    let app = build_retention_app(&manager, &pty);
    coordinator.start(app.handle().clone()).unwrap();
    coordinator.submit_restore_first().await.unwrap().finish();
    assert_rejected_restarts_reclaim_admission(&coordinator, &app).await;
    let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
    let pending = {
        let coordinator = coordinator.clone();
        let app = app.handle().clone();
        tokio::spawn(async move {
            coordinator
                .restart_lifecycle(app, background_restart_request())
                .await
        })
    };
    let owner = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let owner = coordinator
                .inner
                .retained_replacements
                .lock()
                .unwrap()
                .entries
                .values()
                .next()
                .cloned();
            if let Some(owner) = owner {
                let queued = owner.state.lock().unwrap().stage == ReplacementStage::Queued;
                if queued {
                    break owner;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("real worker reaches the current-authority U wait");
    let mut unsafe_before = Vec::new();
    coordinator.inspect_retained_entries(&mut unsafe_before);
    assert!(!unsafe_before.is_empty(), "active entry is not terminal");
    coordinator.seal_retained_entries();
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    drop(permit);
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if owner.state.lock().unwrap().stage == ReplacementStage::EntryTerminal {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("caller loss does not stop the accepted core");
    assert_eq!(
        coordinator
            .inner
            .retained_replacements
            .lock()
            .unwrap()
            .entries
            .len(),
        1,
        "seal prohibits removal of the now verified terminal entry"
    );
    let mut unsafe_after = Vec::new();
    coordinator.inspect_retained_entries(&mut unsafe_after);
    assert!(
        unsafe_after.is_empty(),
        "real returned/released entry is safe after seal: {unsafe_after:?}"
    );
    drop(owner);
    coordinator.close_and_join().await;
    assert!(coordinator.inner.worker.lock().unwrap().is_none());

    drop(coordinator);
    assert!(weak_inner.upgrade().is_none());
    assert_eq!(Arc::strong_count(&manager), 2);
    assert_eq!(Arc::strong_count(&pty), 2);
    assert_eq!(Arc::strong_count(&backend), 2);
    drop(app);
}

use super::super::replacement_fixture::{
    matches_retention, reject_altered_retention, shutdown_owner, shutdown_pty_work, shutdown_work,
    ExpectedRetention,
};
use crate::pty::backend::SessionBackendKind;

#[tokio::test]
async fn retained_pending_create() {
    tokio::time::timeout(Duration::from_secs(10), retained_close(false))
        .await
        .unwrap();
}

#[tokio::test]
async fn retained_finalized_publish() {
    tokio::time::timeout(Duration::from_secs(10), retained_close(true))
        .await
        .unwrap();
}

async fn retained_close(finalized: bool) {
    use super::super::shutdown_cleanup::record_owned_cleanup;
    use crate::pty::backend::PtyBackend;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    let coordinator = SelectionCoordinator::new(manager.clone(), CancellationToken::new());
    let app = build_selection_test_app(&manager, &pty, "retained shutdown");
    coordinator.start(app.handle().clone()).unwrap();
    coordinator.submit_restore_first().await.unwrap().finish();
    let manager = manager.read().await.clone();
    let cwd = tempfile::Builder::new()
        .prefix("private-cwd")
        .tempdir()
        .unwrap();
    let mut ticket = coordinator
        .reserve_create(TrustedCreateIntent::Background)
        .await
        .unwrap();
    let row = manager
        .create_pending_session(
            &mut ticket,
            "shell".into(),
            Vec::new(),
            cwd.path().to_str().unwrap().into(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let session = row.id;
    let binding = manager
        .pending_create_bindings()
        .await
        .into_iter()
        .find(|b| b.session_id() == session)
        .unwrap();
    let empty = || {
        assert!(!backend.has_session(session));
        assert!(backend.live.lock().unwrap().is_empty());
        assert_eq!(backend.kill_count(session), 0);
        let pty = pty.lock().unwrap();
        assert!(!pty.has_session(session));
        assert!(pty.backend_kind(session).is_none());
    };
    empty();
    let wake = Uuid::new_v4();
    let owner = shutdown_owner(
        &coordinator,
        binding,
        row.clone(),
        shutdown_work(wake.to_string()),
        false,
    );
    let mut expected = vec![ExpectedRetention::replacement(
        &owner, session, wake, true, false,
    )];
    let mut probe = Vec::new();
    record_owned_cleanup(&mut probe, &owner, binding, Ok(()));
    assert!(probe.is_empty());
    record_owned_cleanup(&mut probe, &owner, binding, Err("source-active"));
    assert!(matches_retention(&probe, &expected, false));
    expected.push(ExpectedRetention::replacement(
        &owner, session, wake, false, false,
    ));
    let other = Uuid::new_v4();
    let other_wake = Uuid::new_v4();
    if finalized {
        let published = shutdown_owner(
            &coordinator,
            port_test_binding(other),
            row.clone(),
            shutdown_work(other_wake.to_string()),
            true,
        );
        expected.push(ExpectedRetention::replacement(
            &published, other, other_wake, false, true,
        ));
    }
    let report = coordinator
        .close_and_join_with_budget(Duration::from_secs(5))
        .await;
    assert!(!report.persistence_safe);
    assert!(!crate::shutdown_persistence_allowed(
        report.persistence_safe,
        true
    ));
    assert_eq!(manager.pending_create_bindings().await, vec![binding]);
    assert_eq!(
        manager.get_pending_session(binding).await.unwrap().token,
        row.token
    );
    empty();
    let lines = report.retained;
    assert!(matches_retention(&lines, &expected, false), "{lines:?}");
    reject_altered_retention(&lines, &expected, session, wake, other, other_wake);
    let combined = crate::combined_shutdown_retained_diagnostics(lines, vec![]);
    assert!(
        matches_retention(&combined, &expected, true),
        "{combined:?}"
    );
    drop(ticket);
}

#[tokio::test]
async fn retained_root_identity() {
    use replacement::OwnedReplacementDescriptor::EntryRoot;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let backend = Arc::new(LifecycleTestBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend)));
    let app = build_selection_test_app(&manager, &pty, "root identity");
    for bind in [false, true] {
        let coordinator = SelectionCoordinator::new(manager.clone(), CancellationToken::new());
        coordinator.port_test_running_unstarted();
        let (owner, executor_nonce) =
            SelectionCoordinator::prepare_lifecycle_owner(EntryRoot(RootJobRequest {
                requested_agent_id: None,
                requested_profile: None,
                skip_auto_resume_for_new_session: false,
                intent: TrustedCreateIntent::Background,
                select_after: true,
            }));
        coordinator.insert_lifecycle_entry(&owner).unwrap();
        owner.transition(&mut owner.state.lock().unwrap(), ReplacementStage::Queued);
        let entry = OwnedLifecycleEntry {
            owner: owner.clone(),
            executor_nonce,
            authority: None,
        };
        let transaction = coordinator
            .port_test_transaction(app.handle().clone())
            .for_lifecycle_entry(&entry);
        let inspect = || {
            let mut lines = Vec::new();
            coordinator.inspect_retained_entries(&mut lines);
            assert_eq!(lines.len(), 1);
            lines.pop().unwrap()
        };
        assert!(inspect().contains(" session=none wake=none "));
        let observed = Uuid::new_v4();
        transaction.observe_root_destination(observed);
        let session = if bind {
            let binding = port_test_binding(Uuid::new_v4());
            assert!(transaction.retain_entry_create_binding(binding));
            binding.session_id()
        } else {
            let guard = transaction
                .start_lifecycle_effect(LifecycleEffectSlot::Publication)
                .unwrap();
            let attempt = guard.attempt;
            drop(guard);
            let line = inspect();
            assert!(line.contains("from=Executing stage=Ambiguous detail=entry-stage"));
            assert!(line.ends_with(&format!(
                "effect_slot=9 effect_state=ambiguous attempt={attempt}"
            )));
            observed
        };
        let valid = |line: &str| line.contains(&format!(" session={session} wake=none "));
        let line = inspect();
        assert!(valid(&line));
        let wrong = if bind {
            observed.to_string()
        } else {
            "none".into()
        };
        assert!(!valid(&line.replace(&session.to_string(), &wrong)));
        assert!(!owner
            .state
            .lock()
            .unwrap()
            .entry_terminal_is_verified(owner.operation));
    }
}

#[tokio::test]
async fn retained_inspection() {
    assert!(!crate::shutdown_persistence_allowed(true, false));
    let cwd = tempfile::tempdir().unwrap();
    let manager = SessionManager::new();
    let previous = manager
        .create_session(
            "shell".into(),
            Vec::new(),
            cwd.path().to_str().unwrap().into(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let injection = Uuid::new_v4();
    for (work, wake) in [
        (shutdown_work("private-message".into()), "invalid".into()),
        (shutdown_pty_work(injection), injection.to_string()),
    ] {
        let coordinator = SelectionCoordinator::new(
            Arc::new(tokio::sync::RwLock::new(manager.clone())),
            CancellationToken::new(),
        );
        coordinator.port_test_running_unstarted();
        let session = Uuid::new_v4();
        let owner = shutdown_owner(
            &coordinator,
            port_test_binding(session),
            previous.clone(),
            work,
            false,
        );
        let inspect = |detail: &str| {
            let mut lines = Vec::new();
            coordinator.inspect_retained_entries(&mut lines);
            let operation = owner.operation;
            let expected = ExpectedRetention {
                started: owner.started_at,
                line: format!(
                    "reason=retained-lifecycle-entry operation={operation} state=unsafe \
                     session={session} wake={wake} age_ms=AGE from=Admitted stage=PendingCreate \
                     detail={detail} transition_source=last"
                ),
            };
            assert!(matches_retention(&lines, &[expected], false), "{lines:?}");
        };
        let guard = owner.state.lock().unwrap();
        inspect("owner-busy");
        drop(guard);
        assert!(catch_unwind(AssertUnwindSafe(|| {
            let _guard = owner.state.lock().unwrap();
            panic!("controlled poison");
        }))
        .is_err());
        inspect("owner-poisoned");
    }
}
