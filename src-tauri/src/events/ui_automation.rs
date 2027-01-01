//! Tauri windows get `emit_to`. Only the bound WebSocket connection gets requests
//! for questions, without the automation token.

use crate::testability::ui_automation::{
    UiAutomationEvents, UiAutomationRequest, QUESTIONS_AUTOMATION_WINDOW,
};
use crate::web::automation_page::AutomationPage;
use tauri::{AppHandle, Emitter, Manager, Runtime};

impl<R: Runtime> UiAutomationEvents for AppHandle<R> {
    fn automation_request(
        &self,
        window: &str,
        request: &UiAutomationRequest,
    ) -> Result<(), String> {
        if window == QUESTIONS_AUTOMATION_WINDOW {
            let page = self
                .try_state::<AutomationPage>()
                .ok_or_else(|| "questions_page_unavailable".to_string())?;
            let payload = serde_json::to_value(request).map_err(|e| e.to_string())?;
            return page.send_request(payload);
        }
        self.emit_to(window, "ui_automation_request", request)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests;
