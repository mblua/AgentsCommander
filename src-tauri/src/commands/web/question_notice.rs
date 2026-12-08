//! Tells the owning agent that the user answered or closed its question (#5886).
//!
//! An answer goes through the wake engine and may start a closed session; a user close goes
//! only to a live session. The outcome is recorded as a system message on the question.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;

use crate::config::injected_messages::MessageWarnings;
use crate::phone::mailbox::host::{MailboxHost, QuestionHost};
use crate::phone::mailbox::{
    InternalNoticeGuard, InternalSystemNotice, InternalSystemTarget, MailboxPoller, QuestionNotice,
    QuestionNoticeKind,
};
use crate::question_board::store::QuestionStore;
use crate::question_board::NoticeTarget;

/// `Answered` -> `true` (the wake engine may start a closed session);
/// `ClosedByUser` -> `false` (live session only). User decision 3.
pub(super) fn starts_closed_session(kind: QuestionNoticeKind) -> bool {
    match kind {
        QuestionNoticeKind::Answered => true,
        QuestionNoticeKind::ClosedByUser => false,
    }
}

/// `Ok(true)`  -> "Notice delivered to {agent}'s terminal";
/// `Ok(false)` -> "Notice not sent: {agent}'s session is not open";
/// `Err(e)`    -> "Notice NOT delivered to {agent}'s terminal: {e}".
pub(super) fn delivery_text(agent: &str, outcome: &Result<bool, String>) -> String {
    match outcome {
        Ok(true) => format!("Notice delivered to {agent}'s terminal"),
        Ok(false) => format!("Notice not sent: {agent}'s session is not open"),
        Err(error) => format!("Notice NOT delivered to {agent}'s terminal: {error}"),
    }
}

/// Delivers the notice for `kind` to the owner of question `id`, then records the outcome
/// on the question. Never fails: a failure to record is only logged.
pub(super) async fn notify_owner<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    warnings: Arc<MessageWarnings>,
    store: Arc<QuestionStore>,
    id: i64,
    target: NoticeTarget,
    kind: QuestionNoticeKind,
) {
    let outcome = deliver(&app, warnings, id, &target, kind).await;
    let text = delivery_text(&target.agent, &outcome);
    let recorded = tokio::task::spawn_blocking(move || {
        store.add_system(id, &text, Utc::now())?;
        store.open_count()
    })
    .await;
    match recorded {
        Ok(Ok(count)) => QuestionHost::question_board_changed(&app, count),
        Ok(Err(error)) => {
            log::warn!("[question-board] failed to record notice outcome for #{id}: {error}");
        }
        Err(error) => {
            log::warn!("[question-board] notice outcome task failed for #{id}: {error}");
        }
    }
}

async fn deliver<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    warnings: Arc<MessageWarnings>,
    id: i64,
    target: &NoticeTarget,
    kind: QuestionNoticeKind,
) -> Result<bool, String> {
    let internal_target = InternalSystemTarget::for_context_alert(
        target.owner_fqn.clone(),
        PathBuf::from(&target.owner_root),
    )?;
    let notice = InternalSystemNotice::QuestionBoard(QuestionNotice::new(kind, id)?);
    let cancellation = MailboxHost::shutdown_opt(app)
        .map(|signal| signal.token().child_token())
        .unwrap_or_default();
    let guard: InternalNoticeGuard = Arc::new(|| Ok(()));
    let poller = MailboxPoller::new(warnings);
    if starts_closed_session(kind) {
        poller
            .deliver_internal_system_notice(app, internal_target, notice, cancellation, guard)
            .await
            .map(|()| true)
    } else {
        poller
            .deliver_internal_system_notice_if_live(
                app,
                internal_target,
                notice,
                cancellation,
                guard,
            )
            .await
    }
}

#[cfg(test)]
mod tests;
