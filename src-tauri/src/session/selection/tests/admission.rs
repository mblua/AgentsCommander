use super::critical_key::{assert_cancelled_critical_waiter_releases_key, CriticalWaitPoint};
use super::*;

#[tokio::test]
async fn admission_and_create_ticket_budgets_are_exact_and_fail_fast() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let coordinator = SelectionCoordinator::new(manager, CancellationToken::new());
    coordinator
        .inner
        .phase
        .store(CoordinatorPhase::Running as u8, Ordering::Release);

    let mut create_tickets = Vec::new();
    for _ in 0..CREATE_TICKET_CAPACITY {
        create_tickets.push(
            coordinator
                .reserve_create(TrustedCreateIntent::Background)
                .await
                .expect("create ticket within budget"),
        );
    }
    assert_eq!(
        coordinator
            .reserve_create(TrustedCreateIntent::Background)
            .await
            .expect_err("seventeenth slow create must fail"),
        SelectionCoordinatorError::Busy
    );

    let mut general = Vec::new();
    for _ in 0..(COORDINATOR_QUEUE_CAPACITY - CREATE_TICKET_CAPACITY) {
        general.push(
            coordinator
                .reserve_auto_close()
                .expect("unparked queue capacity remains available"),
        );
    }
    assert!(matches!(
        coordinator.reserve_auto_close(),
        Err(SelectionCoordinatorError::Busy)
    ));
    assert_eq!(
        COORDINATOR_ADMISSION_CAPACITY,
        COORDINATOR_QUEUE_CAPACITY + 1
    );

    drop(general);
    drop(create_tickets);
    coordinator
        .reserve_auto_close()
        .expect("dropped reservations return capacity");
}

#[tokio::test]
async fn route_loss_admission_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::RouteLoss,
        CriticalWaitPoint::AdmissionPermit,
    )
    .await;
}

#[tokio::test]
async fn route_loss_queue_slot_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::RouteLoss,
        CriticalWaitPoint::QueueSlot,
    )
    .await;
}

#[tokio::test]
async fn watchdog_admission_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::WatchdogKill,
        CriticalWaitPoint::AdmissionPermit,
    )
    .await;
}

#[tokio::test]
async fn watchdog_queue_slot_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::WatchdogKill,
        CriticalWaitPoint::QueueSlot,
    )
    .await;
}

#[tokio::test]
async fn background_cleanup_admission_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::BackgroundCleanup,
        CriticalWaitPoint::AdmissionPermit,
    )
    .await;
}

#[tokio::test]
async fn background_cleanup_queue_slot_wait_cancellation_releases_critical_key() {
    assert_cancelled_critical_waiter_releases_key(
        CriticalAdmissionKind::BackgroundCleanup,
        CriticalWaitPoint::QueueSlot,
    )
    .await;
}

#[tokio::test]
async fn full_queue_critical_route_waiter_is_deduplicated_and_runs_after_capacity_returns() {
    use crate::pty::backend::SessionBackendKind;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let session = create_critical_capacity_session(&manager).await;
    let backend = Arc::new(LifecycleTestBackend::default());
    backend.set_live(session.id, true);
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    pty.lock()
        .unwrap()
        .record_route(session.id, SessionBackendKind::LocalProcess);
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = build_critical_capacity_app(&manager, &pty);
    coordinator.start(app.handle().clone()).unwrap();
    let guard = coordinator.submit_restore_first().await.unwrap();
    let mut reservations = (0..COORDINATOR_QUEUE_CAPACITY)
        .map(|_| coordinator.reserve_auto_close().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(coordinator.inner.admission.available_permits(), 0);

    backend.set_live(session.id, false);
    pty.lock()
        .unwrap()
        .remove_route_if_kind(session.id, SessionBackendKind::LocalProcess);
    let mut first_waiter = {
        let sender = coordinator.container_lifecycle_sender();
        tokio::spawn(async move { sender.route_lost(session.id, 82).await })
    };
    await_state_eq(
        "critical waiter registers while the queue is full",
        Duration::from_secs(1),
        || coordinator.inner.critical_keys.lock().unwrap().len(),
        1,
        String::new,
    )
    .await;
    assert_eq!(
        coordinator
            .container_lifecycle_sender()
            .route_lost(session.id, 99)
            .await
            .unwrap(),
        CriticalAdmissionOutcome::AlreadyPending
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut first_waiter)
            .await
            .is_err(),
        "critical waiter must remain pending while all logical capacity is held"
    );

    drop(reservations.pop());
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(reservations);
    guard.finish();
    assert_eq!(
        first_waiter
            .await
            .expect("join critical waiter")
            .expect("critical route-loss result"),
        CriticalAdmissionOutcome::Completed(())
    );
    // Completed is observed before the first waiter's admission guard drops.
    await_route_loss_critical_keys_released(&coordinator).await;
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    assert_eq!(
        manager
            .read()
            .await
            .get_session(session.id)
            .await
            .unwrap()
            .status,
        SessionStatus::Exited(82)
    );
    assert_eq!(
        coordinator
            .container_lifecycle_sender()
            .route_lost(session.id, 100)
            .await
            .unwrap(),
        CriticalAdmissionOutcome::Completed(())
    );
    // Completed is observed before the follow-up probe's admission guard drops.
    await_route_loss_critical_keys_released(&coordinator).await;
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    coordinator.close_and_join().await;
}

