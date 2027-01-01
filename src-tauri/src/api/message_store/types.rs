//! Requests, results and errors for `MessageStore`: `EnqueueRequest`, `EnqueueResult`,
//! `LeasedMessage`, `PtyInputEnqueueRequest`, `HostPtyInputRejectionRequest`,
//! `PtyInputEnqueueResult`, `ClaimedPtyInputOperation` and `DuePtyInputCandidate`.
//! Data, plus the closed vocabulary that an error may write to the log; the store logic
//! lives in the sibling modules.

use thiserror::Error;

/// A cause that is a fixed text of this program, so it is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticErrorCause(&'static str);

impl StaticErrorCause {
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl From<&'static str> for StaticErrorCause {
    fn from(cause: &'static str) -> Self {
        Self(cause)
    }
}

impl std::fmt::Display for StaticErrorCause {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for StaticErrorCause {}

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
    UnsafePath(#[source] StaticErrorCause),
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

    /// The kind of the error and a detail, both fixed texts. The text of the inner error
    /// never leaves: it can hold paths, SQL values or message content.
    pub(super) fn safe_diagnostic(&self) -> (&'static str, &'static str) {
        match self {
            Self::MissingConfigDir => ("missing_config_dir", "none"),
            Self::BodyTooLarge => ("body_too_large", "none"),
            Self::Sqlite(error) => ("sqlite", sqlite_error_label(error)),
            Self::Io(error) => ("io", io_error_kind_label(error.kind())),
            Self::BlockingTask(_) => ("blocking_task", "join_failed"),
            Self::IdempotencyConflict => ("idempotency_conflict", "none"),
            Self::CapacityExceeded => ("capacity_exceeded", "none"),
            Self::OperationNotFound => ("operation_not_found", "none"),
            Self::InvalidTransition => ("invalid_transition", "none"),
            Self::ActuationCommitAmbiguous => ("actuation_commit_ambiguous", "none"),
            Self::StoreCorrupt(source) => ("store_corrupt", corrupt_source_label(source.as_ref())),
            Self::UnsafePath(cause) => ("unsafe_path", cause.as_str()),
        }
    }

    pub(super) fn log_safe_diagnostic(&self, stage: &'static str, code: &'static str) {
        let (kind, detail) = self.safe_diagnostic();
        log::warn!("[message-store] stage={stage} code={code} kind={kind} detail={detail}");
    }
}

fn io_error_kind_label(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind as K;
    match kind {
        K::NotFound => "not_found",
        K::PermissionDenied => "permission_denied",
        K::AlreadyExists => "already_exists",
        K::WouldBlock => "would_block",
        K::NotADirectory => "not_a_directory",
        K::IsADirectory => "is_a_directory",
        K::DirectoryNotEmpty => "directory_not_empty",
        K::ReadOnlyFilesystem => "read_only_filesystem",
        K::InvalidInput => "invalid_input",
        K::InvalidData => "invalid_data",
        K::TimedOut => "timed_out",
        K::StorageFull => "storage_full",
        K::ResourceBusy => "resource_busy",
        K::Interrupted => "interrupted",
        K::Unsupported => "unsupported",
        K::UnexpectedEof => "unexpected_eof",
        _ => "other",
    }
}

fn sqlite_error_label(error: &rusqlite::Error) -> &'static str {
    use rusqlite::ErrorCode as C;
    match error.sqlite_error_code() {
        Some(C::DatabaseBusy) => "database_busy",
        Some(C::DatabaseLocked) => "database_locked",
        Some(C::DiskFull) => "disk_full",
        Some(C::DatabaseCorrupt) => "database_corrupt",
        Some(C::NotADatabase) => "not_a_database",
        _ => match error {
            rusqlite::Error::FromSqlConversionFailure(..) => "from_sql_conversion",
            rusqlite::Error::InvalidQuery => "invalid_query",
            _ => "sqlite_other",
        },
    }
}

fn corrupt_source_label(source: &(dyn std::error::Error + Send + Sync + 'static)) -> &'static str {
    if let Some(error) = source.downcast_ref::<rusqlite::Error>() {
        sqlite_error_label(error)
    } else if source.is::<std::str::Utf8Error>() {
        "invalid_utf8"
    } else if source.is::<std::num::TryFromIntError>() {
        "int_out_of_range"
    } else {
        "corrupt"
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
