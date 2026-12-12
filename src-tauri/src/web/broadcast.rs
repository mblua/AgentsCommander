//! WebSocket fan-out: `WsBroadcaster` holds one bounded queue per client and sends
//! `WsOutMsg` text frames (events) and binary frames (PTY output). It does not own sockets;
//! clients get a receiver from `subscribe`.

use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

const WS_CLIENT_QUEUE_CAP: usize = 1024;

/// Message types sent to WebSocket clients.
#[derive(Clone, Debug)]
pub enum WsOutMsg {
    /// JSON text frame (events, command responses)
    Text(String),
    /// Binary frame (PTY output: 36-byte UUID prefix + raw bytes)
    Binary(Vec<u8>),
}

/// Fan-out broadcaster for WebSocket clients.
/// Thread-safe (Mutex-based) so it can be called from native PTY read threads.
#[derive(Clone)]
pub struct WsBroadcaster {
    senders: Arc<Mutex<Vec<mpsc::Sender<WsOutMsg>>>>,
}

/// One WebSocket connection: a weak handle on the queue the broadcaster holds, and whether
/// it showed the web token at upgrade (computed in every build). Holding it never keeps
/// the queue open.
#[derive(Clone)]
pub(crate) struct WsClient {
    sender: mpsc::WeakSender<WsOutMsg>,
    authenticated: bool,
    owner: WsBroadcaster,
}

impl WsClient {
    pub(crate) fn same_connection(&self, other: &WsClient) -> bool {
        let (Some(a), Some(b)) = (self.sender.upgrade(), other.sender.upgrade()) else {
            return false;
        };
        a.same_channel(&b)
    }

    /// False once the connection ended (receiver dropped) or its queue was evicted.
    pub(crate) fn is_connected(&self) -> bool {
        let senders = self
            .owner
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(strong) = self.sender.upgrade() else {
            return false;
        };
        let connected = senders
            .iter()
            .any(|tx| tx.same_channel(&strong) && !tx.is_closed());
        drop(strong);
        connected
    }

    pub(crate) fn authenticated(&self) -> bool {
        self.authenticated
    }
    pub(crate) fn send_event(&self, event: &str, payload: &serde_json::Value) -> bool {
        self.owner
            .send_to(&self.sender, event_frame(event, payload))
    }
}

fn event_frame(event: &str, payload: &serde_json::Value) -> WsOutMsg {
    WsOutMsg::Text(serde_json::json!({"event":event,"payload":payload}).to_string())
}

impl Default for WsBroadcaster {
    fn default() -> Self {
        Self {
            senders: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl WsBroadcaster {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a new client's sender. Returns the receiver for the WS write loop.
    pub fn subscribe(&self) -> mpsc::Receiver<WsOutMsg> {
        self.subscribe_client(false).1
    }

    pub(crate) fn subscribe_client(
        &self,
        authenticated: bool,
    ) -> (WsClient, mpsc::Receiver<WsOutMsg>) {
        let (tx, rx) = mpsc::channel(WS_CLIENT_QUEUE_CAP);
        let mut senders = self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sender = tx.downgrade();
        senders.push(tx);
        (
            WsClient {
                sender,
                authenticated,
                owner: self.clone(),
            },
            rx,
        )
    }

    /// A full or closed queue is dropped like in fan-out: the channel closes
    /// and the connection ends.
    fn send_to(&self, target: &mpsc::WeakSender<WsOutMsg>, out: WsOutMsg) -> bool {
        let mut senders = self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(strong) = target.upgrade() else {
            return false;
        };
        let index = senders.iter().position(|tx| tx.same_channel(&strong));
        drop(strong);
        let Some(index) = index else { return false };
        if senders[index].try_send(out).is_ok() {
            return true;
        }
        senders.remove(index);
        false
    }

    /// Broadcast a JSON event to all connected WS clients.
    /// Dead senders are automatically cleaned up via `retain()`.
    pub fn broadcast_event(&self, event: &str, payload: &serde_json::Value) {
        let out = event_frame(event, payload);

        let mut senders = self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        senders.retain(|tx| tx.try_send(out.clone()).is_ok());
    }

    /// Broadcast PTY output as binary frame: 36-byte UUID ASCII + raw bytes.
    /// Called from native PTY read thread — must be non-blocking.
    pub fn broadcast_pty_output(&self, session_id: &str, data: &[u8]) {
        let mut frame = Vec::with_capacity(36 + data.len());
        // Pad or truncate session_id to exactly 36 bytes
        let id_bytes = session_id.as_bytes();
        if id_bytes.len() >= 36 {
            frame.extend_from_slice(&id_bytes[..36]);
        } else {
            frame.extend_from_slice(id_bytes);
            frame.resize(36, b' ');
        }
        frame.extend_from_slice(data);

        let out = WsOutMsg::Binary(frame);
        let mut senders = self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        senders.retain(|tx| tx.try_send(out.clone()).is_ok());
    }

    /// Number of connected clients (for diagnostics).
    pub fn client_count(&self) -> usize {
        self.senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
}

#[cfg(test)]
mod tests;
