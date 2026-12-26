//! Session selection and lifecycle coordination: the `SelectionCoordinator`, host and
//! effect traits (`SelectionHost`, `SelectionEvents`, `LifecycleExecutor`), response-close
//! registrations, and session-communication events. Admission, authority, payload,
//! replacement and seal logic live in the `selection/` submodules.

use shutdown_cleanup::{
    begin_container_shutdown, cleanup_pending_creates_after_join,
    seal_and_drain_container_shutdown_work_after_join,
};
use std::collections::BTreeMap;
#[cfg(test)]
use std::{any::Any, collections::HashSet, fmt, future::Future, pin::Pin, sync::atomic::Ordering};

use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;
#[cfg(test)]
pub(crate) use turn::BENCH_CONTEXT;
#[cfg(test)]
pub(crate) use turn::TEST_SELECTION_TURN;

use serde::Serialize;
#[cfg(test)]
use tokio::sync::{oneshot, Semaphore};
#[cfg(test)]
use tokio_util::sync::CancellationToken;

use uuid::Uuid;

#[cfg(test)]
use crate::pty::{container_backend::ContainerTransportBackend, manager::PtyManager};
use crate::session::session::SessionInfo;
#[cfg(test)]
use crate::session::{
    manager::{PendingCreateBinding, SessionManager},
    warnings::SessionWarning,
};

#[cfg(test)]
pub(crate) struct OpaqueFixtureInput {
    pub(crate) continuation: OwnedReplacementContinuation,
    pub(crate) payload: Box<dyn Any + Send + Sync>,
}

#[cfg(test)]
pub(crate) struct OpaqueFixtureOutput {
    pub(crate) outcome: replacement_fixture::ReplacementFixtureOutcome,
    pub(crate) payload: Box<dyn Any + Send + Sync>,
}

#[cfg(test)]
impl fmt::Debug for OpaqueFixtureOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpaqueFixtureOutput")
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
impl fmt::Debug for OpaqueFixtureInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpaqueFixtureInput")
            .field("continuation", &self.continuation)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
struct NeutralSelectionContext {
    _local: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(test)]
impl SelectionContext for NeutralSelectionContext {
    type Host = NeutralSelectionHost;
}

#[cfg(test)]
#[derive(Clone)]
struct NeutralSelectionHost {
    sessions: Arc<tokio::sync::RwLock<SessionManager>>,
    pty: Arc<Mutex<PtyManager>>,
    detached: crate::app_state::DetachedSessionsState,
    settings: crate::config::settings::SettingsState,
    response_close: crate::pty::manager::ResponseCloseState,
    coordinator: Option<SelectionCoordinator>,
    optional_present: bool,
}

#[cfg(test)]
impl NeutralSelectionHost {
    fn new(
        sessions: Arc<tokio::sync::RwLock<SessionManager>>,
        pty: Arc<Mutex<PtyManager>>,
        detached: crate::app_state::DetachedSessionsState,
        settings: crate::config::settings::SettingsState,
        response_close: crate::pty::manager::ResponseCloseState,
    ) -> Self {
        Self {
            sessions,
            pty,
            detached,
            settings,
            response_close,
            coordinator: None,
            optional_present: false,
        }
    }
}

#[cfg(test)]
impl SelectionEvents for NeutralSelectionHost {
    fn selection_event(&self, _event: &'static str, _value: serde_json::Value) {}
}

#[cfg(test)]
impl crate::session::warnings::SessionWarningEvents for NeutralSelectionHost {
    fn session_warning(&self, _warning: SessionWarning) {}
}

#[cfg(test)]
struct NeutralSelectionTasks;

#[cfg(test)]
impl task::SelectionTasks for NeutralSelectionTasks {
    fn spawn(
        &self,
        _future: futures::future::BoxFuture<'static, ()>,
    ) -> Pin<Box<dyn task::SelectionTask>> {
        panic!("host contract fixture does not spawn tasks")
    }
}

#[cfg(test)]
impl SelectionResourceEffects<NeutralSelectionContext> for NeutralSelectionHost {
    fn resource_kill<'a>(
        &'a self,
        _transaction: &'a SelectionTransaction<NeutralSelectionContext>,
        _id: Uuid,
        _intent: TrustedResourceIntent,
    ) -> LifecycleFuture<'a, Result<crate::resource_monitor::ResourceKillResult, String>> {
        Box::pin(async { panic!("neutral effect not exercised") })
    }
}

