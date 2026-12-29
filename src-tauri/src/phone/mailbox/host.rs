use crate::api::message_store::PtyInputTargetOwnership;
use crate::app_state::{AppOutbox, MasterToken, RestoreInProgress};
use crate::config::agent_command::AgentSpawnCommand;
use crate::config::coordinator_clocks::CoordinatorClocksState;
use crate::config::sessions_persistence::CreationGateEnforcement;
use crate::config::settings::SettingsState;
use crate::phone::events::{MailboxDeliveryEvents, MailboxRequestEvents, PtyInputEvents};
use crate::phone::mailbox::browser::snapshot::WebBrowserSnapshot;
use crate::phone::mailbox::pty_observation::WakeDeliveryState;
use crate::phone::mailbox::response_observation::{
    ResponseAdmissionState, ResponseCompletionState,
};
use crate::pty::backend::{PtyViewport, ResolvedAgentHostShell};
use crate::pty::inject::host::InjectionHost;
use crate::pty::inject::BoundaryMetadataOutcome;
use crate::pty::manager::PtyManager;
use crate::pty::menu_guard::MenuGuardEvents;
use crate::session::create_contracts::{
    CreateSelectionIntent, OwnedReplacementCreateRequest, OwnedReplacementCreateStep,
    PtyTargetCreateStep,
};
use crate::session::maintenance::PendingSelfClear;
use crate::session::manager::SessionManager;
use crate::session::purge_guard::PurgeGuard;
use crate::session::selection::{
    OwnedReplacementContinuation, SelectionCoordinator, TrustedRestartIntent,
};
use crate::session::session::{SessionCommunication, SessionInfo, SessionRepo};
use crate::session::warnings::SessionWarningEvents;
use crate::shutdown::ShutdownSignal;
use crate::telegram::transfer_contract::{
    BridgeSummary, ConfiguredBotSummary, DetachSpec, TransferOutcome, TransferSpec,
};
use futures::future::BoxFuture;
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;
use uuid::Uuid;

/// Settlement of the native coordinator create ticket used by mailbox tests.
#[cfg(test)]
pub(crate) trait CoordinatorTicket {
    fn succeeded(self);
    fn failed(self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RootWakeOutcome {
    ReusedLive(Uuid),
    Started(Uuid),
}

pub(crate) struct MailboxSessionCreate<'a> {
    pub(crate) session_mgr: &'a Arc<RwLock<SessionManager>>,
    pub(crate) pty_mgr: &'a Arc<Mutex<PtyManager>>,
    pub(crate) shell: String,
    pub(crate) shell_args: Vec<String>,
    pub(crate) cwd: String,
    pub(crate) session_name: Option<String>,
    pub(crate) agent_id: Option<String>,
    pub(crate) agent_label: Option<String>,
    pub(crate) skip_tooling_save: bool,
    pub(crate) git_repos: Vec<SessionRepo>,
    pub(crate) skip_auto_resume: bool,
    pub(crate) resolved_spawn: Option<AgentSpawnCommand>,
    pub(crate) resolved_agent_host_shell: Option<ResolvedAgentHostShell>,
    pub(crate) viewport: Option<PtyViewport>,
    pub(crate) selection_intent: CreateSelectionIntent,
}

/// Native capabilities available to captured mailbox work.
pub(crate) trait MailboxHost:
    WakeDeliveryState
    + ResponseAdmissionState
    + ResponseCompletionState
    + crate::phone::terminal_snapshot::TerminalSnapshotHost
    + crate::phone::terminal_snapshot::task::SnapshotTaskHost
    + InjectionHost
    + PtyInputEvents
    + MailboxDeliveryEvents
    + MailboxRequestEvents
    + MenuGuardEvents
    + SessionWarningEvents
    + Clone
    + Send
    + Sync
    + 'static
{
    #[cfg(test)]
    type CoordinatorTicket: CoordinatorTicket;

    #[cfg(test)]
    fn begin_coordinator_create(&self, cwd: &str) -> Option<Self::CoordinatorTicket>;

    fn master_required(&self) -> &MasterToken;

    fn selection_opt(&self) -> Option<&SelectionCoordinator>;

    fn restore_required(&self) -> &Arc<RestoreInProgress>;

    fn purge_required(&self) -> &Arc<PurgeGuard>;

    fn pending_clear(&self) -> &Arc<PendingSelfClear>;

    fn clocks(&self) -> Option<&CoordinatorClocksState>;

    fn shutdown_opt(&self) -> Option<&ShutdownSignal>;

    fn outbox(&self) -> &AppOutbox;

    fn create_session_inner<'a>(
        &'a self,
        request: MailboxSessionCreate<'a>,
    ) -> impl Future<Output = Result<SessionInfo, String>> + Send + 'a;