async fn create_critical_capacity_session(
    manager: &Arc<tokio::sync::RwLock<SessionManager>>,
) -> crate::session::session::Session {
    use crate::pty::backend::SessionBackendKind;

    manager
        .read()
        .await
        .create_session(
            "shell".to_string(),
            Vec::new(),
            "C:/critical-capacity".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap()
}

fn build_critical_capacity_app(
    manager: &Arc<tokio::sync::RwLock<SessionManager>>,
    pty: &Arc<Mutex<PtyManager>>,
) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(manager))
        .manage(Arc::clone(pty))
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build critical-capacity app")
}

async fn await_route_loss_critical_keys_released(coordinator: &SelectionCoordinator) {
    await_state_eq(
        "route-loss waiter releases every critical key",
        Duration::from_secs(1),
        || coordinator.inner.critical_keys.lock().unwrap().len(),
        0,
        String::new,
    )
    .await;
}

#[tokio::test]
async fn full_queue_keeps_critical_kinds_distinct_and_deduplicates_each_kind() {
    use crate::pty::backend::SessionBackendKind;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let session = manager
        .read()
        .await
        .create_session(
            "shell".to_string(),
            Vec::new(),
            "C:/critical-kind-capacity".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        LifecycleTestBackend::default(),
    ))));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(&manager))
        .manage(pty)
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build critical-kind app");
    coordinator.start(app.handle().clone()).unwrap();
    let guard = coordinator.submit_restore_first().await.unwrap();
    let reservations = (0..COORDINATOR_QUEUE_CAPACITY)
        .map(|_| coordinator.reserve_auto_close().unwrap())
        .collect::<Vec<_>>();

    let route = {
        let sender = coordinator.container_lifecycle_sender();
        tokio::spawn(async move { sender.route_lost(session.id, 31).await })
    };
    let watchdog = {
        let coordinator = coordinator.clone();
        tokio::spawn(async move { coordinator.watchdog_resource_kill(session.id).await })
    };
    let cleanup = {
        let coordinator = coordinator.clone();
        tokio::spawn(async move { coordinator.background_destroy(session.id).await })
    };
    tokio::time::timeout(Duration::from_secs(1), async {
        while coordinator.inner.critical_keys.lock().unwrap().len() != 3 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("all critical kinds register independently at full capacity");

    assert!(matches!(
        coordinator
            .container_lifecycle_sender()
            .route_lost(session.id, 32)
            .await
            .unwrap(),
        CriticalAdmissionOutcome::AlreadyPending
    ));
    assert!(matches!(
        coordinator
            .watchdog_resource_kill(session.id)
            .await
            .unwrap(),
        WatchdogKillOutcome::AlreadyInFlight
    ));
    assert!(matches!(
        coordinator.background_destroy(session.id).await.unwrap(),
        CriticalAdmissionOutcome::AlreadyPending
    ));

    coordinator
        .close_and_join_with_budget(Duration::from_millis(25))
        .await;
    guard.finish();
    drop(reservations);
    for error in [
        route.await.unwrap().unwrap_err(),
        watchdog.await.unwrap().unwrap_err(),
        cleanup.await.unwrap().unwrap_err(),
    ] {
        assert_eq!(error, SelectionCoordinatorError::Unavailable.to_string());
    }
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    assert!(coordinator.inner.worker.lock().unwrap().is_none());
}

// An absent session UUID reports NoPublicSession, distinctly from the
// in-flight case, and does so before any admission is reserved or job enqueued.
#[tokio::test]
async fn watchdog_kill_reports_no_public_session_for_absent_uuid() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        LifecycleTestBackend::default(),
    ))));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(&manager))
        .manage(pty)
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build no-public-session app");
    coordinator.start(app.handle().clone()).unwrap();
    let restore = coordinator.submit_restore_first().await.unwrap();

    // Every envelope slot is taken and the restore barrier is still held, so ANY
    // attempt to reserve a critical admission would park indefinitely. Returning
    // promptly is therefore proof that the absent-session check runs before the
    // reservation and before a CoordinatorJob::ResourceKill can be enqueued.
    let mut reservations = Vec::new();
    while let Ok(reservation) = coordinator.reserve_auto_close() {
        reservations.push(reservation);
    }
    assert!(!reservations.is_empty());

    let outcome = tokio::time::timeout(
        Duration::from_secs(1),
        coordinator.watchdog_resource_kill(Uuid::new_v4()),
    )
    .await
    .expect("absent-session watchdog kill returns without reserving admission")
    .unwrap();
    assert!(matches!(outcome, WatchdogKillOutcome::NoPublicSession));
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());

    restore.finish();
    coordinator.close_and_join().await;
    drop(reservations);
}

