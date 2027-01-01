//! Conversions for `map_err` that report a failure by its code and drop the cause.
//! The cause is dropped on purpose: the code is all that the helper prints, and hosts and
//! agents read it. A cause can quote an argument, a payload, a path or a server response,
//! which must not reach the output. Owns no state.

use terminal_snapshot_renderer::TerminalSnapshotReasonCode;

pub(crate) fn report_code<E>(code: &'static str) -> impl FnOnce(E) -> String {
    move |_cause| code.to_string()
}

pub(crate) fn report_reason<E>(
    reason: TerminalSnapshotReasonCode,
) -> impl FnOnce(E) -> TerminalSnapshotReasonCode {
    move |_cause| reason
}
