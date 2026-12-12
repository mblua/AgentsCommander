use super::*;
use crate::testability::ui_automation::{
    UiAutomationAction, UiAutomationResponse, UI_AUTOMATION_DIR,
};
use crate::web::broadcast::WsBroadcaster;

fn response() -> Value {
    serde_json::to_value(UiAutomationResponse::minimal_error(
        "x",
        "questions",
        UiAutomationAction::Query,
        "",
        "e",
        "m",
    ))
    .unwrap()
}

#[test]
fn disabled_page_rejects_ready_and_completion() {
    let tmp = tempfile::tempdir().unwrap();
    let page = AutomationPage::new(UiAutomationState::new(false, tmp.path().into()));
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    assert!(!page.enabled());
    assert_eq!(page.ready(&a, None).unwrap_err(), "automation_not_enabled");
    assert_eq!(
        page.complete(&a, response()).unwrap_err(),
        "automation_not_enabled"
    );
}

#[test]
fn ready_requires_authentication_and_the_questions_window() {
    let tmp = tempfile::tempdir().unwrap();
    let page = AutomationPage::new(UiAutomationState::new(true, tmp.path().into()));
    let ws = WsBroadcaster::new();
    let (guest, _guest_rx) = ws.subscribe_client(false);
    let (a, _rx) = ws.subscribe_client(true);
    assert_eq!(
        page.ready(&guest, None).unwrap_err(),
        "automation_not_enabled"
    );
    assert_eq!(
        page.complete(&guest, response()).unwrap_err(),
        "questions_page_not_bound"
    );
    assert_eq!(
        page.ready(&a, Some("main")).unwrap_err(),
        "frontend_ready_window_mismatch"
    );
    assert_eq!(
        page.complete(&a, response()).unwrap_err(),
        "questions_page_not_bound"
    );
    page.ready(&a, None).unwrap();
    page.ready(&a, Some("questions")).unwrap();
    assert!(!tmp.path().join(UI_AUTOMATION_DIR).exists());
}

#[test]
fn only_the_latest_connected_page_is_bound() {
    let tmp = tempfile::tempdir().unwrap();
    let page = AutomationPage::new(UiAutomationState::new(true, tmp.path().into()));
    let ws = WsBroadcaster::new();
    let (a, _rx) = ws.subscribe_client(true);
    let (b, rx) = ws.subscribe_client(true);
    assert!(a.same_connection(&a.clone()));
    assert!(!a.same_connection(&b));
    page.ready(&a, None).unwrap();
    page.ready(&b, None).unwrap();
    assert_eq!(
        page.complete(&a, response()).unwrap_err(),
        "questions_page_not_bound"
    );
    assert_eq!(
        page.complete(&b, response()).unwrap_err(),
        "questions_request_not_delivered"
    );
    drop(rx);
    assert_eq!(
        page.complete(&b, response()).unwrap_err(),
        "questions_page_not_bound"
    );
    ws.broadcast_event("test", &Value::Null);
    assert!(!b.same_connection(&b));
}
