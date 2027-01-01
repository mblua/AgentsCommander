//! Requests, results and errors for `MessageStore`: `EnqueueRequest`, `EnqueueResult`,
//! `LeasedMessage`, `PtyInputEnqueueRequest`, `HostPtyInputRejectionRequest`,
//! `PtyInputEnqueueResult`, `ClaimedPtyInputOperation` and `DuePtyInputCandidate`.
//! Data only; the store logic lives in the sibling modules.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MessageStoreError {
    #[error("config_dir is unavailable")]
    MissingConfigDir,
    #[error("message body exceeds 256 KiB")]
    BodyTooLarge,
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("blocking task failed: {0}")]
    BlockingTask(String),
    #[error("idempotency_conflict")]
    IdempotencyConflict,
    #[error("capacity_exceeded")]
    CapacityExceeded,
    #[error("operation_not_found")]
    OperationNotFound,
    #[error("invalid_state_transition")]
    InvalidTransition,
    #[error("actuation_commit_ambiguous")]
    ActuationCommitAmbiguous,
    #[error("store_corrupt")]
    StoreCorrupt(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("unsafe_store_path")]
    UnsafePath(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl MessageStoreError {
    /// `cause` stays in the source of the error. It must not quote a stored message.
    pub(super) fn corrupt(cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::StoreCorrupt(cause.into())
    }

    /// For `map_err`: says which field did not pass its check, without its value.
    pub(super) fn invalid_field(
        field: &'static str,
    ) -> impl FnOnce(crate::phone::types::PtyInputReasonCode) -> Self {
        move |code| {
            let code = crate::phone::types::pty_input_reason_code_name(code);
            Self::corrupt(format!("{field}: {code}"))
        }
    }
}

/// A poisoned lock is reported as `store_corrupt`. The guard cannot leave the function, so
/// only the text of the cause is kept.
impl<Guard> From<std::sync::PoisonError<Guard>> for MessageStoreError {
    fn from(error: std::sync::PoisonError<Guard>) -> Self {
        Self::corrupt(error.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct EnqueueRequest {
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub content_type: String,
    pub body: String,
    pub source_plane: String,
    pub source_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnqueueResult {
    pub message_id: String,
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub status: String,
    pub duplicate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeasedMessage {
    pub message_id: String,
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub content_type: String,
    pub body: String,
    pub attempt: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DuePtyInputCandidate {
    pub injection_id: String,
    pub target_fqn: String,
}

pub struct PtyInputEnqueueRequest {
    pub injection_id: String,
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub nonce_sha256: String,
    pub request_fingerprint: String,
    pub confirmation_tag: Option<String>,
    pub requested_agent_id: Option<String>,
    pub payload: Vec<u8>,
    pub source_plane: crate::phone::types::PtyInputSourcePlane,
    pub sender_incarnation_fingerprint: String,
    pub sender_identity_fingerprint: String,
    pub target_identity_fingerprint: String,
    pub authority_session_id: String,
    pub authority_client_id: Option<String>,
    pub authority_client_generation: Option<String>,
    pub issued_at: String,
    pub expires_at: String,
}

pub struct HostPtyInputRejectionRequest {
    pub injection_id: String,
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub nonce_sha256: String,
    pub request_fingerprint: String,
    pub confirmation_tag: String,
    pub sender_incarnation_fingerprint: String,
    pub payload_sha256: String,
    pub payload_bytes: u64,
    pub issued_at: String,
    pub expires_at: String,
    pub reason: crate::phone::types::PtyInputReasonCode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtyInputEnqueueResult {
    pub result: crate::phone::types::PtyInputResult,
    pub duplicate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedPtyInputOperation {
    pub injection_id: String,
    pub sender_fqn: String,
    pub target_fqn: String,
    pub op_id: String,
    pub source_plane: crate::phone::types::PtyInputSourcePlane,
    pub lease_owner: String,
    pub attempt: i64,
    pub authority_session_id: String,
    pub authority_client_id: Option<String>,
    pub authority_client_generation: Option<String>,
    pub sender_identity_fingerprint: String,
    pub target_identity_fingerprint: String,
    pub requested_agent_id: Option<String>,
    pub expires_at: String,
}
