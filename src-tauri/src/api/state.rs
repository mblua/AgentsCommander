//! State that the router injects into every handler, and the window screenshot limiter it holds.
//! Handlers and `identity` take it from here, not from `api`, which builds the router on them.

use std::sync::{Arc, Mutex};

use crate::app_state::RestoreInProgress;
use crate::config::settings::SettingsState;
use crate::pty::manager::PtyManager;
use crate::pty::terminal_snapshot::TerminalSnapshotState;
use crate::session::manager::SessionManager;
use crate::session::purge_guard::PurgeGuard;
use crate::session::warnings::SessionWarningEvents;

use super::actuation::ApiSendSettings;

// The limiter also builds for cross-platform unit tests in api/tests.rs.
// Route-level queue tests remain Windows-only.
#[cfg(any(target_os = "windows", test))]
pub(crate) const WINDOW_SCREENSHOT_MAX_ACTIVE: usize = 1;
#[cfg(any(target_os = "windows", test))]
pub(crate) const WINDOW_SCREENSHOT_MAX_QUEUED: usize = 2;
#[cfg(any(target_os = "windows", test))]
pub(crate) const WINDOW_SCREENSHOT_MAX_ADMITTED: usize =
    WINDOW_SCREENSHOT_MAX_ACTIVE + WINDOW_SCREENSHOT_MAX_QUEUED;

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy)]
pub(crate) enum WindowScreenshotAdmissionError {
    CaptureBusy,
}

/// Process-local admission and active-slot limiter for native window
/// screenshots. Two permits gate every request:
///
/// - `admission` (capacity `WINDOW_SCREENSHOT_MAX_ADMITTED`) bounds the
///   requests that are queued or running at once. `try_admit` acquires it
///   synchronously and returns `CaptureBusy` when full, so the handler refuses
///   with 429 before any native work starts.
/// - `active` (capacity `WINDOW_SCREENSHOT_MAX_ACTIVE`) bounds the single
///   native capture worker. `acquire_active` awaits a free slot, so admitted
///   requests queue here instead of launching concurrent captures.
///
/// Permit ownership protocol: the handler holds the admission permit while it
/// awaits the active slot, then moves both permits into a
/// `WindowScreenshotLease` and into the worker. A request future dropped
/// while waiting drops its admission permit and frees that slot; a dropped
/// request whose worker already started keeps the lease until the native work
/// ends, so detached workers cannot exceed the one-active, three-admitted
/// bound. Covered by
/// `window_screenshot_limiter_queue_is_bounded_and_waiter_drop_releases_admission`
/// and the route-level queue tests in `pty/terminal_snapshot/tests/acceptance.rs`.
#[cfg(any(target_os = "windows", test))]
pub(crate) struct WindowScreenshotLimiter {
    admission: std::sync::Arc<tokio::sync::Semaphore>,
    active: std::sync::Arc<tokio::sync::Semaphore>,
}

#[cfg(any(target_os = "windows", test))]
pub(crate) use crate::screenshot::window_budget::WindowScreenshotLease;

#[cfg(any(target_os = "windows", test))]
impl WindowScreenshotLimiter {
    pub(crate) fn new() -> Self {
        Self {
            admission: std::sync::Arc::new(tokio::sync::Semaphore::new(
                WINDOW_SCREENSHOT_MAX_ADMITTED,
            )),
            active: std::sync::Arc::new(tokio::sync::Semaphore::new(WINDOW_SCREENSHOT_MAX_ACTIVE)),
        }
    }

    pub(crate) fn try_admit(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, WindowScreenshotAdmissionError> {
        self.admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| WindowScreenshotAdmissionError::CaptureBusy)
    }

    pub(crate) async fn acquire_active(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, WindowScreenshotAdmissionError> {
        self.active
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| WindowScreenshotAdmissionError::CaptureBusy)
    }
}

pub(crate) trait ApiRequestResources:
    ApiSendSettings + SessionWarningEvents + Send + Sync
{
    fn required_settings(&self) -> SettingsState;
    fn try_settings(&self) -> Option<SettingsState>;
    fn snapshot_state(&self) -> Option<Arc<TerminalSnapshotState>>;
    fn restore_flag(&self) -> Option<Arc<RestoreInProgress>>;
    fn purge_guard(&self) -> Option<Arc<PurgeGuard>>;
}

/// Shared state injected into every handler.
#[derive(Clone)]
pub struct ApiState {
    #[allow(
        private_interfaces,
        reason = "pub field of pub ApiState holds the crate-private WindowScreenshotLimiter"
    )]
    #[cfg(any(target_os = "windows", test))]
    pub window_screenshot_limiter: std::sync::Arc<WindowScreenshotLimiter>,
    /// Read-through client-token registry (mtime-gated).
    pub store: Arc<super::auth::ApiClientStore>,
    /// Durable inline send queue and idempotency store.
    pub message_store: Arc<super::message_store::MessageStore>,
    /// Per-source failed-auth lockout.
    pub lockout: Arc<super::auth::FailedAuthLockout>,
    /// Lazy access to the live daemon owners used by request handlers.
    pub(crate) resources: Arc<dyn ApiRequestResources>,
    /// Live sessions, used by the container session transport.
    pub session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    /// PTY facade, used to reach the container transport backend.
    pub pty_mgr: Arc<Mutex<PtyManager>>,
}
