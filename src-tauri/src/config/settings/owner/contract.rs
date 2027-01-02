//! Pure availability, error, capture-policy and counter contracts for the settings owner.
//! Includes error formatting and counters; excludes locks and filesystem IO.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::save_error::{
    io_error_kind_as_str, json_error_category_as_str, SettingsSaveCause, SettingsSaveError,
};
use std::sync::atomic::AtomicU64;

/// Lifecycle availability of a settings owner. Owner metadata, changed only under
/// its control mutex. `Invalid` is sticky: it denies current reads, mutation and
/// authorization, and leaves only diagnostics and a validated close or restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAvailability {
    Starting,
    Ready,
    Invalid,
    Draining,
    Closed,
}

/// Errors of the owner contract. Messages carry stages and reason codes only,
/// never payloads, tokens or paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsOwnerError {
    /// The owner is not `Ready`, or admission is sealed.
    Unavailable(SettingsAvailability),
    /// A try-acquisition found the state lock held.
    Busy,
    /// Managed operations are not enabled on this owner (`StagedCompatibility`).
    OperationsNotEnabled,
    /// The lifecycle lock is held by another owner past the wait deadline.
    LifecycleTimedOut,
    /// The lifecycle lock or its directory identity could not be established.
    /// Never evidence that the authority is free.
    Lifecycle(String),
    /// The transactional lock could not be taken for an operation.
    TransactionLock(String),
    /// A source could not be captured; IO, identity or malformation, never absence.
    Capture(String),
    /// The captured sources do not compose under the requested policy.
    Compose(String),
    /// The blocking worker could not be joined.
    Worker(String),
}

impl std::fmt::Display for SettingsOwnerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(availability) => {
                write!(formatter, "settings owner unavailable ({availability:?})")
            }
            Self::Busy => formatter.write_str("settings owner state lock is busy"),
            Self::OperationsNotEnabled => {
                formatter.write_str("settings owner managed operations are not enabled")
            }
            Self::LifecycleTimedOut => {
                formatter.write_str("settings owner lifecycle lock is held by another owner")
            }
            Self::Lifecycle(reason) => write!(formatter, "settings owner lifecycle: {reason}"),
            Self::TransactionLock(reason) => {
                write!(formatter, "settings owner transaction lock: {reason}")
            }
            Self::Capture(reason) => write!(formatter, "settings owner capture: {reason}"),
            Self::Compose(reason) => write!(formatter, "settings owner composition: {reason}"),
            Self::Worker(reason) => write!(formatter, "settings owner worker: {reason}"),
        }
    }
}

impl std::error::Error for SettingsOwnerError {}

/// Stage and reason code of a settings save error, without its paths.
pub(crate) fn owner_save_error_text(error: &SettingsSaveError) -> String {
    let reason = match &error.cause {
        SettingsSaveCause::Io(source) => io_error_kind_as_str(source.kind()),
        SettingsSaveCause::Json(source) => json_error_category_as_str(source.classify()),
        SettingsSaveCause::Semantic(reason) => reason.as_str(),
    };
    format!("{error} ({:?}: {reason})", error.stage)
}

/// Composition policy. Startup keeps overlay and agents rejections as metadata;
/// recovery requires every affected source to be valid. Both keep legitimate
/// absence and neither turns IO or a base decode failure into defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePolicy {
    Startup,
    Recovery,
}

/// Counters for tests and DEBUG diagnostics; no payloads.
#[derive(Debug, Default)]
pub(crate) struct SettingsOwnerCounters {
    pub(crate) transaction_lock_attempts: AtomicU64,
    pub(crate) captures: AtomicU64,
    pub(crate) source_reads: AtomicU64,
    pub(crate) operations: AtomicU64,
}
