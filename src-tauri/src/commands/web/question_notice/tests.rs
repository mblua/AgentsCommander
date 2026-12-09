use super::*;
use crate::question_board::{Author, NewQuestion, Owner};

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
async fn notify_owner_records_a_failed_delivery_on_the_question() {
    let app = tauri::test::mock_builder()
        .manage(crate::app_state::AppOwners::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");
    let handle = app.handle().clone();
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(QuestionStore::open(dir.path().join("q.sqlite3")).expect("open store"));
    let owner = Owner {
        fqn: "p:r/a".to_string(),
        root: dir.path().display().to_string(),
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

    notify_owner(
        handle,
        Arc::new(MessageWarnings::new()),
        Arc::clone(&store),
        id,
        NoticeTarget {
            owner_fqn: "p:r/a".to_string(),
            owner_root: dir.path().display().to_string(),
            agent: "a".to_string(),
        },
        QuestionNoticeKind::Answered,
    )
    .await;

    let view = store.get_owned(id, "p:r/a").expect("get");
    let last = view.messages.last().expect("a system message");
    assert_eq!(last.author, Author::System);
    assert!(
        last.text
            .starts_with("Notice NOT delivered to a's terminal: "),
        "{}",
        last.text
    );
}
