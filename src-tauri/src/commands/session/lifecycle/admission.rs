//! Helpers for lifecycle entry admission.
//! Acquires the PTY input target lease (`acquire_target_lease`), derives the source gate key,
//! and compares discard carriers (`same_discard`).
//! Owns no state; the authority itself is defined in the sibling `authority` module.

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use super::authority::{LifecycleEntryAuthority, LifecycleTargetLease};

pub(super) async fn acquire_target_lease<R: tauri::Runtime>(
    app: &AppHandle<R>,
    key: Option<String>,
    destination: crate::path_identity::VerifiedPathIdentity,
) -> Result<LifecycleTargetLease, String> {
    Ok(if let Some(key) = key {
        let gate = app
            .try_state::<crate::api::message_store::PtyInputTargetGateState>()
            .and_then(|state| state.gate.as_ref().ok().map(Arc::clone))
            .or_else(|| {
                app.try_state::<crate::api::message_store::MessageStoreState>()
                    .and_then(|state| state.target_gate.as_ref().ok().map(Arc::clone))
            })
            .ok_or_else(|| "targetCreateGateUnavailable".to_string())?;
        let stripe = gate
            .acquire_target_lock(&key)
            .await
            .map_err(|_| "targetCreateGateUnavailable".to_string())?;
        let exact = gate.acquire_exact(&key).await;
        LifecycleTargetLease::Keyed {
            key,
            destination,
            gate,
            stripe,
            exact,
        }
    } else {
        LifecycleTargetLease::VerifiedNoReplica { destination }
    })
}

pub(super) fn source_gate_key(
    authority: &LifecycleEntryAuthority,
) -> Result<Option<String>, String> {
    authority
        .source
        .as_ref()
        .map(|source| {
            crate::config::teams::pty_input_create_gate_key_from_cwd(
                &source.directory.canonical_path,
            )
        })
        .transpose()
        .map(Option::flatten)
}

pub(super) fn same_discard(
    expected: Option<&crate::config::sessions_persistence::PublishedCarrier>,
    actual: Option<&crate::config::sessions_persistence::PublishedCarrier>,
) -> bool {
    match (expected, actual) {
        (None, None) => true,
        (Some(expected), Some(actual)) => {
            expected.session_id == actual.session_id
                && expected.token == actual.token
                && expected.version == actual.version
                && expected.nonce == actual.nonce
                && expected.target == actual.target
                && expected.directory == actual.directory
        }
        _ => false,
    }
}
