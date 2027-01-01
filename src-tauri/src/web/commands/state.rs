//! `WsState`, the shared state that every web command handler receives.

use std::sync::{Arc, Mutex};

use super::operations::WebOperations;
use crate::config::settings::SettingsState;
use crate::pty::manager::PtyManager;
use crate::session::manager::SessionManager;
use crate::web::broadcast::WsBroadcaster;
use crate::web::event_broadcast::DesktopBroadcastEvents;

/// Shared state passed to the WS command dispatcher.
#[derive(Clone)]
pub struct WsState {
    pub session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    pub pty_mgr: Arc<Mutex<PtyManager>>,
    pub settings: SettingsState,
    pub broadcaster: WsBroadcaster,
    pub(crate) operations: Arc<dyn WebOperations>,
    pub(crate) desktop_events: Arc<dyn DesktopBroadcastEvents>,
}
