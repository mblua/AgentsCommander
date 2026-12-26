//! Agent-facing web browser actions, delivered through the outbox like
//! `raise-hand`. Any live session may read the state; only orchestrators may
//! navigate or reload.

pub(crate) mod snapshot;

use std::path::Path;

use uuid::Uuid;

use crate::filesystem::phone_mailbox;
use crate::phone::mailbox::browser::snapshot::WebBrowserSnapshot;
use crate::phone::mailbox::host::{BrowserHost, MailboxHost};
use crate::phone::mailbox::poller::MailboxPoller;
use crate::phone::types::OutboxMessage;
use crate::session::session::SessionInfo;

pub(crate) const WEB_BROWSER_NAVIGATE_ACTION: &str = "web-browser-navigate";
pub(crate) const WEB_BROWSER_RELOAD_ACTION: &str = "web-browser-reload";
pub(crate) const WEB_BROWSER_STATUS_ACTION: &str = "web-browser-status";

pub(crate) fn is_web_browser_action(action: Option<&str>) -> bool {
    matches!(
        action,
        Some(WEB_BROWSER_NAVIGATE_ACTION | WEB_BROWSER_RELOAD_ACTION | WEB_BROWSER_STATUS_ACTION)
    )
}

/// Only the status read is open to every agent.
pub(crate) fn action_requires_orchestrator(action: &str) -> bool {
    action != WEB_BROWSER_STATUS_ACTION
}

pub(crate) fn response_json(action: &str, snapshot: &WebBrowserSnapshot) -> serde_json::Value {
    serde_json::json!({
        "action": action,
        "status": "ok",
        "url": snapshot.url,
        "title": snapshot.title,
        "loading": snapshot.loading,
        "visible": snapshot.visible,
    })
}

pub(super) async fn caller_session<S: MailboxHost>(
    app: &S,
    msg: &OutboxMessage,
) -> Option<SessionInfo> {
    let token = msg.token.as_deref().and_then(|t| Uuid::parse_str(t).ok())?;
    let mgr = {
        let session_mgr = app.pty_sessions();
        let guard = session_mgr.read().await;
        guard.clone()
    };
    mgr.find_by_token(token).await
}

impl MailboxPoller {
    pub(crate) async fn handle_web_browser<S: BrowserHost>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        let action = msg.action.clone().unwrap_or_default();
        let Some(session) = caller_session(app, msg).await else {
            let reason =
                format!("{action} requires a valid session token; restart or respawn the session");
            return self.reject_message(path, msg, &reason).await;
        };
        if action_requires_orchestrator(&action) && !session.is_coordinator {
            let reason = format!("{action}: only room orchestrators may control the web browser");
            return self.reject_message(path, msg, &reason).await;
        }
        let result = match action.as_str() {
            WEB_BROWSER_NAVIGATE_ACTION => app.agent_navigate(&msg.body),
            WEB_BROWSER_RELOAD_ACTION => app.reload(),
            _ => Ok(app.snapshot()),
        };
        match result {
            Ok(snapshot) => {
                let response = response_json(&action, &snapshot);
                self.write_action_response(app, path, msg, &response, is_app_outbox)
                    .await
            }
            Err(e) => {
                self.reject_message(path, msg, &format!("{action}: {e}"))
                    .await
            }
        }
    }

    pub(super) async fn write_action_response<S: MailboxHost>(
        &self,
        app: &S,
        path: &Path,
        msg: &OutboxMessage,
        response: &serde_json::Value,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        if let (Some(rid), Ok(json)) = (&msg.request_id, serde_json::to_string_pretty(response)) {
            let mut dirs = Vec::new();
            if !is_app_outbox {
                dirs.extend(
                    path.parent()
                        .and_then(std::path::Path::parent)
                        .map(|ac| ac.join("responses")),
                );
            }
            if let Some(sender_path) = self.resolve_repo_path(&msg.from, app).await {
                let ac_dir = std::path::PathBuf::from(sender_path)
                    .join(crate::config::agent_local_dir_name());
                dirs.push(ac_dir.join("responses"));
            }
            for dir in dirs {
                let _ = phone_mailbox::ensure_mailbox_archive_directory(&dir);
                let file = dir.join(format!("{rid}.json"));
                let _ = phone_mailbox::write_mailbox_response(&file, json.as_bytes());
            }
        }
        self.move_to_delivered(app, path, msg).await
    }
}
