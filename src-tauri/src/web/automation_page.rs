//! The one WebSocket connection bound as UI automation window `questions` (#5921): the
//! Questions page in the in-app browser says ready over `/ws`, and only that connection may
//! complete requests. Inert unless `--ui-automation` is on and the connection showed the
//! web token.

use super::broadcast::WsClient;
use crate::testability::ui_automation::{UiAutomationState, QUESTIONS_AUTOMATION_WINDOW};
use serde_json::Value;
use std::sync::{Mutex, PoisonError};

pub(crate) struct AutomationPage {
    state: UiAutomationState,
    slot: Mutex<PageSlot>,
}

#[derive(Default)]
struct PageSlot {
    bound: Option<WsClient>,
}

impl AutomationPage {
    pub(crate) fn new(state: UiAutomationState) -> Self {
        Self {
            state,
            slot: Mutex::default(),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.state.enabled()
    }

    pub(crate) fn ready(&self, client: &WsClient, window: Option<&str>) -> Result<(), String> {
        if !self.enabled() || !client.authenticated() {
            return Err("automation_not_enabled".into());
        }
        if window.is_some_and(|w| w != QUESTIONS_AUTOMATION_WINDOW) {
            return Err("frontend_ready_window_mismatch".into());
        }
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bound = Some(client.clone());
        Ok(())
    }

    fn is_bound_to(slot: &PageSlot, client: &WsClient) -> bool {
        slot.bound
            .as_ref()
            .is_some_and(|bound| bound.same_connection(client) && bound.is_connected())
    }

    pub(crate) fn complete(&self, client: &WsClient, _result: Value) -> Result<(), String> {
        if !self.enabled() {
            return Err("automation_not_enabled".into());
        }
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if !Self::is_bound_to(&slot, client) {
            return Err("questions_page_not_bound".into());
        }
        Err("questions_request_not_delivered".into())
    }
}

#[cfg(test)]
mod tests;
