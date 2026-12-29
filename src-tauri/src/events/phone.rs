//! Synchronous phone event delivery; business decisions belong to phone.

use crate::phone::events::{MailboxDeliveryEvents, MailboxRequestEvents, PtyInputEvents};
use crate::phone::mailbox::refresh::ProjectRefreshEventPayload;
use tauri::{AppHandle, Emitter, Runtime};

impl<R: Runtime> PtyInputEvents for AppHandle<R> {
    fn pty_input_status(&self, result: &crate::phone::types::PtyInputResult) -> bool {
        self.emit("pty_input_status", result).is_ok()
    }
}

impl<R: Runtime> MailboxDeliveryEvents for AppHandle<R> {
    fn message_delivered(&self, payload: &serde_json::Value) -> bool {
        self.emit("message_delivered", payload).is_ok()
    }
}

impl<R: Runtime> MailboxRequestEvents for AppHandle<R> {
    fn project_refresh(&self, payload: &ProjectRefreshEventPayload) -> bool {
        if payload.reason == "projectRegistered" {
            crate::web::event_broadcast::broadcast_all_r(
                self,
                "project_registry_changed",
                &serde_json::json!({}),
            );
        }
        crate::web::event_broadcast::broadcast_all_r_result(
            self,
            "ac_project_refresh_requested",
            &serde_json::json!(payload),
        )
        .is_ok()
    }

    fn coding_agent_settings_updated(&self, payload: &serde_json::Value) -> bool {
        self.emit("coding_agent_settings_updated", payload).is_ok()
    }
}

#[cfg(test)]
mod tests;
