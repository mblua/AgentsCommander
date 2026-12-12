use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::question_board::{Author, NewQuestion, Owner};

const TYPING_HOLD: &str = "typing_hold_deferred: session 00000000-0000-0000-0000-000000000000 \
                           is holding internal notice injection while the user is typing";

/// What one `deliver_when_unblocked` run did.
struct LoopRun {
    outcome: Option<Result<bool, String>>,
    attempts: usize,
    queued: Vec<String>,
    waits: Vec<Duration>,
}

/// When the fakes cancel the shutdown token.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CancelAt {
    Never,
    Attempt,
    Queued,
}

/// Runs the loop with fakes: `attempt` pops `results`, `wait` records each completed wait,
/// `queued` records its reason.
async fn run_loop(results: Vec<Result<bool, String>>, cancel_at: CancelAt) -> LoopRun {
    let shutdown = CancellationToken::new();
    let mut results = VecDeque::from(results);
    let mut attempts = 0;
    let completed = Arc::new(Mutex::new(Vec::new()));
    let queued = Arc::new(Mutex::new(Vec::new()));
    let outcome = tokio::time::timeout(
        Duration::from_secs(5),
        deliver_when_unblocked(
            || {
                attempts += 1;
                if cancel_at == CancelAt::Attempt {
                    shutdown.cancel();
                }
                std::future::ready(results.pop_front().expect("an attempt result"))
            },
            |d| {
                let completed = Arc::clone(&completed);
                async move { completed.lock().unwrap().push(d) }
            },
            |reason| {
                queued.lock().unwrap().push(reason);
                if cancel_at == CancelAt::Queued {
                    shutdown.cancel();
                }
                std::future::ready(())
            },
            &shutdown,
        ),
    )
    .await
    .expect("loop must end");
    let queued = queued.lock().unwrap().clone();
    let waits = completed.lock().unwrap().clone();
    LoopRun {
        outcome,
        attempts,
        queued,
        waits,
    }
}

fn deferred(reason: &str) -> Result<bool, String> {
    Err(reason.to_string())
}

#[test]
fn answered_may_start_a_closed_session_and_user_close_never_does() {
    assert!(starts_closed_session(QuestionNoticeKind::Answered));
    assert!(!starts_closed_session(QuestionNoticeKind::ClosedByUser));
}

#[test]
fn delivery_text_names_each_outcome() {
    assert_eq!(
        delivery_text("a", &Ok(true)),
        "Notice delivered to a's terminal"
    );
    assert_eq!(
        delivery_text("a", &Ok(false)),
        "Notice not sent: a's session is not open"
    );
    assert_eq!(
        delivery_text("a", &Err("boom".to_string())),
        "Notice NOT delivered to a's terminal: boom"
    );
}

#[tokio::test]
async fn typing_hold_deferral_is_queued_then_delivered() {
    let run = run_loop(
        vec![deferred(TYPING_HOLD), deferred(TYPING_HOLD), Ok(true)],
        CancelAt::Never,
    )
    .await;
    assert_eq!(run.outcome, Some(Ok(true)));
    assert_eq!(run.attempts, 3);
    assert_eq!(run.queued, vec![TYPING_HOLD.to_string()]);
    assert_eq!(
        run.waits,
        vec![Duration::from_secs(2), Duration::from_secs(2)]
    );
}

#[tokio::test]
async fn menu_guard_deferral_then_closed_session_reports_not_open() {
    let run = run_loop(
        vec![deferred("menu_guard_deferred: x"), Ok(false)],
        CancelAt::Never,
    )
    .await;
    assert_eq!(run.outcome, Some(Ok(false)));
    assert_eq!(run.attempts, 2);
    assert_eq!(run.queued.len(), 1);
    assert_eq!(run.waits.len(), 1);
}

#[tokio::test]
async fn non_deferred_error_is_final_after_one_attempt() {
    let run = run_loop(vec![deferred("boom")], CancelAt::Never).await;
    assert_eq!(run.outcome, Some(Err("boom".to_string())));
    assert_eq!(run.attempts, 1);
    assert!(run.queued.is_empty());
    assert!(run.waits.is_empty());
}

#[tokio::test]
async fn shutdown_while_queued_keeps_the_notice_pending() {
    let run = run_loop(
        vec![
            deferred(TYPING_HOLD),
            deferred(TYPING_HOLD),
            deferred(TYPING_HOLD),
        ],
        CancelAt::Queued,
    )
    .await;
    assert_eq!(run.outcome, None);
    assert_eq!(run.attempts, 1);
    assert!(run.waits.is_empty());
}

