use crate::logging::payload_worker::PayloadWorkerGuard;

/// Structural marker returned after a terminal-payload panic. The original
/// panic object is dropped while hook suppression is still active and never
/// crosses a snapshot task boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PayloadPanic;

/// Catch a panic in a terminal-payload worker without allowing the default
/// panic hook to print attacker-controlled parser or renderer data. Unrelated
/// panics continue through the process hook unchanged.
pub(crate) fn catch_payload_unwind<F, T>(operation: F) -> Result<T, PayloadPanic>
where
    F: FnOnce() -> T,
{
    let _guard = PayloadWorkerGuard::enter();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(value) => Ok(value),
        Err(payload) => {
            drop(payload);
            Err(PayloadPanic)
        }
    }
}

/// Collapse both a guarded worker panic and a Tokio task failure without ever
/// invoking `JoinError` formatting, which includes string panic payloads.
pub(crate) fn collapse_payload_task<T>(
    joined: Result<Result<T, PayloadPanic>, tokio::task::JoinError>,
) -> Result<T, PayloadPanic> {
    match joined {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) | Err(_) => Err(PayloadPanic),
    }
}
