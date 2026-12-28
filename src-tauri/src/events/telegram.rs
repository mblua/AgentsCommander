//! Tauri sink for the Telegram bridge: `TelegramEvents` emits `telegram_bridge_error`
//! (with an optional `kind`), `telegram_incoming` and `last_prompt`.
//! It only builds JSON payloads; the bridge logic lives in `crate::telegram`.

use tauri::Emitter;

use crate::telegram::output::TelegramEvents;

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
}

#[cfg(test)]
mod tests;
