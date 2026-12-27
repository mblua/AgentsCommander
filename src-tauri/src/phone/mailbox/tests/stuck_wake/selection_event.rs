//! #6181 - waking an exited agent publishes the selection only when the wake
//! changed it, so the user stays in the view they are looking at.
use super::{
    child_fixture, close_child, run_child, set_mock_pty_write_failure, wake_message_to_target,
    ChildFixture, CHILD, WAIT,
};
use crate::session::manager::SessionManager;
use crate::session::selection::{SelectionRequest, SessionSelection};
use serde_json::Value;
use std::path::Path;
use std::sync::{mpsc, Arc};
use tauri::{Listener, Manager};
use uuid::Uuid;

type Event = (&'static str, Value);

const EVENTS: [&str; 4] = [
    "session_created",
    "session_destroyed",
    "session_switched",
    "session_view_requested",
];

/// One receiver for all four events, so it also keeps their relative order.
fn record_events(child: &ChildFixture) -> mpsc::Receiver<Event> {
    let (sender, receiver) = mpsc::channel();
    for name in EVENTS {
        let sender = sender.clone();
        child.fixture.app.listen_any(name, move |event| {
            let payload = serde_json::from_str(event.payload()).unwrap();
            let _ = sender.send((name, payload));
        });
    }
    receiver
}

fn drain(receiver: &mpsc::Receiver<Event>) -> Vec<Event> {
    receiver.try_iter().collect()
}

fn assert_names(events: &[Event], expected: &[&str]) {
    let names: Vec<_> = events.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, expected, "{events:#?}");
}

async fn manager(child: &ChildFixture) -> SessionManager {
    child
        .fixture
        .app
        .state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .read()
        .await
        .clone()
}

async fn session_at(child: &ChildFixture, cwd: &Path) -> Uuid {
    let cwd = cwd.to_string_lossy();
    let sessions = manager(child).await.aggregate_snapshot().await.sessions;
    sessions
        .iter()
        .find(|session| session.working_directory == cwd)
        .expect("fixture session")
        .id
}

async fn selection(child: &ChildFixture) -> SessionSelection {
    manager(child).await.selection_payload().await
}

/// The same request that a click on a session row makes.
async fn click(child: &ChildFixture, id: Uuid) {
    child
        .coordinator
        .transition(SelectionRequest::user_switch(id))
        .await
        .unwrap();
}

/// The replacement finishes and publishes its events; only the input fails.
async fn wake_target(child: &ChildFixture) {
    let app = child.fixture.app.handle();
    set_mock_pty_write_failure(app, true);
    let msg = wake_message_to_target();
    let error = tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &msg))
        .await
        .expect("wake ends within 15 s")
        .unwrap_err();
    assert!(error.contains("stage=inject_failed"), "{error}");
}

#[tokio::test]
async fn issue_6181_wake_keeps_user_selection_silent() {
    if std::env::var_os(CHILD).is_none() {
        run_child(concat!(
            "phone::mailbox::tests::stuck_wake::selection_event::",
            "issue_6181_wake_keeps_user_selection_silent"
        ))
        .await;
        return;
    }
    let child = child_fixture(None).await;
    let sender = session_at(&child, &child.fixture.sender_cwd).await;
    let target = session_at(&child, &child.fixture.target_cwd).await;
    let receiver = record_events(&child);

    // Positive control: real clicks reach this receiver.
    click(&child, target).await;
    click(&child, sender).await;
    let clicks = drain(&receiver);
    assert_names(
        &clicks,
        &[
            "session_view_requested",
            "session_switched",
            "session_view_requested",
            "session_switched",
        ],
    );
    let last = &clicks[3].1;
    assert_eq!(last["id"], sender.to_string());
    assert_eq!(last["source"], "userSwitch");
    assert_eq!(last["userInitiated"], true);

    let before = selection(&child).await;
    wake_target(&child).await;
    click(&child, sender).await;
    let events = drain(&receiver);
    assert_names(
        &events,
        &[
            "session_created",
            "session_destroyed",
            "session_view_requested",
        ],
    );
    assert_eq!(events[1].1["id"], target.to_string());
    assert_eq!(events[2].1["id"], sender.to_string());
    assert_eq!(selection(&child).await, before);
    close_child(&child.coordinator).await;
}

#[tokio::test]
async fn issue_6181_wake_of_selected_session_publishes_cleared_selection() {
    if std::env::var_os(CHILD).is_none() {
        run_child(concat!(
            "phone::mailbox::tests::stuck_wake::selection_event::",
            "issue_6181_wake_of_selected_session_publishes_cleared_selection"
        ))
        .await;
        return;
    }
    let child = child_fixture(None).await;
    let target = session_at(&child, &child.fixture.target_cwd).await;
    let receiver = record_events(&child);

    click(&child, target).await;
    let before = selection(&child).await;
    assert_eq!(before.id(), Some(target));
    drain(&receiver);

    wake_target(&child).await;
    let events = drain(&receiver);
    assert_names(
        &events,
        &["session_created", "session_destroyed", "session_switched"],
    );
    assert_eq!(events[1].1["id"], target.to_string());
    let cleared = &events[2].1;
    assert_eq!(cleared["id"], Value::Null);
    assert_eq!(cleared["mode"], "none");
    assert_eq!(cleared["source"], "backgroundCleanup");
    assert_eq!(cleared["userInitiated"], false);
    assert!(cleared["revision"].as_u64().unwrap() > before.revision());
    close_child(&child.coordinator).await;
}
