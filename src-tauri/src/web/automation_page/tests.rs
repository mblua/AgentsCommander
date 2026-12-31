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

use crate::web::broadcast::WsOutMsg;
use serde_json::json;

const EP: Option<(&str, u16)> = Some(("127.0.0.1", 4111));
const A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4111);

fn fixture() -> (tempfile::TempDir, AutomationPage, WsBroadcaster) {
    let tmp = tempfile::tempdir().unwrap();
    let page = AutomationPage::new(UiAutomationState::new(true, tmp.path().into()));
    (tmp, page, WsBroadcaster::new())
}

fn live(page: &AutomationPage, client: &WsClient) {
    page.page_load(false, Some(A));
    page.ready(client, None).unwrap();
    assert!(page.is_live(EP));
}

#[test]
fn load_and_ready_are_both_required_after_each_start() {
    let (_tmp, page, ws) = fixture();
    let (a, _rx) = ws.subscribe_client(true);
    page.page_load(false, Some(A));
    assert!(!page.is_live(EP));
    live(&page, &a);
    page.page_load(true, Some(A));
    assert!(!page.is_live(EP));
    page.page_load(false, Some(A));
    assert!(!page.is_live(EP));
}

#[test]
fn early_ready_survives_unavailable_send_but_not_non_board_finish() {
    let (_tmp, page, ws) = fixture();
    let (a, _rx) = ws.subscribe_client(true);
    page.ready(&a, None).unwrap();
    assert!(!page.is_live(EP));
    assert_eq!(
        page.send_request(json!({"requestId":"x"})).unwrap_err(),
        "questions_page_unavailable"
    );
    page.page_load(false, Some(A));
    assert!(page.is_live(EP));
    page.ready(&a, None).unwrap();
    page.page_load(false, None);
    page.page_load(false, Some(A));
    assert!(!page.is_live(EP));
}

#[test]
fn returning_to_board_requires_new_binding() {
    let (_tmp, page, ws) = fixture();
    let (a, _rx) = ws.subscribe_client(true);
    let (b, _other) = ws.subscribe_client(true);
    live(&page, &a);
    page.page_load(true, None);
    page.page_load(false, None);
    assert!(!page.is_live(EP));
    page.page_load(true, Some(A));
    page.ready(&b, None).unwrap();
    page.page_load(false, Some(A));
    assert!(page.is_live(EP));
    assert_eq!(
        page.complete(&a, response()).unwrap_err(),
        "questions_page_not_bound"
    );
}

#[test]
fn endpoint_is_checked_on_every_poll() {
    let (_tmp, page, ws) = fixture();
    let (a, _rx) = ws.subscribe_client(true);
    live(&page, &a);
    assert!(!page.is_live(None));
    assert!(!page.is_live(Some(("127.0.0.1", 4112))));
    assert!(page.is_live(Some(("0.0.0.0", 4111))));
    page.page_load(false, Some("[::1]:4111".parse().unwrap()));
    assert!(page.is_live(Some(("::", 4111))));
    assert!(!page.is_live(Some(("not-an-ip", 4111))));
}

#[test]
fn disconnected_client_is_evicted() {
    let (_tmp, page, ws) = fixture();
    let (a, rx) = ws.subscribe_client(true);
    live(&page, &a);
    drop(rx);
    assert!(!page.is_live(EP));
    assert_eq!(
        page.send_request(json!({"requestId":"x"})).unwrap_err(),
        "questions_page_unavailable"
    );
    page.page_load(false, Some(A));
    assert!(!page.is_live(EP));
}

#[test]
fn reload_race_preserves_early_ready_without_delivering_old_request() {
    let (_tmp, page, ws) = fixture();
    let (a, mut first) = ws.subscribe_client(true);
    let (b, mut second) = ws.subscribe_client(true);
    live(&page, &a);
    page.page_load(true, Some(A));
    page.ready(&b, None).unwrap();
    assert_eq!(
        page.send_request(json!({"requestId":"old"})).unwrap_err(),
        "questions_page_unavailable"
    );
    page.page_load(false, Some(A));
    assert!(page.is_live(EP));
    for rx in [&mut first, &mut second] {
        assert!(matches!(
            rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }
    let mut old = response();
    old["requestId"] = json!("old");
    assert_eq!(
        page.complete(&b, old).unwrap_err(),
        "questions_request_not_delivered"
    );
}

#[test]
fn different_board_cannot_receive_before_next_poll() {
    let (_tmp, page, ws) = fixture();
    let (a, _rx) = ws.subscribe_client(true);
    let (c, mut other) = ws.subscribe_client(true);
    live(&page, &a);
    page.page_load(true, None);
    page.page_load(false, Some("192.168.1.5:4111".parse().unwrap()));
    page.ready(&c, None).unwrap();
    assert_eq!(
        page.send_request(json!({"requestId":"x"})).unwrap_err(),
        "questions_page_unavailable"
    );
    assert!(other.try_recv().is_err());
    assert!(!page.is_live(EP));
}

#[test]
fn delivery_is_private_redacted_and_pruned() {
    let (_tmp, page, ws) = fixture();
    let (a, mut rx) = ws.subscribe_client(true);
    let (b, mut other) = ws.subscribe_client(true);
    live(&page, &a);
    page.send_request(json!({
        "requestId":"r1","token":"SENTINEL-5921","window":"questions"
    }))
    .unwrap();
    let WsOutMsg::Text(raw) = rx.try_recv().unwrap() else {
        panic!("expected text")
    };
    assert!(!raw.contains("SENTINEL-5921"));
    let frame: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(frame["event"], "ui_automation_request");
    assert_eq!(frame["payload"]["requestId"], "r1");
    assert!(frame["payload"].get("token").is_none());
    assert!(rx.try_recv().is_err());
    assert!(other.try_recv().is_err());
    page.send_request(json!({"requestId":"r2"})).unwrap();
    assert_eq!(page.delivered_len(), 1);
    assert!(page
        .complete(&a, json!({}))
        .unwrap_err()
        .starts_with("malformed_completion"));
    assert_eq!(
        page.complete(&a, response()).unwrap_err(),
        "questions_request_not_delivered"
    );
    assert_eq!(
        page.complete(&b, response()).unwrap_err(),
        "questions_page_not_bound"
    );
}

#[tokio::test]
async fn overflow_drops_binding_and_closes_queue() {
    let (_tmp, page, ws) = fixture();
    let (a, mut rx) = ws.subscribe_client(true);
    live(&page, &a);
    for _ in 0..1024 {
        ws.broadcast_event("fill", &json!(1));
    }
    assert_eq!(
        page.send_request(json!({"requestId":"x"})).unwrap_err(),
        "questions_page_send_failed"
    );
    assert!(!page.is_live(EP));
    for _ in 0..1024 {
        assert!(rx.try_recv().is_ok());
    }
    assert!(rx.recv().await.is_none());
}
