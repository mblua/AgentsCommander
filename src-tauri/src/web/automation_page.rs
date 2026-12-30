//! The one WebSocket connection bound as UI automation window `questions` (#5921): the
//! Questions page in the in-app browser says ready over `/ws`, and only that connection may
//! complete requests. Inert unless `--ui-automation` is on and the connection showed the
//! web token. Live only on the loaded board page of the running server. Requests go only
//! to the bound connection, without the automation token.

use super::broadcast::WsClient;
use crate::testability::ui_automation::{
    UiAutomationResponse, UiAutomationState, QUESTIONS_AUTOMATION_WINDOW,
};
use serde_json::Value;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Mutex, PoisonError};

const REQUEST_EVENT: &str = "ui_automation_request";

pub(crate) struct AutomationPage {
    state: UiAutomationState,
    slot: Mutex<PageSlot>,
}

#[derive(Default)]
struct PageSlot {
    bound: Option<WsClient>,
    loaded_board: Option<SocketAddr>,
    live_board: Option<SocketAddr>,
    delivered: HashSet<String>,
}

impl PageSlot {
    fn clear_binding(&mut self) {
        self.bound = None;
        self.delivered.clear();
    }
}

pub(crate) fn board_address(bind: &str, port: u16) -> Option<SocketAddr> {
    let ip = match bind.parse().ok()? {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED) => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED) => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    Some(SocketAddr::new(ip, port))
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
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.bound = Some(client.clone());
        slot.delivered.clear();
        Ok(())
    }

    pub(crate) fn page_load(&self, started: bool, board: Option<SocketAddr>) {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.loaded_board = if started { None } else { board };
        if slot.loaded_board.is_none() {
            slot.clear_binding();
        }
    }

    pub(crate) fn is_live(&self, endpoint: Option<(&str, u16)>) -> bool {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.live_board = endpoint.and_then(|(bind, port)| board_address(bind, port));
        slot.loaded_board.is_some()
            && slot.loaded_board == slot.live_board
            && slot.bound.as_ref().is_some_and(WsClient::is_connected)
    }

    pub(crate) fn send_request(&self, mut request: Value) -> Result<(), String> {
        if let Some(object) = request.as_object_mut() {
            object.remove("token");
        }
        let id = request["requestId"].as_str().ok_or("invalid_request")?;
        let mut guard = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = &mut *guard;
        let client = slot.bound.as_ref().ok_or("questions_page_unavailable")?;
        if !client.is_connected() {
            slot.clear_binding();
            return Err("questions_page_unavailable".into());
        }
        // Keep an early ready binding while its page is still loading.
        if slot.loaded_board.is_none() || slot.loaded_board != slot.live_board {
            return Err("questions_page_unavailable".into());
        }
        slot.delivered.retain(|id| self.state.is_pending(id));
        slot.delivered.insert(id.to_owned());
        if !client.send_event(REQUEST_EVENT, &request) {
            slot.clear_binding();
            return Err("questions_page_send_failed".into());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn delivered_len(&self) -> usize {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .delivered
            .len()
    }

    fn is_bound_to(slot: &PageSlot, client: &WsClient) -> bool {
        slot.bound
            .as_ref()
            .is_some_and(|bound| bound.same_connection(client) && bound.is_connected())
    }

    pub(crate) fn complete(&self, client: &WsClient, result: Value) -> Result<(), String> {
        if !self.enabled() {
            return Err("automation_not_enabled".into());
        }
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if !Self::is_bound_to(&slot, client) {
            return Err("questions_page_not_bound".into());
        }
        let response = serde_json::from_value::<UiAutomationResponse>(result)
            .map_err(|e| format!("malformed_completion: {e}"))?;
        if !slot.delivered.remove(&response.request_id) {
            return Err("questions_request_not_delivered".into());
        }
        drop(slot);
        self.state.complete(QUESTIONS_AUTOMATION_WINDOW, response)
    }
}

#[cfg(test)]
mod tests;
