//! Durable DB-backed send queue for the control-plane API.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use crate::pty::manager::{ResponseCloseState, WorkDeliveryReservation};

mod delivery;
mod lifecycle;
mod locks;
mod migration;
mod pty_actuation;
mod pty_enqueue;
mod pty_offloaded;
mod pty_recovery;
mod rows;
mod types;

pub(crate) use locks::PtyInputTargetOwnership;
#[cfg(test)]
use locks::{sqlite_sidecar_paths, try_stripe_lock_at, verify_existing_sqlite_files};
pub use locks::{
    PtyInputActiveGuard, PtyInputActiveOperations, PtyInputStripeGuard, PtyInputTargetGate,
    PtyInputTargetGateState, PtyInputTargetGuard, PtyInputTargetLocks,
    PTY_INPUT_OPERATION_LOCK_STRIPES, PTY_INPUT_TARGET_LOCK_STRIPES,
};
pub(crate) use types::DuePtyInputCandidate;
pub use types::{
    ClaimedPtyInputOperation, EnqueueRequest, EnqueueResult, HostPtyInputRejectionRequest,
    LeasedMessage, MessageStoreError, PtyInputEnqueueRequest, PtyInputEnqueueResult,
    StaticErrorCause,
};

pub const DB_FILENAME: &str = crate::config::instance_artifacts::MESSAGE_BUS_DB_FILENAME;
pub const INLINE_BODY_MAX_BYTES: usize = 256 * 1024;
pub const DEFAULT_CONTENT_TYPE: &str = "text/markdown";
pub const STATUS_QUEUED: &str = "queued";
pub const STATUS_DELIVERING: &str = "delivering";
pub const STATUS_RETRY: &str = "retry";
pub const STATUS_DELIVERED: &str = "delivered";
pub const STATUS_POISONED: &str = "poisoned";

pub const PTY_STATUS_QUEUED: &str = "queued";
pub const PTY_STATUS_PREPARING: &str = "preparing";
pub const PTY_STATUS_RETRY: &str = "retry";
pub const PTY_STATUS_ACTUATING: &str = "actuating";
pub const PTY_STATUS_INJECTED: &str = "injected";
pub const PTY_STATUS_REJECTED: &str = "rejected";
pub const PTY_STATUS_INDETERMINATE: &str = "indeterminate";
pub const PTY_INPUT_MAX_NONTERMINAL_PER_SENDER: i64 = 16;
pub const PTY_INPUT_MAX_NONTERMINAL_GLOBAL: i64 = 512;
pub const PTY_INPUT_MAX_NONTERMINAL_BYTES: i64 = 16 * 1024 * 1024;

#[derive(Clone)]
pub struct MessageStoreState {
    pub store: Result<Arc<MessageStore>, String>,
    pub active_operations: Arc<PtyInputActiveOperations>,
    pub target_locks: Arc<PtyInputTargetLocks>,
    pub target_gate: Result<Arc<PtyInputTargetGate>, String>,
}

impl MessageStoreState {
    pub fn initialize() -> Self {
        let target_gate = PtyInputTargetGateState::at_config_dir().gate;
        let store = MessageStore::at_config_dir()
            .map(Arc::new)
            .map_err(|error| {
                error.log_safe_diagnostic("message_store_init", "store_unavailable");
                "store_unavailable".to_string()
            });
        let target_locks = locks::target_locks_for_gate(&target_gate);
        Self {
            store,
            active_operations: Arc::new(PtyInputActiveOperations::default()),
            target_locks,
            target_gate,
        }
    }

    pub fn ready(store: Arc<MessageStore>) -> Self {
        let lock_root = store
            .path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| MessageStoreError::UnsafePath("the store path has no parent".into()))
            .and_then(PtyInputTargetGate::new)
            .map(Arc::new)
            .map_err(|error| {
                error.log_safe_diagnostic("target_gate_ready", "target_gate_unavailable");
                "target_gate_unavailable".to_string()
            });
        Self::with_store_and_target_gate(Ok(store), lock_root)
    }

    pub fn with_store_and_target_gate(
        store: Result<Arc<MessageStore>, String>,
        target_gate: Result<Arc<PtyInputTargetGate>, String>,
    ) -> Self {
        let target_locks = locks::target_locks_for_gate(&target_gate);
        Self {
            store,
            active_operations: Arc::new(PtyInputActiveOperations::default()),
            target_locks,
            target_gate,
        }
    }

    pub fn target_gate_state(&self) -> PtyInputTargetGateState {
        PtyInputTargetGateState {
            gate: self.target_gate.clone(),
        }
    }
}

