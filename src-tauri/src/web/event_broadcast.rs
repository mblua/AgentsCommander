//! The dual-transport event emitter: one call reaches both the Tauri windows and
//! the connected WebSocket clients.
//!
//! This module exists so a Tauri command never has to reach sideways into
//! the browser command dispatcher just to announce a change. The dispatcher and
//! `commands::project_settings` both depend downward on this module, which owns
//! the emitter, so neither of them depends on the other in order to emit.
//!
//! It sits beside `web::broadcast` rather than inside it because `web::broadcast`
//! is the WebSocket fan-out and knows nothing about Tauri. Handing it an
//! `AppHandle` and an `Emitter` would make the WebSocket transport depend on the
//! desktop one, which trades one layering inversion for another.

use serde_json::Value;

use crate::web::broadcast::WsBroadcaster;

pub trait DesktopBroadcastEvents: Send + Sync {
    fn desktop_event(&self, event: &str, payload: &Value);
}

pub trait ManagedBroadcastEvents: Send + Sync {
    fn managed_event(&self, event: &str, payload: &Value) -> bool;

    fn managed_event_result(&self, event: &str, payload: &Value) -> Result<bool, String> {
        Ok(self.managed_event(event, payload))
    }
}

/// Emit to desktop first, then always to the supplied WebSocket broadcaster.
pub fn broadcast_all<E: DesktopBroadcastEvents + ?Sized>(
    app: &E,
    broadcaster: &WsBroadcaster,
    event: &str,
    payload: &Value,
) {
    app.desktop_event(event, payload);
    broadcaster.broadcast_event(event, payload);
}

fn broadcast_all_to_managed<E: ManagedBroadcastEvents + ?Sized>(
    app: &E,
    event: &str,
    payload: &Value,
) -> bool {
    app.managed_event(event, payload)
}

/// Emit event to both Tauri windows and managed WebSocket clients.
pub fn broadcast_all_r<E: ManagedBroadcastEvents + ?Sized>(app: &E, event: &str, payload: &Value) {
    let _ = broadcast_all_to_managed(app, event, payload);
}

/// Emit event to both Tauri windows and managed WebSocket clients, preserving desktop error.
pub fn broadcast_all_r_result<E: ManagedBroadcastEvents + ?Sized>(
    app: &E,
    event: &str,
    payload: &Value,
) -> Result<(), String> {
    app.managed_event_result(event, payload).map(|_| ())
}

#[cfg(test)]
mod tests;