#[cfg(test)]
impl SelectionWindowEffects<NeutralSelectionContext> for NeutralSelectionHost {
    fn detach<'a>(
        &'a self,
        _transaction: &'a SelectionTransaction<NeutralSelectionContext>,
        _id: Uuid,
        _geometry: Option<crate::config::settings::WindowGeometry>,
        _suppress_selection: bool,
    ) -> LifecycleFuture<'a, Result<String, String>> {
        Box::pin(async { panic!("neutral effect not exercised") })
    }

    fn attach<'a>(
        &'a self,
        _transaction: &'a SelectionTransaction<NeutralSelectionContext>,
        _id: Uuid,
    ) -> LifecycleFuture<'a, Result<(), String>> {
        Box::pin(async { panic!("neutral effect not exercised") })
    }
}

#[cfg(test)]
impl SelectionHost<NeutralSelectionContext> for NeutralSelectionHost {
    fn sessions_required(&self) -> &Arc<tokio::sync::RwLock<SessionManager>> {
        &self.sessions
    }

    fn pty_required(&self) -> &Arc<Mutex<PtyManager>> {
        &self.pty
    }

    fn pty_optional(&self) -> Option<&Arc<Mutex<PtyManager>>> {
        self.optional_present.then_some(&self.pty)
    }

    fn detached_required(&self) -> &crate::app_state::DetachedSessionsState {
        &self.detached
    }

    fn settings_required(&self) -> &crate::config::settings::SettingsState {
        &self.settings
    }

    fn response_close_required(&self) -> &crate::pty::manager::ResponseCloseState {
        &self.response_close
    }

    fn response_close_optional(&self) -> Option<&crate::pty::manager::ResponseCloseState> {
        self.optional_present.then_some(&self.response_close)
    }

    fn coordinator_optional(&self) -> Option<&SelectionCoordinator> {
        self.coordinator.as_ref()
    }

    fn tasks(&self) -> &dyn task::SelectionTasks {
        &NeutralSelectionTasks
    }

    fn focus_window(&self, _label: &str) -> Option<Result<(), String>> {
        None
    }

    fn destroy_window(&self, _label: &str) -> Option<Result<(), String>> {
        None
    }
}

pub(crate) struct LifecycleExecutorState<T> {
    executor: Arc<dyn LifecycleExecutor<T>>,
}

impl<T> LifecycleExecutorState<T> {
    pub(crate) fn new(executor: Arc<dyn LifecycleExecutor<T>>) -> Self {
        Self { executor }
    }