// With the WatchdogKill critical key held for a PUBLIC uuid, the second
// call reports AlreadyInFlight, never NoPublicSession. The orphan fallback keys off
// the second variant only, so conflating them would re-enter a live cleanup.
#[tokio::test]
async fn watchdog_kill_reports_already_in_flight_when_key_held() {
    use crate::pty::backend::SessionBackendKind;

    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let session = manager
        .read()
        .await
        .create_session(
            "shell".to_string(),
            Vec::new(),
            "C:/watchdog-in-flight".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        LifecycleTestBackend::default(),
    ))));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(&manager))
        .manage(pty)
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build already-in-flight app");
    coordinator.start(app.handle().clone()).unwrap();
    let guard = coordinator.submit_restore_first().await.unwrap();
    let reservations = (0..COORDINATOR_QUEUE_CAPACITY)
        .map(|_| coordinator.reserve_auto_close().unwrap())
        .collect::<Vec<_>>();

    let waiter = {
        let coordinator = coordinator.clone();
        tokio::spawn(async move { coordinator.watchdog_resource_kill(session.id).await })
    };
    tokio::time::timeout(Duration::from_secs(1), async {
        while !coordinator
            .critical_key_registered_for_test(session.id, CriticalAdmissionKind::WatchdogKill)
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the first watchdog kill registers its critical key");

    assert!(matches!(
        coordinator
            .watchdog_resource_kill(session.id)
            .await
            .unwrap(),
        WatchdogKillOutcome::AlreadyInFlight
    ));

    coordinator
        .close_and_join_with_budget(Duration::from_millis(25))
        .await;
    guard.finish();
    drop(reservations);
    assert_eq!(
        waiter.await.unwrap().unwrap_err(),
        SelectionCoordinatorError::Unavailable.to_string()
    );
}

// The absent-session outcomes of the two SIBLING entry points are
// deliberately inconsistent with each other and are left exactly as they are. A
// dedicated WatchdogKillOutcome exists so nobody normalizes all three at once.
#[tokio::test]
async fn absent_session_outcomes_for_route_loss_and_background_destroy_are_unchanged() {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        LifecycleTestBackend::default(),
    ))));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = tauri::test::mock_builder()
        .manage(crate::commands::session::selection_executor::state::<
            tauri::test::MockRuntime,
        >())
        .manage(Arc::clone(&manager))
        .manage(pty)
        .manage(DetachedSessionsState::default())
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build absent-session sibling app");
    coordinator.start(app.handle().clone()).unwrap();
    coordinator.submit_restore_first().await.unwrap().finish();

    assert!(matches!(
        coordinator
            .container_lifecycle_sender()
            .route_lost(Uuid::new_v4(), 7)
            .await
            .unwrap(),
        CriticalAdmissionOutcome::Completed(())
    ));
    assert!(matches!(
        coordinator
            .background_destroy(Uuid::new_v4())
            .await
            .unwrap(),
        CriticalAdmissionOutcome::AlreadyPending
    ));
    assert!(coordinator.inner.critical_keys.lock().unwrap().is_empty());
    coordinator.close_and_join().await;
}

struct FakeClaimQueueFullExec {
    admission: Arc<tokio::sync::Semaphore>,
    has_claim: bool,
    release_ok: bool,
    held_permits: Arc<Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>,
}

