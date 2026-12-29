//! Root Agent background wake fallback for `MailboxPoller`.
//!
//! Enforces local-host transport, live-only exclusions (co-managed and
//! Temporary Rooms), canonical payload validation, verified Room orchestrator
//! authorization with canonicalized CWD project discovery, restore deferral,
//! disposition-aware settle (`ReusedLive` vs `Started`), and PTY injection.
//! Strictly Tauri-free and free of direct `std::fs` access.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::host::{MailboxHost, RootWakeOutcome};
use super::notice::WakeDeliveryOrigin;
use super::poller::MailboxPoller;
use super::pty_claim::ResponseWakeWork;
use super::pty_observation::PtyAuthorityState;
use super::root_policy::{
    validate_root_recipient_payload, ERR_ROOT_WAKE_NOT_ALLOWED, ERR_ROOT_WAKE_RESTORE_DEFERRED,
};
use crate::phone::types::OutboxMessage;
use std::path::Path;
use std::sync::atomic::Ordering;

fn check_root_wake_static_gates(
    msg: &OutboxMessage,
    origin: WakeDeliveryOrigin,
    comanaged: bool,
) -> Result<(), String> {
    if origin != WakeDeliveryOrigin::FilesystemPoller {
        return Err(format!(
            "{ERR_ROOT_WAKE_NOT_ALLOWED}: only local host verified Room orchestrators may \
             wake the Root Agent"
        ));
    }
    if comanaged {
        return Err(format!(
            "{ERR_ROOT_WAKE_NOT_ALLOWED}: Co-managed notifications cannot wake the Root Agent; \
             Root must already be running"
        ));
    }
    if crate::config::temp_rooms::is_temp_room_address(&msg.from) {
        return Err(format!(
            "{ERR_ROOT_WAKE_NOT_ALLOWED}: Temporary Rooms cannot wake the Root Agent; \
             Root must already be running"
        ));
    }
    validate_root_recipient_payload(msg)
        .map_err(|reason| format!("{ERR_ROOT_WAKE_NOT_ALLOWED}: {reason}"))
}

async fn collect_root_wake_project_paths<S: PtyAuthorityState>(app: &S) -> Vec<String> {
    let mut project_paths = {
        let settings = app.pty_settings().read().await;
        settings.project_paths.clone()
    };
    let cwds = {
        let mgr = app.pty_sessions().read().await;
        mgr.get_sessions_working_dirs().await
    };
    for (_session_id, cwd) in cwds {
        let Ok(canonical) =
            crate::filesystem::phone_mailbox::canonical_mailbox_path(Path::new(&cwd))
                .map(|path| crate::path_utils::normalize_windows_verbatim_path_buf(&path))
        else {
            continue;
        };
        if let Ok(Some(layout)) =
            crate::config::ac_root::wg_replica_layout_from_agent_dir(&canonical)
        {
            let project_dir = layout.project_dir.to_string_lossy().into_owned();
            if !project_paths.contains(&project_dir) {
                project_paths.push(project_dir);
            }
        }
    }
    project_paths
}

impl MailboxPoller {
    pub(crate) async fn deliver_root_wake_fallback<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        delivery: (WakeDeliveryOrigin, bool),
        response: Option<&ResponseWakeWork>,
    ) -> Result<OutboxMessage, String> {
        let (origin, comanaged) = delivery;
        check_root_wake_static_gates(msg, origin, comanaged)?;

        let project_paths = collect_root_wake_project_paths(app).await;
        if crate::config::teams::verified_wg_coordinator_target(&msg.from, &project_paths).is_none()
        {
            return Err(format!(
                "{ERR_ROOT_WAKE_NOT_ALLOWED}: Only verified Room orchestrator replicas may \
                 wake the Root Agent"
            ));
        }

        if app.restore_required().0.load(Ordering::SeqCst) {
            return Err(format!(
                "{ERR_ROOT_WAKE_RESTORE_DEFERRED}: Root Agent session not yet restored for '{}'; \
                 daemon restart in progress — will retry.",
                msg.to
            ));
        }

        let outcome = app.ensure_root_agent_session_for_wake().await?;
        let (session_id, settle) = match outcome {
            RootWakeOutcome::ReusedLive(session_id) => {
                let settle = self.settle_live_before_inject(app, session_id).await;
                (session_id, settle)
            }
            RootWakeOutcome::Started(session_id) => {
                let settle = self.wait_for_spawned_wake_idle(app, session_id).await?;
                (session_id, settle)
            }
        };

        self.inject_wake_into_pty(
            app,
            session_id,
            msg,
            (origin, comanaged),
            settle,
            (response, None),
        )
        .await?;

        Ok(msg.clone())
    }
}

#[cfg(test)]
pub(crate) use tests::RecordingRootWakePtyBackend;
#[cfg(test)]
mod tests;
