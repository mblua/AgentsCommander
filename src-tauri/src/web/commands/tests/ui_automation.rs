use super::*;

const ENABLED: &str = "ui_automation_enabled";
const READY: &str = "ui_automation_frontend_ready";
const COMPLETE: &str = "ui_automation_complete";

#[derive(Default)]
struct Page {
    enabled: bool,
    calls: Mutex<Vec<Value>>,
}

impl UiAutomationPageOperations for Page {
    fn ui_automation_enabled(&self) -> bool {
        self.calls.lock().unwrap().push(json!("enabled"));
        self.enabled
    }
    fn ui_automation_page_ready(&self, _: &WsClient, window: Option<&str>) -> Result<(), String> {
        self.calls.lock().unwrap().push(json!(["ready", window]));
        Ok(())
    }
    fn ui_automation_page_complete(&self, _: &WsClient, result: Value) -> Result<(), String> {
        self.calls.lock().unwrap().push(json!(["complete", result]));
        Ok(())
    }
}

#[test]
fn unavailable_automation_precedes_argument_validation() {
    for (present, enabled, authenticated) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let fake = Page {
            enabled,
            ..Page::default()
        };
        let page = present.then_some(&fake as &dyn UiAutomationPageOperations);
        let (client, _rx) = WsBroadcaster::new().subscribe_client(authenticated);
        let run = |cmd: &str, args: Value| {
            dispatch_ui_automation_command(page, &client, cmd, &args).unwrap()
        };
        assert_eq!(run(ENABLED, json!({})), Ok(json!(false)));
        for (cmd, args) in [(READY, json!({"window":5})), (COMPLETE, json!({}))] {
            assert_eq!(run(cmd, args), Err("automation_not_enabled".into()));
        }
        let expected = if present && authenticated { 3 } else { 0 };
        assert_eq!(
            *fake.calls.lock().unwrap(),
            vec![json!("enabled"); expected]
        );
    }
}

#[test]
fn only_valid_requests_reach_the_enabled_page() {
    let fake = Page {
        enabled: true,
        ..Page::default()
    };
    let (client, _rx) = WsBroadcaster::new().subscribe_client(true);
    assert!(
        dispatch_ui_automation_command(Some(&fake), &client, "list_sessions", &json!({})).is_none()
    );
    assert!(fake.calls.lock().unwrap().is_empty());
    let run = |cmd: &str, args: Value| {
        dispatch_ui_automation_command(Some(&fake), &client, cmd, &args).unwrap()
    };
    assert_eq!(run(ENABLED, json!({})), Ok(json!(true)));
    for args in [
        json!({}),
        json!({"window":null}),
        json!({"window":"questions"}),
    ] {
        assert_eq!(run(READY, args), Ok(Value::Null));
    }
    assert_eq!(
        run(READY, json!({"window":5})),
        Err("invalid_window".into())
    );
    assert_eq!(run(COMPLETE, json!({"result":{"a":1}})), Ok(Value::Null));
    for args in [json!({}), json!({"result":[]})] {
        assert_eq!(run(COMPLETE, args), Err("invalid_result".into()));
    }
    let calls = fake.calls.lock().unwrap();
    let effects: Vec<_> = calls.iter().filter(|call| call.is_array()).collect();
    assert_eq!(
        json!(effects),
        json!([["ready",null],["ready",null],["ready","questions"],["complete",{"a":1}]])
    );
}
