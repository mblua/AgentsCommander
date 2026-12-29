//! Tauri adapter for the Telegram bridge: `TelegramEvents` emits `telegram_bridge_error`
//! (with an optional `kind`), `telegram_incoming` and `last_prompt`, and resolves the
//! live outbound prefix (`outbound_prefix`) by reading `SessionManager` state.
//! It only adapts Tauri state/events; bridge and prefix rules live in `crate::telegram`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tauri::{Emitter, Manager};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::session::manager::SessionManager;
use crate::telegram::output::TelegramEvents;
use crate::telegram::prefix::{format_outbound_prefix, OutboundPrefixInput};

impl<R: tauri::Runtime> TelegramEvents for tauri::AppHandle<R> {
    fn bridge_error(&self, session_id: &str, error: &str, kind: Option<&str>) {
        let mut payload = serde_json::json!({ "sessionId": session_id, "error": error });
        if let Some(kind) = kind {
            payload["kind"] = serde_json::json!(kind);
        }
        let _ = self.emit("telegram_bridge_error", payload);
    }

    fn incoming(&self, session_id: &str, text: &str, from: &str) {
        let _ = self.emit(
            "telegram_incoming",
            serde_json::json!({ "sessionId": session_id, "text": text, "from": from }),
        );
    }

    fn last_prompt(&self, session_id: &str, text: &str) {
        crate::web::event_broadcast::broadcast_all_r(
            self,
            "last_prompt",
            &serde_json::json!({ "text": text, "sessionId": session_id }),
        );
    }

    fn outbound_prefix<'a>(
        &'a self,
        session_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
        let app = self.clone();
        Box::pin(async move {
            let id = Uuid::parse_str(session_id).ok()?;
            let state = {
                let managed = app.try_state::<Arc<RwLock<SessionManager>>>()?;
                Arc::clone(managed.inner())
            };
            let manager = {
                let guard = state.read().await;
                guard.clone()
            };
            let session = manager.get_session(id).await?;
            let input = OutboundPrefixInput {
                name: &session.name,
                working_directory: &session.working_directory,
                is_root_agent: session.is_root_agent,
                context_percent: session.context_percent,
            };
            Some(format_outbound_prefix(&input))
        })
    }
}

#[cfg(test)]
mod tests;