impl LifecycleExecutor<MockTx> for FakeClaimQueueFullExec {
    fn prepare<'a>(
        &'a self,
        _: &'a MockTx,
        _: Uuid,
        _: Option<Uuid>,
        _: bool,
        _: Option<&'a str>,
    ) -> Lf<'a, Res<LifecycleAdmission>> {
        Box::pin(async {
            let count = u32::try_from(COORDINATOR_ADMISSION_CAPACITY).unwrap();
            let permits = Arc::clone(&self.admission)
                .try_acquire_many_owned(count)
                .expect("saturate admission permits during prepare");
            *self.held_permits.lock().unwrap() = Some(permits);
            let receipt = Arc::new(std::sync::atomic::AtomicU8::new(1));
            Ok(LifecycleAdmission::Ready(Lease::new(Box::new(()), receipt)))
        })
    }
    fn validate<'a>(&'a self, _: &'a MockTx, _: &'a mut Lease) -> Lf<'a, bool> {
        Box::pin(async { true })
    }
    fn has_claim(&self, _: &Lease) -> bool {
        self.has_claim
    }
    fn release(&self, _: Lease) -> bool {
        self.release_ok
    }
    fn ensure_root_directory(&self, _: LifecycleEffectGuard) -> Res<String> {
        panic!("unused")
    }
    fn destroy<'a>(&'a self, _: &'a MockTx, _: DestroyRequest) -> Lf<'a, Res<DestroyOutcome>> {
        panic!("unused")
    }
    fn restart<'a>(&'a self, _: &'a MockTx, _: RestartJobRequest, _: &'a Lease) -> Lf<'a, Outcome> {
        panic!("unused")
    }
    fn root<'a>(&'a self, _: &'a MockTx, _: RootJobRequest, _: &'a Lease) -> Lf<'a, Outcome> {
        panic!("unused")
    }
    fn conditional_close<'a>(
        &'a self,
        _: &'a MockTx,
        _: crate::pty::manager::ResponseCloseTicket,
    ) -> Lf<'a, Res<()>> {
        panic!("unused")
    }
    fn reconcile<'a>(&'a self, _: &'a MockTx) -> Lf<'a, ()> {
        panic!("unused")
    }
    fn complete_retirement<'a>(&'a self, _: &'a MockTx, _: Uuid) -> Lf<'a, ()> {
        panic!("unused")
    }
    fn execute_fixture<'a>(
        &'a self,
        _: &'a MockTx,
        _: OpaqueFixtureInput,
    ) -> Lf<'a, OpaqueFixtureOutput> {
        panic!("unused")
    }
}

async fn run_queue_full_claim_case(has_claim: bool, release_ok: bool) -> SelectionShutdownReport {
    let manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(Arc::new(
        LifecycleTestBackend::default(),
    ))));
    let coordinator = SelectionCoordinator::new(Arc::clone(&manager), CancellationToken::new());
    let app = build_critical_capacity_app(&manager, &pty);
    let held_permits = Arc::new(Mutex::new(None));
    let executor: Arc<dyn LifecycleExecutor<MockTx>> = Arc::new(FakeClaimQueueFullExec {
        admission: Arc::clone(&coordinator.inner.admission),
        has_claim,
        release_ok,
        held_permits: Arc::clone(&held_permits),
    });
    coordinator
        .start_with_host::<MockRt>(app.handle().clone(), Some(Arc::clone(&executor)))
        .unwrap();
    coordinator.submit_restore_first().await.unwrap().finish();
    coordinator.snapshot().await.unwrap();
    let request = RestartJobRequest {
        session_id: Uuid::new_v4(),
        agent_id: None,
        requested_profile: None,
        skip_auto_resume: None,
        activate_after: false,
        intent: TrustedRestartIntent::Background,
        communication_override: None,
        enforcement: crate::config::sessions_persistence::CreationGateEnforcement::Enforce,
    };
    let error = coordinator
        .restart_lifecycle_with_host::<MockRt>(app.handle().clone(), request, Some(executor))
        .await
        .expect_err("saturated admission must fail envelope enqueue");
    assert_eq!(error, SelectionCoordinatorError::Busy.to_string());
    drop(held_permits.lock().unwrap().take());
    coordinator.close_and_join().await
}

#[tokio::test]
async fn queue_full_entry_records_claim_reached_and_sidecar_release() {
    let retained = run_queue_full_claim_case(true, false).await;
    assert!(!retained.persistence_safe, "{retained:?}");
    assert_eq!(retained.retained.len(), 1, "{retained:?}");
    assert!(
        retained.retained[0].contains("stage=Ambiguous")
            && retained.retained[0].contains("claim=false"),
        "unexpected retained line: {}",
        retained.retained[0]
    );

    let released = run_queue_full_claim_case(true, true).await;
    assert!(released.persistence_safe, "{released:?}");
    assert!(released.retained.is_empty(), "{released:?}");

    let unclaimed = run_queue_full_claim_case(false, false).await;
    assert!(unclaimed.persistence_safe, "{unclaimed:?}");
    assert!(unclaimed.retained.is_empty(), "{unclaimed:?}");
}
