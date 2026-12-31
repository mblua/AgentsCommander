use super::*;
use crate::testability::ui_automation::{UiAutomationAction, UiAutomationState};
use crate::web::broadcast::{WsBroadcaster, WsOutMsg};

#[test]
fn only_questions_uses_bound_connection_and_strips_token() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let handle = app.handle();
    let mut req = UiAutomationRequest {
        request_id: "r1".into(),
        token: "SENTINEL-5921".into(),
        window: "questions".into(),
        action: UiAutomationAction::Query,
        selector: "questions.root".into(),
        value: None,
        expires_at_unix_ms: None,
    };
    let unavailable = || {
        assert_eq!(
            handle.automation_request("questions", &req).unwrap_err(),
            "questions_page_unavailable"
        );
    };
    unavailable();
    handle.manage(AutomationPage::new(UiAutomationState::new(
        true,
        tmp.path().into(),
    )));
    unavailable();
    let page = handle.state::<AutomationPage>();
    let (a, mut rx) = WsBroadcaster::new().subscribe_client(true);
    page.page_load(false, Some("127.0.0.1:4111".parse().unwrap()));
    page.ready(&a, None).unwrap();
    assert!(page.is_live(Some(("127.0.0.1", 4111))));
    handle.automation_request("questions", &req).unwrap();
    let WsOutMsg::Text(raw) = rx.try_recv().unwrap() else {
        panic!("expected text");
    };
    assert!(!raw.contains("SENTINEL-5921"));
    let frame: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(frame["event"], "ui_automation_request");
    assert_eq!(frame["payload"]["requestId"], req.request_id);
    assert_eq!(frame["payload"]["window"], "questions");
    assert!(frame["payload"].get("token").is_none());
    req.window = "main".into();
    handle.automation_request("main", &req).unwrap();
    assert!(rx.try_recv().is_err());
}