    pub(crate) fn get(&self) -> &Arc<dyn LifecycleExecutor<T>> {
        &self.executor
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionPortTestEvent {
    RootDirectoryComplete(bool),
    Validate(bool),
    Accepted(bool),
    NativeEntered,
    NativeOutcome(bool, bool),
    ReleaseAwaitBefore,
    ReleaseAwaitAfter,
    TransactionDropped,
    EntryDropped,
    HoldReleased,
    ResponseDropped,
    ResponseAttempted,
}
#[cfg(test)]
pub(crate) type SelectionPortTestTrace = Arc<Mutex<Vec<(Uuid, Uuid, SelectionPortTestEvent)>>>;

fn response_close_registrations() -> &'static Mutex<BTreeMap<Uuid, ResponseCloseRegistration>> {
    static REGISTRATIONS: OnceLock<Mutex<BTreeMap<Uuid, ResponseCloseRegistration>>> =
        OnceLock::new();
    REGISTRATIONS.get_or_init(Default::default)
}

pub(crate) fn remember_response_close_registration(
    registration: ResponseCloseRegistration,
) -> bool {
    let Ok(mut registrations) = response_close_registrations().lock() else {
        return false;
    };
    registrations.insert(registration.member.session_id, registration);
    true
}

pub(crate) fn response_close_registration(id: Uuid) -> Option<ResponseCloseRegistration> {
    response_close_registrations()
        .lock()
        .ok()?
        .get(&id)
        .cloned()
}

pub(crate) fn forget_response_close_registration(id: Uuid) {
    if let Ok(mut registrations) = response_close_registrations().lock() {
        registrations.remove(&id);
    }
}

pub(crate) async fn poll_response_close<C: SelectionContext>(
    host: &C::Host,
    executor: Option<Arc<dyn LifecycleExecutor<SelectionTransaction<C>>>>,
) {
    let Some(tracker) = host.response_close_optional() else {
        log::debug!(
            target: "agentscommander_lib::response_close_diag",
            "response_close_diag id=unknown site={} stage=poll_health \
             outcome=tracker_missing health=unknown",
            line!()
        );
        return;
    };
    let diagnostic_status = tracker.diagnostic_poll_health();
    if let Some(executor) = executor {
        let transaction = SelectionTransaction::<C>::new_host(host.clone(), Weak::new())
            .with_lifecycle_executor(Arc::clone(&executor));
        executor.reconcile(&transaction).await;
    } else {
        log::debug!(
            target: "agentscommander_lib::response_close_diag",
            "response_close_diag stage=poll_reconcile outcome=executor_missing"
        );
    }
    let Some(coordinator) = host.coordinator_optional() else {
        if diagnostic_status {
            log::debug!(
                target: "agentscommander_lib::response_close_diag",
                "response_close_diag id=unknown site={} stage=poll_status \
                 outcome=coordinator_missing registrations=unknown",
                line!()
            );
        }
        return;
    };
    let registrations = response_close_registrations()
        .lock()
        .ok()
        .map(|registrations| registrations.values().cloned().collect::<Vec<_>>());
    let Some(registrations) = registrations else {
        if diagnostic_status {
            log::debug!(
                target: "agentscommander_lib::response_close_diag",
                "response_close_diag id=unknown site={} stage=poll_status \
                 outcome=registration_lock_error registrations=unknown",
                line!()
            );
        }
        return;
    };
    if diagnostic_status {
        log::debug!(
            target: "agentscommander_lib::response_close_diag",
            "response_close_diag id=unknown site={} outcome=observed stage=poll_status \
             registration_count={}",
            line!(),
            registrations.len()
        );
    }
    for registration in registrations {
        if !registration.tracker.same_state(tracker) {
            registration.diagnostic_poll_outcome(1, "same_tracker_mismatch");
            continue;
        }
        if registration.member.backend != crate::pty::backend::SessionBackendKind::LocalProcess {
            registration.diagnostic_poll_outcome(2, "nonlocal_registration");
            continue;
        }
        let _ = coordinator
            .try_response_close::<C>(host, &registration)
            .await;
    }
}

const COORDINATOR_QUEUE_CAPACITY: usize = 64;

const CREATE_TICKET_CAPACITY: usize = 16;
pub const SHUTDOWN_CLEANUP_BUDGET_SECS: u64 = 5;
const SHUTDOWN_FINALIZATION_RESERVE_MAX: Duration = Duration::from_millis(500);

/// #2475 - test-only timing instrumentation: recording sinks with their own
/// registration id, per-invocation correlation and per-run occupancy.
#[cfg(test)]
pub(crate) mod timing_probe;

#[derive(Debug, Clone)]
pub(crate) struct DormantRestoreRequest {
    pub persisted: crate::config::sessions_persistence::PersistedSession,
    pub working_directory: String,
    pub is_coordinator: bool,
    pub is_root_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionShutdownReport {
    pub persistence_safe: bool,
    pub retained: Vec<String>,
}

fn publish_selection<E: SelectionEvents + ?Sized>(events: &E, payload: &SessionSelection) {
    publish_lifecycle_event(events, "session_switched", payload);
}

fn publish_lifecycle_event<E: SelectionEvents + ?Sized, T: Serialize>(
    events: &E,
    event: &'static str,
    payload: &T,
) {
    let value = match serde_json::to_value(payload) {
        Ok(value) => value,
        Err(error) => {
            log::error!("[selection] failed to serialize event={event} payload: {error}");
            return;
        }
    };
    events.selection_event(event, value);
}

#[cfg(test)]
pub(crate) fn port_test_publish_lifecycle_event<E: SelectionEvents + ?Sized, T: Serialize>(
    events: &E,
    event: &'static str,
    payload: &T,
) {
    publish_lifecycle_event(events, event, payload);
}

pub(crate) fn publish_session_communication<E: SelectionEvents + ?Sized>(
    events: &E,
    session_id: Uuid,
    communication: Option<&crate::session::session::SessionCommunication>,
) {
    publish_lifecycle_event(
        events,
        "session_communication_changed",
        &serde_json::json!({
            "sessionId": session_id.to_string(),
            "communication": communication,
        }),
    );
}

mod admission;
pub(crate) mod authority;
pub(crate) mod response_close;
mod seal;
#[cfg(test)]
pub(crate) use admission::BlockingSeedTaskError;
pub(crate) use admission::WatchdogKillOutcome;
pub use admission::{CriticalAdmissionKind, CriticalAdmissionOutcome};
pub(crate) mod payload;
mod replacement;
#[cfg(test)]
pub(crate) use replacement::FixtureRootReservation;
pub(crate) use replacement::{EntryReaderDemandReceipt, LifecycleEffectGuard, LifecycleEffectSlot};
#[cfg(test)]
mod replacement_fixture;
pub(crate) use replacement::{
    OwnedReplacementWork, OwnedSourceStop, PreparedOwnedReplacement, ResolvedReplacement,
    SourceExecutorGuard,
};
#[cfg(test)]
pub(crate) use replacement_fixture::{
    await_fixture_native, FixtureContextNotification, NativeAwaitPanicOnce,
    ReplacementFixtureAction, ReplacementFixtureControl, ReplacementFixtureCut,
    ReplacementFixtureOutcome, ReplacementFixtureOwnerObservation, ReplacementFixtureOwnerWeak,
    ReplacementFixtureReceipt,
};
mod envelope;
use admission::COORDINATOR_ADMISSION_CAPACITY;
#[cfg(test)]
use admission::{BlockingSeedWorkTracker, CoordinatorPhase, CriticalAdmissionKey};
#[cfg(test)]
use envelope::{CoordinatorEnvelope, CriticalAdmissionGuard};
use envelope::{CoordinatorInner, CoordinatorJob, FinalizeCreateRequest};
pub(crate) use envelope::{
    DestroyOutcome, DestroyRequest, OwnedReplacementContinuation, ReplacementAdmissionStep,
};
pub use envelope::{DestructionSource, SelectionCoordinator, SelectionRequest};
pub(crate) use replacement::{LifecycleLease, RestartJobRequest, RootJobRequest};

pub(crate) use payload::SelectionCause;
pub use payload::{
    RuntimeSelectionSnapshot, SelectionCoordinatorError, SelectionMode, SelectionSource,
    SessionSelection, TrustedCreateIntent, TrustedResourceIntent, TrustedRestartIntent,
};
#[cfg(test)]
use replacement::OwnedLifecycleEntry;
#[cfg(test)]
use replacement::ReplacementStage;
pub(crate) use response_close::ResponseCloseRegistration;
#[cfg(all(test, windows))]
use response_close::{response_registration_route, response_registration_row};

mod continuation_cleanup;
mod continuation_launch;
mod coordinator_lifecycle;
mod coordinator_requests;
mod tickets;
pub(crate) use tickets::AutoCloseBatchTicket;
pub use tickets::{ContainerLifecycleSender, CreateFinalizationTicket};
mod execute;
mod shutdown_cleanup;

mod worker;

mod transaction;
pub(crate) use transaction::{
    LifecycleAdmission, LifecycleEntryOutcome, LifecycleExecutor, LifecycleFuture,
    SelectionContext, SelectionEvents, SelectionHost, SelectionResourceEffects,
    SelectionTransaction, SelectionWindowEffects,
};
mod coordinator_runtime;
pub use coordinator_runtime::RestoreBarrierGuard;
mod continuation_runtime;

pub(crate) mod task;
mod turn;

#[cfg(test)]
pub(crate) use turn::acquire_selection_read_turn;
#[cfg(test)]
pub(crate) use turn::run_owned_selection_operation_timed_with_tasks;
pub(crate) use turn::IN_SELECTION_WORKER;
pub(crate) use turn::{
    acquire_selection_operation_turn, run_owned_selection_operation_with_tasks,
    run_owned_selection_read_timed_with_tasks,
};
#[cfg(test)]
use turn::{selection_operation_turn, selection_timing_line};

impl<C: SelectionContext> SelectionTransaction<C> {
    pub(crate) fn publish_selection(&self, payload: &SessionSelection) {
        publish_selection(self.host(), payload);
    }

