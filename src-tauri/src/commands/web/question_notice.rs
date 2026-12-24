//! Tells the owning agent that the user answered or closed its question (#5886).
//!
//! An answer goes through the wake engine and may start a closed session; a user close goes
//! only to a live session. The outcome is recorded as a system message on the question.
//! A notice blocked by a typing hold or a menu is retried until the block ends, and a notice
//! left pending at shutdown is delivered on the next start (#5904).

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use crate::config::injected_messages::MessageWarnings;
use crate::phone::mailbox::host::{MailboxHost, QuestionHost};
use crate::phone::mailbox::{
    InternalNoticeGuard, InternalSystemNotice, InternalSystemTarget, MailboxPoller, QuestionNotice,
    QuestionNoticeKind,
};
use crate::question_board::store::QuestionStore;
use crate::question_board::{NoticeKind, NoticeTarget, PendingNotice};

/// Wait between attempts while injection is deferred (same 2 s as remote alerts).
pub(super) const QUEUED_RETRY_INTERVAL: Duration = Duration::from_secs(2);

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

/// "Notice queued for {agent}'s terminal until the block ends: {reason}"
pub(super) fn queued_text(agent: &str, reason: &str) -> String {
    format!("Notice queued for {agent}'s terminal until the block ends: {reason}")
}

/// `Answered` -> `QuestionNoticeKind::Answered`;
/// `ClosedByUser` -> `QuestionNoticeKind::ClosedByUser`.
pub(super) fn notice_kind(kind: NoticeKind) -> QuestionNoticeKind {
    match kind {
        NoticeKind::Answered => QuestionNoticeKind::Answered,
        NoticeKind::ClosedByUser => QuestionNoticeKind::ClosedByUser,
    }
}

/// Calls `attempt` until it has a final outcome. `None` = stopped by shutdown, nothing final.
pub(super) async fn deliver_when_unblocked<A, AF, W, WF, Q, QF>(
    mut attempt: A,
    wait: W,
    queued: Q,
    shutdown: &CancellationToken,
) -> Option<Result<bool, String>>
where
    A: FnMut() -> AF,
    AF: Future<Output = Result<bool, String>>,
    W: Fn(Duration) -> WF,
    WF: Future<Output = ()>,
    Q: FnOnce(String) -> QF,
    QF: Future<Output = ()>,
{
    let mut queued = Some(queued);
    loop {
        // Never drop an in-progress payload/Enter future from outside mailbox.
        let outcome = attempt().await;
        // A canceled attempt, or a session that died during quit, is not a final outcome.
        if shutdown.is_cancelled() && outcome != Ok(true) {
            return None;
        }
        let reason = match outcome {
            Err(reason) if crate::phone::mailbox::is_deferred_internal_delivery_error(&reason) => {
                reason
            }
            final_outcome => return Some(final_outcome),
        };
        if let Some(queued) = queued.take() {
            queued(reason).await;
        }
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return None,
            () = wait(QUEUED_RETRY_INTERVAL) => {}
        }
        if shutdown.is_cancelled() {
            return None;
        }
    }
}

/// Waits until `restoring()` is false, checking every `QUEUED_RETRY_INTERVAL`.
/// `false` = shutdown first.
pub(super) async fn wait_for_restore<F, W, WF>(
    restoring: F,
    wait: W,
    shutdown: &CancellationToken,
) -> bool
where
    F: Fn() -> bool,
    W: Fn(Duration) -> WF,
    WF: Future<Output = ()>,
{
    loop {
        if !restoring() {
            return true;
        }
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = wait(QUEUED_RETRY_INTERVAL) => {}
        }
    }
}

fn shutdown_token<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> CancellationToken {
    MailboxHost::shutdown_opt(app)
        .map(|signal| signal.token().child_token())
        .unwrap_or_default()
}

/// Records `text` on the question: with `finish`, removes that pending row in the same
/// transaction. Never fails: a failure to record is only logged.
async fn record<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    store: Arc<QuestionStore>,
    question_id: i64,
    finish: Option<i64>,
    text: String,
) {
    let recorded = tokio::task::spawn_blocking(move || {
        let now = Utc::now();
        match finish {
            Some(notice_id) => store.finish_notice(notice_id, question_id, &text, now)?,
            None => store.add_system(question_id, &text, now)?,
        }
        store.open_count()
    })
    .await;
    match recorded {
        Ok(Ok(count)) => QuestionHost::question_board_changed(app, count),
        Ok(Err(error)) => {
            log::warn!(
                "[question-board] failed to record notice outcome for #{question_id}: {error}"
            );
        }
        Err(error) => {
            log::warn!("[question-board] notice outcome task failed for #{question_id}: {error}");
        }
    }
}

/// Delivers the pending notice to the owner of its question, retrying while injection is
/// deferred, then records the final outcome and removes the pending row together. At
/// shutdown the row stays for the next start.
pub(super) async fn notify_owner<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    warnings: Arc<MessageWarnings>,
    store: Arc<QuestionStore>,
    pending: PendingNotice,
) {
    let shutdown = shutdown_token(&app);
    let kind = notice_kind(pending.kind);
    let outcome = deliver_when_unblocked(
        || {
            deliver(
                &app,
                Arc::clone(&warnings),
                pending.question_id,
                &pending.target,
                kind,
            )
        },
        tokio::time::sleep,
        |reason| {
            record(
                &app,
                Arc::clone(&store),
                pending.question_id,
                None,
                queued_text(&pending.target.agent, &reason),
            )
        },
        &shutdown,
    )
    .await;
    match outcome {
        Some(outcome) => {
            let text = delivery_text(&pending.target.agent, &outcome);
            record(&app, store, pending.question_id, Some(pending.id), text).await;
        }
        None => log::info!(
            "[question-board] notice for #{} kept pending at shutdown",
            pending.question_id
        ),
    }
}

/// Delivers the notices an earlier run left pending (#5904), once session restore ended.
pub(super) async fn resume<R: tauri::Runtime, F: Fn() -> bool>(
    app: tauri::AppHandle<R>,
    warnings: Arc<MessageWarnings>,
    store: Arc<QuestionStore>,
    pending: Vec<PendingNotice>,
    restoring: F,
) {
    if !wait_for_restore(restoring, tokio::time::sleep, &shutdown_token(&app)).await {
        return;
    }
    // Each notice has its own loop; one held session never delays another.
    futures::future::join_all(pending.into_iter().map(|notice| {
        notify_owner(
            app.clone(),
            Arc::clone(&warnings),
            Arc::clone(&store),
            notice,
        )
    }))
    .await;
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
