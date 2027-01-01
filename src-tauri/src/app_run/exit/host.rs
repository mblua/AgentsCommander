//! What the exit path asks of the app shell: `ExitEvents` and `ExitHost`.
//! Traits only; `lib.rs` implements them for the Tauri handle and tests for fakes.

use std::future::Future;
use std::sync::{Arc, Mutex};

use crate::pty::manager::PtyManager;
use crate::session::context_alerts::ContextAlertMonitor;

pub(crate) trait ExitEvents {
    fn terminal_attached(&self, session_id: String);
}

pub(crate) trait ExitHost: ExitEvents + Clone {
    fn quit_window_gone(&self, label: &str);
    fn optional_pty(&self) -> Option<Arc<Mutex<PtyManager>>>;
    fn required_pty(&self) -> Arc<Mutex<PtyManager>>;
    fn context_alert_monitor(&self) -> Option<Arc<ContextAlertMonitor>>;
    fn destroy_main_dependents(&self);
    fn overlay_destroyed(&self, label: String);
    fn spawn_background<F: Future<Output = ()> + Send + 'static>(&self, future: F);
    fn block_on<F: Future>(&self, future: F) -> F::Output;
}
