//! The conversion for `map_err` that reports a failure by its code and drops the cause.
//! The cause is dropped on purpose. Callers compare these codes and send them to clients and
//! other processes, and a cause can quote a path or the content of a message, which must not
//! leave with the code. Owns no state.

pub(super) fn report_code<E>(code: &'static str) -> impl FnOnce(E) -> String {
    move |_cause| code.to_string()
}