pub struct PreparationHeartbeatGuard {
    cancellation: tokio_util::sync::CancellationToken,
    failed: Arc<std::sync::atomic::AtomicBool>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl PreparationHeartbeatGuard {
    pub fn start(
        store: Arc<MessageStore>,
        injection_id: String,
        lease_owner: String,
        expires_at: DateTime<Utc>,
    ) -> Self {
        Self::start_with_interval(
            store,
            injection_id,
            lease_owner,
            expires_at,
            Duration::from_secs(30),
        )
    }

    fn start_with_interval(
        store: Arc<MessageStore>,
        injection_id: String,
        lease_owner: String,
        expires_at: DateTime<Utc>,
        heartbeat_interval: Duration,
    ) -> Self {
        let cancellation = tokio_util::sync::CancellationToken::new();
        let task_cancellation = cancellation.clone();
        let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let task_failed = Arc::clone(&failed);
        let task = tokio::spawn(async move {
            let mut interval = tokio::time::interval(heartbeat_interval);
            interval.tick().await;
            let until_expiry = expires_at
                .signed_duration_since(Utc::now())
                .to_std()
                .unwrap_or(Duration::ZERO);
            let expiry = tokio::time::sleep(until_expiry);
            tokio::pin!(expiry);
            loop {
                tokio::select! {
                    biased;
                    () = task_cancellation.cancelled() => break,
                    () = &mut expiry => {
                        task_failed.store(true, std::sync::atomic::Ordering::SeqCst);
                        break;
                    }
                    _ = interval.tick() => {
                        let renewal = store
                            .renew_pty_input_lease_offloaded(
                                injection_id.clone(),
                                lease_owner.clone(),
                                Utc::now(),
                            )
                            .await;
                        if !matches!(renewal, Ok(true)) {
                            task_failed.store(true, std::sync::atomic::Ordering::SeqCst);
                            break;
                        }
                    }
                }
            }
        });
        Self {
            cancellation,
            failed,
            task: Some(task),
        }
    }

    pub fn failed(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub async fn finish(&mut self) -> bool {
        self.cancellation.cancel();
        if let Some(task) = self.task.take() {
            if task.await.is_err() {
                self.failed.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        !self.failed()
    }
}

impl Drop for PreparationHeartbeatGuard {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub fn retry_backoff_seconds(attempt: i64) -> i64 {
    let exponent = attempt.saturating_sub(1).min(5) as u32;
    5_i64.saturating_mul(2_i64.saturating_pow(exponent))
}

#[derive(Clone)]
pub struct MessageStore {
    path: PathBuf,
    conn: Arc<Mutex<rusqlite::Connection>>,
    maintenance_cursors: Arc<Mutex<PtyInputMaintenanceCursors>>,
    response_close: Arc<std::sync::OnceLock<ResponseCloseState>>,
    stripe_lock_warn_throttle: Arc<locks::StripeLockWarnThrottle>,
    #[cfg(test)]
    test_faults: Arc<Mutex<PtyInputStoreTestFaults>>,
}

/// Opaque delivery ownership; callers cannot reach the tracker through it.
pub(crate) struct MessageDeliveryReservation {
    _inner: Option<WorkDeliveryReservation>,
}

pub(crate) const RESPONSE_CLOSING_DEFERRED: &str = "response_close_deferred";

pub(crate) fn is_response_closing_deferred(error: &str) -> bool {
    matches!(
        error,
        RESPONSE_CLOSING_DEFERRED
            | "PTY error: response_close_deferred"
            | "PTY write failed: PTY error: response_close_deferred"
    )
}

/// A failed or interrupted terminal persistence must not prove settlement.
struct ResponseTerminalPersistence<'a> {
    state: Option<&'a ResponseCloseState>,
    completed: bool,
}

impl Drop for ResponseTerminalPersistence<'_> {
    fn drop(&mut self) {
        if !self.completed {
            if let Some(state) = self.state {
                state.fail_closed();
            }
        }
    }
}

fn response_work_key(plane: &str, sender: &str, op: &str) -> String {
    format!("{}:{}:{}:{}", plane, sender.len(), sender, op)
}

#[derive(Default)]
struct PtyInputMaintenanceCursors {
    runtime_recovery: Option<(String, String)>,
    admission_expiry: Option<(String, String)>,
    compact_before: Option<(String, String)>,
    compact_maintenance: Option<(String, String)>,
    due_container: Option<(String, String, String)>,
}

#[cfg(test)]
#[derive(Default)]
struct PtyInputStoreTestFaults {
    actuation_commit_ambiguous: bool,
}

impl std::fmt::Debug for PtyInputEnqueueRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PtyInputEnqueueRequest")
            .field("injection_id", &self.injection_id)
            .field("sender_fqn", &self.sender_fqn)
            .field("target_fqn", &self.target_fqn)
            .field("op_id", &self.op_id)
            .field("payload_bytes", &self.payload.len())
            .field("payload_sha256", &sha256_hex(&self.payload))
            .field("source_plane", &self.source_plane)
            .finish()
    }
}

#[allow(
    clippy::unwrap_used,
    reason = "each nibble is below 16, which `from_digit` accepts for radix 16"
)]
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap());
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap());
    }
    out
}

#[cfg(test)]
mod tests;