#[tokio::test]
async fn shutdown_during_an_attempt_is_not_a_final_failure() {
    let canceled = "Context alert delivery was canceled before live injection";
    let run = run_loop(vec![deferred(canceled)], CancelAt::Attempt).await;
    assert_eq!(run.outcome, None);
    assert_eq!(run.attempts, 1);
    assert!(run.queued.is_empty());

    let run = run_loop(vec![Ok(false)], CancelAt::Attempt).await;
    assert_eq!(run.outcome, None);

    let run = run_loop(vec![Ok(true)], CancelAt::Attempt).await;
    assert_eq!(run.outcome, Some(Ok(true)));
}

#[test]
fn queued_text_and_kind_mapping() {
    assert_eq!(
        queued_text("a", "r"),
        "Notice queued for a's terminal until the block ends: r"
    );
    assert_eq!(
        notice_kind(NoticeKind::Answered),
        QuestionNoticeKind::Answered
    );
    assert_eq!(
        notice_kind(NoticeKind::ClosedByUser),
        QuestionNoticeKind::ClosedByUser
    );
}

#[tokio::test]
async fn resume_waits_for_restore_then_stops_on_shutdown() {
    let shutdown = CancellationToken::new();
    let answers = Mutex::new(VecDeque::from([true, true, false]));
    let completed = Arc::new(Mutex::new(Vec::new()));
    let wait = |d| {
        let completed = Arc::clone(&completed);
        async move { completed.lock().unwrap().push(d) }
    };
    let restored = tokio::time::timeout(
        Duration::from_secs(5),
        wait_for_restore(
            || {
                answers
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("a restore answer")
            },
            wait,
            &shutdown,
        ),
    )
    .await
    .expect("loop must end");
    assert!(restored);
    assert_eq!(
        *completed.lock().unwrap(),
        vec![Duration::from_secs(2), Duration::from_secs(2)]
    );

    completed.lock().unwrap().clear();
    shutdown.cancel();
    let restored = tokio::time::timeout(
        Duration::from_secs(5),
        wait_for_restore(|| true, wait, &shutdown),
    )
    .await
    .expect("loop must end");
    assert!(!restored);
    assert!(completed.lock().unwrap().is_empty());
}

fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(crate::app_state::AppOwners::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app")
}

/// Posts one question owned by agent `a` (root `root`) and answers it.
fn post_and_answer(store: &QuestionStore, root: &str) -> (i64, PendingNotice) {
    let owner = Owner {
        fqn: "p:r/a".to_string(),
        root: root.to_string(),
    };
    let new = NewQuestion {
        question: "Which one?".to_string(),
        level1: "Short context.".to_string(),
        level2: "Long context.".to_string(),
        options: vec!["yes".to_string(), "no".to_string()],
        multiple: false,
        blocking: true,
    };
    let id = store.post(&owner, &new, Utc::now()).expect("post");
    let pending = store
        .user_answer(id, &["yes".to_string()], "", Utc::now())
        .expect("answer");
    (id, pending)
}

/// The question thread has exactly one system message, a failed delivery to `a`.
fn assert_one_failed_delivery(store: &QuestionStore, id: i64) {
    let view = store.get_owned(id, "p:r/a").expect("get");
    let system: Vec<_> = view
        .messages
        .iter()
        .filter(|message| message.author == Author::System)
        .collect();
    assert_eq!(system.len(), 1, "{system:?}");
    assert!(
        system[0]
            .text
            .starts_with("Notice NOT delivered to a's terminal: "),
        "{}",
        system[0].text
    );
}

#[tokio::test]
async fn notify_owner_finishes_the_pending_row_with_the_final_message() {
    let app = mock_app();
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(QuestionStore::open(dir.path().join("q.sqlite3")).expect("open store"));
    let (id, pending) = post_and_answer(&store, &dir.path().display().to_string());

    notify_owner(
        app.handle().clone(),
        Arc::new(MessageWarnings::new()),
        Arc::clone(&store),
        pending,
    )
    .await;

    assert!(store.pending_notices().expect("pending").is_empty());
    assert_one_failed_delivery(&store, id);
}

#[tokio::test]
async fn restart_resumes_a_pending_notice() {
    let app = mock_app();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("q.sqlite3");
    let store = QuestionStore::open(path.clone()).expect("open store");
    let (id, _) = post_and_answer(&store, &dir.path().display().to_string());
    drop(store);

    let store = Arc::new(QuestionStore::open(path).expect("reopen store"));
    let pending = store.pending_notices().expect("pending");
    assert_eq!(pending.len(), 1);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let restoring = {
        let store = Arc::clone(&store);
        let seen = Arc::clone(&seen);
        move || {
            let rows = store.pending_notices().unwrap().len();
            seen.lock().unwrap().push(rows);
            false
        }
    };

    resume(
        app.handle().clone(),
        Arc::new(MessageWarnings::new()),
        Arc::clone(&store),
        pending,
        restoring,
    )
    .await;

    assert_eq!(*seen.lock().unwrap(), vec![1]);
    assert!(store.pending_notices().expect("pending").is_empty());
    assert_one_failed_delivery(&store, id);
}
