use crate::pty::backend_kind::SessionBackendKind;
use crate::session::selection::payload::{
    DormantRuntimeWitness, LiveRuntimeWitness, SessionSelection,
};
use crate::session::session::{Session, SessionInfo};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;
use uuid::Uuid;

/// Verified host directory and exact launch profiles; IO stays with admission.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PromptKey {
    pub canonical_cwd: String,
    pub agent_id: String,
    pub requested_profile: Option<String>,
    pub effective_profile: String,
}

impl PromptKey {
    pub(super) fn matches(&self, row: &Session) -> bool {
        row.agent_id.as_ref() == Some(&self.agent_id)
            && row.requested_profile == self.requested_profile
            && row.effective_profile.as_ref() == Some(&self.effective_profile)
            && row.backend_kind == SessionBackendKind::LocalProcess
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RetainedPrompt {
    pub last_prompt: Option<String>,
    pub blocked: bool,
}

pub(super) struct PendingPrompt {
    pub(super) key: PromptKey,
    pub(super) continuation: bool,
    pub(super) fresh: bool,
    pub(super) allow_retained_lookup: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PendingCreateBinding {
    pub(super) session_id: Uuid,
    pub(super) nonce: Uuid,
}

/// Hears every message that reaches an agent session, with the session folder.
/// Called with no session lock held; it must not block.
pub(crate) trait TurnObserver: Send + Sync {
    fn turn_armed(&self, id: Uuid, cwd: &str);
}

#[derive(Clone)]
pub struct SessionManager {
    pub(super) activity: Arc<crate::config::activity_log::ActivityCoalescer>,
    pub(super) response_close: crate::pty::response_close::ResponseCloseState,
    pub(super) state: Arc<RwLock<SessionManagerState>>,
    pub(crate) prompt_initialization: Arc<tokio::sync::OnceCell<()>>,
    /// Bound once with `bind_turn_observer`; every clone shares it.
    pub(super) turn_observer: Arc<OnceLock<Arc<dyn TurnObserver>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UniqueLiveTokenError {
    NotFound,
    Ambiguous,
}

#[derive(Debug, Clone)]
pub(crate) struct CodingAgentBinding {
    pub id: String,
    pub seed: Option<serde_json::Value>,
    pub origin: Option<serde_json::Value>,
}

pub(super) struct SessionManagerState {
    pub(super) retained_prompts: HashMap<PromptKey, RetainedPrompt>,
    pub(super) prompt_keys: HashMap<Uuid, PromptKey>,
    pub(super) pending_prompts: HashMap<Uuid, PendingPrompt>,
    pub(super) prompt_seed_blocked: HashSet<Uuid>,
    pub(super) prompts_writable: bool,
    pub(super) prompts_reusable: bool,
    pub(super) coding_agent_bindings: HashMap<Uuid, String>,
    pub(super) binding_seeds: HashMap<String, serde_json::Value>,
    pub(super) binding_origins: HashMap<String, serde_json::Value>,
    pub(super) failed_binding_recipes: HashMap<String, serde_json::Value>,
    pub(super) carrier_versions: HashMap<Uuid, u64>,
    pub(super) raise_nonces: HashMap<Uuid, Uuid>,
    pub(super) sessions: HashMap<Uuid, Session>,
    pub(super) order: Vec<Uuid>,
    pub(super) pending_create: HashMap<Uuid, Uuid>,
    pub(super) next_number: u32,
    pub(super) epoch: Uuid,
    pub(super) revision: u64,
    pub(super) selection: SessionSelection,
}

#[derive(Debug, Clone)]
pub(crate) struct ManagerAggregateSnapshot {
    pub coding_agent_bindings: HashMap<Uuid, String>,
    pub binding_seeds: HashMap<String, serde_json::Value>,
    pub binding_origins: HashMap<String, serde_json::Value>,
    pub failed_binding_recipes: HashMap<String, serde_json::Value>,
    pub sessions: Vec<Session>,
    pub order: Vec<Uuid>,
    pub pending_ids: HashSet<Uuid>,
    pub selection: SessionSelection,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CommitDecision {
    Keep,
    Clear,
    Live(LiveRuntimeWitness),
    Dormant(DormantRuntimeWitness),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum FinalizeMutation {
    Live(PendingCreateBinding, LiveRuntimeWitness),
    Dormant(PendingCreateBinding, DormantRuntimeWitness, i32),
}

#[derive(Debug, Default)]
pub(crate) struct LifecycleMutations {
    pub(super) removals: Vec<Uuid>,
    pub(super) mark_exited: Vec<(Uuid, i32)>,
    pub(super) detached_intent: Vec<(Uuid, bool)>,
    pub(super) finalizations: Vec<FinalizeMutation>,
    pub(super) prompt_transfers: Vec<(Uuid, PendingCreateBinding)>,
}

#[derive(Debug, Default)]
pub(crate) struct CommitResult {
    pub removed_rows: Vec<SessionInfo>,
    pub missing_ids: Vec<Uuid>,
    pub changed_rows: Vec<SessionInfo>,
    pub finalized_rows: Vec<SessionInfo>,
    pub cleared_raise_hand_ids: Vec<Uuid>,
    pub selection: Option<SessionSelection>,
    /// #1149 - activity records built under the write guard and appended by
    /// `SelectionCoordinator::commit` once the guard is gone. Carried out rather
    /// than appended in place because the guard is a local of
    /// `commit_selection_transition` and no append may hold it.
    pub activity: Vec<crate::config::activity_log::ActivityRecord>,
}