    pub(crate) fn publish_created(&self, info: &SessionInfo) {
        publish_lifecycle_event(self.host(), "session_created", info);
    }

    pub(crate) fn publish_destroyed(&self, session_id: Uuid) {
        publish_lifecycle_event(
            self.host(),
            "session_destroyed",
            &serde_json::json!({ "id": session_id.to_string() }),
        );
    }

    pub(crate) fn publish_view_requested(&self, session_id: Uuid) {
        publish_lifecycle_event(
            self.host(),
            "session_view_requested",
            &serde_json::json!({ "id": session_id.to_string() }),
        );
    }

    pub(crate) fn publish_communication_cleared(&self, session_id: Uuid) {
        publish_lifecycle_event(
            self.host(),
            "session_communication_changed",
            &serde_json::json!({
                "sessionId": session_id.to_string(),
                "communication": null,
            }),
        );
    }
}

#[cfg(test)]
pub(crate) use tests::{port_test_binding, SelectionPortTestExit};

#[cfg(test)]
mod tests;

#[cfg(test)]
impl SelectionCoordinator {
    pub(crate) fn port_test_install_worker(&self, handle: Pin<Box<dyn task::SelectionTask>>) {
        let mut worker = self
            .inner
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(worker.is_none());
        *worker = Some(handle);
    }

    pub(crate) fn port_test_retained_worker_count(&self) -> usize {
        self.inner
            .retained_workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    pub(crate) async fn port_test_close_with_budget(
        &self,
        budget: Duration,
    ) -> SelectionShutdownReport {
        self.close_and_join_with_budget(budget).await
    }

    pub(crate) fn port_test_take_retained_workers(&self) -> Vec<Pin<Box<dyn task::SelectionTask>>> {
        std::mem::take(
            &mut *self
                .inner
                .retained_workers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}