    fn create_session_inner_with_pty_target_ownership<'a, 'guard>(
        &'a self,
        request: MailboxSessionCreate<'a>,
        target_ownership: &'a PtyInputTargetOwnership<'guard>,
    ) -> impl Future<Output = Result<PtyTargetCreateStep, String>> + Send + 'a
    where
        'guard: 'a;

    fn create_owned_response_replacement<'a, 'guard>(
        &'a self,
        request: OwnedReplacementCreateRequest,
        continuation: OwnedReplacementContinuation,
        target: &'a PtyInputTargetOwnership<'guard>,
    ) -> impl Future<Output = Result<OwnedReplacementCreateStep, String>> + Send + 'a
    where
        'guard: 'a;

    fn background_destroy_session_inner<'a>(
        &'a self,
        uuid: Uuid,
    ) -> impl Future<Output = Result<(), String>> + Send + 'a;

    #[allow(
        clippy::too_many_arguments,
        reason = "host trait seam mirrors restart's managers, profile, intent and gate"
    )]
    fn restart_session_inner_with_intent<'a>(
        &'a self,
        _session_mgr: &'a Arc<RwLock<SessionManager>>,
        _pty_mgr: &'a Arc<Mutex<PtyManager>>,
        _settings: &'a SettingsState,
        uuid: Uuid,
        agent_id: Option<String>,
        requested_profile: Option<String>,
        skip_auto_resume: Option<bool>,
        activate_after: bool,
        intent: TrustedRestartIntent,
        communication_override: Option<SessionCommunication>,
        enforcement: CreationGateEnforcement,
    ) -> impl Future<Output = Result<SessionInfo, String>> + Send + 'a;

    fn attach_persisted_telegram_if_configured<'a>(
        &'a self,
        session_id: Uuid,
        bot_id: Option<&'a str>,
    ) -> impl Future<Output = ()> + Send + 'a;

    fn stamp_fresh_boundary_to_session<'a>(
        &'a self,
        session_id: Uuid,
    ) -> impl Future<Output = BoundaryMetadataOutcome> + Send + 'a;

    fn note_post_boundary_content_to_session<'a>(
        &'a self,
        session_id: Uuid,
    ) -> impl Future<Output = BoundaryMetadataOutcome> + Send + 'a;

    fn ensure_root_agent_session_for_wake<'a>(
        &'a self,
    ) -> impl Future<Output = Result<RootWakeOutcome, String>> + Send + 'a;

    fn spawn_background(&self, future: BoxFuture<'static, ()>);
}

/// Question board effects used by mailbox policy.
pub(crate) trait QuestionHost: MailboxHost {
    fn question_store(&self) -> Result<Arc<crate::question_board::store::QuestionStore>, String>;
    fn question_board_changed(&self, open_count: u64);
}

/// Telegram transfer and detach effects used by mailbox policy.
pub(crate) trait TelegramTransferHost: MailboxHost {
    fn list_telegram_bridges<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<BridgeSummary>, String>> + Send + 'a;
    fn configured_telegram_bots<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<ConfiguredBotSummary>, String>> + Send + 'a;
    fn execute_telegram_transfer<'a>(
        &'a self,
        spec: TransferSpec,
    ) -> impl Future<Output = Result<TransferOutcome, String>> + Send + 'a;
    fn execute_telegram_detach<'a>(
        &'a self,
        spec: DetachSpec,
    ) -> impl Future<Output = Result<TransferOutcome, String>> + Send + 'a;
}

/// Synchronous browser effects used by mailbox policy.
pub(crate) trait BrowserHost: MailboxHost + QuestionHost + TelegramTransferHost {
    fn agent_navigate(&self, url: &str) -> Result<WebBrowserSnapshot, String>;
    fn reload(&self) -> Result<WebBrowserSnapshot, String>;
    fn snapshot(&self) -> WebBrowserSnapshot;
}

#[cfg(test)]
mod tests;
