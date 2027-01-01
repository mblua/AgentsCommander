//! What desktop startup setup asks of the crate-root composition layer.
//! Traits only, Tauri-free; `lib.rs` implements them for the live Tauri app.

use std::sync::Arc;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::config::injected_messages::MessageWarnings;
use crate::history_runtime::{HistoryIngress, HistoryScopeState};
use crate::pty::remote_watcher::{RemoteSweeperSeams, RemoteTransition};

#[cfg(unix)]
pub(crate) trait SignalExitHost: Send + 'static {
    fn exit_closing_detached(self);
}

pub(crate) trait SetupHost {
    #[cfg(unix)]
    type SignalExit: SignalExitHost;

    fn remote_sweeper_seams(&self) -> RemoteSweeperSeams;
    fn start_remote_alerts(
        &self,
        transitions: mpsc::Receiver<RemoteTransition>,
        shutdown: CancellationToken,
        messages: Arc<MessageWarnings>,
    );
    fn start_context_history_runtime(
        &self,
        scopes: Arc<HistoryScopeState>,
        shutdown: CancellationToken,
    ) -> HistoryIngress;
    fn register_context_history_state(
        &self,
        ingress: HistoryIngress,
        scopes: Arc<HistoryScopeState>,
    ) -> Result<(), String>;
    #[cfg(unix)]
    fn signal_exit_host(&self) -> Self::SignalExit;
}
