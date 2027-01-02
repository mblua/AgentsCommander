//! Commit-time live-work probe capture and post-rejection blocker notice dispatch
//! for response-close. Runs the synchronous commit probe without extra work before
//! commit validation, then logs `stage=child_block` and injects one sanitized
//! notice after commit guards drop.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use crate::pty::backend::probe_detached_work_sync;
use crate::pty::inject::{blocker_label_code, inject_blocker_notice, BlockedCloseTarget};
use crate::pty::manager::{PtyAuthorityRouteProof, ResponseCloseState};
use crate::pty::response_close::{DetachedWork, ResponseRouteIdentity, WorkMark};
use crate::session::selection::response_close::{ResponseEffectOwner, ResponseEffectRegistry};
use crate::session::session::Session;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

const DIAG_TARGET: &str = "agentscommander_lib::response_close_diag";

#[cfg(test)]
type PostBusyBarrier = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[cfg(test)]
static POST_BUSY_BARRIER: std::sync::Mutex<Option<PostBusyBarrier>> = std::sync::Mutex::new(None);

#[cfg(test)]
async fn pause_post_busy_barrier() {
    let barrier = POST_BUSY_BARRIER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some((entered, release)) = barrier {
        let _ = entered.send(());
        let _ = release.await;
    }
}

#[cfg(test)]
impl ResponseEffectRegistry {
    pub(crate) fn arm_post_busy_barrier_for_test(
        entered: tokio::sync::oneshot::Sender<()>,
        release: tokio::sync::oneshot::Receiver<()>,
    ) {
        let previous = POST_BUSY_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace((entered, release));
        assert!(previous.is_none(), "post-busy barrier already armed");
    }

    pub(crate) fn clear_post_busy_barrier_for_test() {
        let _ = POST_BUSY_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

pub(super) struct BlockedCloseNotice {
    work: DetachedWork,
    member: ResponseRouteIdentity,
    selection_nonce: Uuid,
    shell: String,
    agent_id: Option<String>,
}

pub(super) struct CommitProbeResult {
    pub(super) committed: bool,
    pub(super) observed_work: Option<(WorkMark, DetachedWork)>,
    pub(super) notice: Option<BlockedCloseNotice>,
}

impl CommitProbeResult {
    pub(super) fn rejected() -> Self {
        Self {
            committed: false,
            observed_work: None,
            notice: None,
        }
    }
}

pub(super) fn probe_commit_work(
    owner: &ResponseEffectOwner,
    tracker: &ResponseCloseState,
    member_authority: &PtyAuthorityRouteProof,
    member_row: &Session,
    helper_patterns: Vec<String>,
) -> (Option<Uuid>, CommitProbeResult) {
    let Some(mark) = tracker.ticket_work_mark(owner.ticket()) else {
        return (None, CommitProbeResult::rejected());
    };
    let member = &owner.registration().member;
    let coordinator = &owner.registration().coordinator;
    let work = probe_detached_work_sync(
        owner.backend().as_ref(),
        member,
        coordinator,
        member_row,
        helper_patterns,
    );
    let mut validated_busy = None;
    let committed = member_authority
        .try_commit_observed(
            tracker,
            owner.ticket(),
            std::time::Instant::now(),
            work,
            mark,
            &mut validated_busy,
        )
        .ok();
    let observed_work =
        (committed.is_none() && !matches!(work, DetachedWork::Clear)).then_some((mark, work));
    let notice = if committed.is_none() {
        validated_busy.map(|validated| BlockedCloseNotice {
            work: validated,
            member: member.clone(),
            selection_nonce: owner.ticket().committed_binding().close_nonce,
            shell: member_row.shell.clone(),
            agent_id: member_row.agent_id.clone(),
        })
    } else {
        None
    };
    (
        committed,
        CommitProbeResult {
            committed: committed.is_some(),
            observed_work,
            notice,
        },
    )
}

pub(super) async fn handle_rejected_close<R: tauri::Runtime>(
    app: &AppHandle<R>,
    owners: &ResponseEffectRegistry,
    member_id: Uuid,
    notice: Option<BlockedCloseNotice>,
) -> Result<(), String> {
    let Some(notice) = notice else {
        return owners
            .remove(member_id)
            .map_err(|()| "response_effect_owner_poisoned".to_owned());
    };
    match notice.work {
        DetachedWork::Unknown {
            reason: "notice_cap",
        } => {
            log::info!(
                target: DIAG_TARGET,
                "response_close_diag stage=child_block_suppressed outcome=suppressed \
                 reason=notice_cap nonce={} member={}",
                notice.selection_nonce,
                notice.member.session_id
            );
            owners
                .remove(member_id)
                .map_err(|()| "response_effect_owner_poisoned".to_owned())
        }
        DetachedWork::Busy { first, count } => {
            #[cfg(test)]
            pause_post_busy_barrier().await;
            let label = blocker_label_code(first.label);
            log::info!(
                target: DIAG_TARGET,
                "response_close_diag stage=child_block nonce={} member={} count={} pid={} \
                 label={}",
                notice.selection_nonce,
                notice.member.session_id,
                count,
                first.pid,
                label
            );
            if owners.remove(member_id).is_err() {
                log::warn!(
                    target: DIAG_TARGET,
                    "response_close_diag stage=child_block_notice nonce={} member={} \
                     outcome=owner_poisoned",
                    notice.selection_nonce,
                    notice.member.session_id
                );
                return Err("response_effect_owner_poisoned".to_owned());
            }
            let tracker = app.state::<ResponseCloseState>();
            if !tracker.notice_current(&notice.member) {
                log::info!(
                    target: DIAG_TARGET,
                    "response_close_diag stage=child_block_notice nonce={} member={} \
                     outcome=stale",
                    notice.selection_nonce,
                    notice.member.session_id
                );
                return Ok(());
            }
            let target = BlockedCloseTarget {
                member: notice.member,
                selection_nonce: notice.selection_nonce,
                shell: notice.shell,
                agent_id: notice.agent_id,
                blocker: first,
                count,
            };
            inject_blocker_notice(app, target).await;
            Ok(())
        }
        DetachedWork::Clear | DetachedWork::Unknown { .. } => owners
            .remove(member_id)
            .map_err(|()| "response_effect_owner_poisoned".to_owned()),
    }
}
