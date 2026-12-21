use super::{
    child_fixture, close_child, run_child, set_mock_pty_write_failure, wake_message_to_target, Cut,
    CHILD, WAIT,
};
use std::sync::atomic::Ordering;

#[tokio::test]
async fn issue_6094_unarmed() {
    if std::env::var_os(CHILD).is_none() {
        run_child(concat!(
            "phone::mailbox::tests::stuck_wake::retained_create::",
            "issue_6094_unarmed"
        ))
        .await;
        return;
    }

    let child = child_fixture(None).await;
    *child.control.collision_visits.lock().unwrap() = Some(Vec::new());
    let app = child.fixture.app.handle();
    set_mock_pty_write_failure(app, true);
    let msg = wake_message_to_target();
    let error = tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &msg))
        .await
        .unwrap()
        .unwrap_err();
    let control = &child.control;
    let receipts = control.receipts.lock().unwrap().clone();
    let mut ordered = receipts.iter();
    let inserted = ordered.find(|r| r.cut == Cut::Inserted).unwrap();
    assert!(inserted.binding.is_some());
    for cut in [Cut::BeforeMetadata, Cut::BeforeBackendSpawn] {
        let receipt = ordered.find(|r| r.cut == cut).expect("missing ordered cut");
        assert_eq!(receipt.operation, inserted.operation);
        assert_eq!(receipt.binding, inserted.binding);
    }
    let visits = control.collision_visits.lock().unwrap().take().unwrap();
    let arm = visits
        .iter()
        .position(|&v| v == "arm")
        .expect("missing arm");
    assert_eq!(
        visits.get(arm..arm + 4),
        Some(&["arm", "snapshot", "previous", "spawn"][..])
    );
    assert!(control.mock_backend.load(Ordering::Acquire));
    assert!(error.contains("stage=inject_failed"), "{error}");
    assert!(!control.consumed.load(Ordering::Acquire));
    close_child(&child.coordinator).await;
}
