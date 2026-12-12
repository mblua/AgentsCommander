use super::*;
use crate::testability::ui_automation::{
    UiAutomationAction, UiAutomationResponse, UiAutomationState,
};
use crate::web::automation_page::AutomationPage;

struct Board(Arc<AutomationPage>);

impl WebCommandDispatcher for Board {
    fn dispatch<'a>(
        &'a self,
        client: &'a WsClient,
        id: u64,
        cmd: &'a str,
        args: &'a Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
        Box::pin(async move {
            match commands::dispatch_ui_automation_command(Some(self.0.as_ref()), client, cmd, args)
            {
                Some(Ok(result)) => json!({"id":id,"result":result}),
                Some(Err(error)) => json!({"id":id,"error":error}),
                None => json!({"id":id,"error":"unknown"}),
            }
        })
    }

    fn binary<'a>(
        &'a self,
        _: &'a [u8],
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        panic!("unexpected binary")
    }
}

async fn command(socket: &mut TcpStream, cmd: &str, args: &Value) -> Value {
    let request = json!({"id":1,"cmd":cmd,"args":args});
    ws_send_text(socket, &request.to_string()).await;
    let reply = ws_read_json(socket).await;
    assert_eq!(reply["event"], "__cmd_response");
    reply["payload"]["data"].clone()
}

#[tokio::test]
async fn questions_request_reaches_only_the_bound_board_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let page = Arc::new(AutomationPage::new(UiAutomationState::new(
        true,
        tmp.path().into(),
    )));
    let ws = WsBroadcaster::new();
    let (port, stop) = start_ws_server(Arc::new(Board(page.clone())), ws.clone()).await;
    let ep = Some(("127.0.0.1", port));
    page.page_load(false, Some(([127, 0, 0, 1], port).into()));
    let mut a = ws_connect(port, Some(TOKEN)).await;
    let mut b = ws_connect(port, Some(TOKEN)).await;
    let ready = "ui_automation_frontend_ready";
    let window = json!({"window":"questions"});
    assert_eq!(
        command(&mut a, ready, &window).await,
        json!({"id":1,"result":null})
    );
    let mut guests = Vec::new();
    for token in [None, Some("wrong")] {
        if !cfg!(debug_assertions) {
            ws_handshake(port, token, 401).await;
            continue;
        }
        let mut guest = ws_connect(port, token).await;
        let enabled = command(&mut guest, "ui_automation_enabled", &json!({})).await;
        assert_eq!(enabled["result"], false);
        let reply = command(&mut guest, ready, &window).await;
        assert_eq!(reply["error"], "automation_not_enabled");
        guests.push(guest);
    }
    assert!(page.is_live(ep));
    let mut request = json!({
        "requestId":"r1","token":"SENTINEL-5921","window":"questions",
        "action":"query","selector":"questions.root"
    });
    page.send_request(request.clone()).unwrap();
    let frame = ws_read_json(&mut a).await;
    assert!(!frame.to_string().contains("SENTINEL-5921"));
    request.as_object_mut().unwrap().remove("token");
    assert_eq!(frame["event"], "ui_automation_request");
    assert_eq!(frame["payload"], request);
    ws.broadcast_event("probe", &json!(1));
    for socket in [&mut a, &mut b].into_iter().chain(&mut guests) {
        assert_eq!(ws_read_json(socket).await["event"], "probe");
    }
    let response = UiAutomationResponse::minimal_error(
        "r1",
        "questions",
        UiAutomationAction::Query,
        "questions.root",
        "e",
        "m",
    );
    let args = json!({"result":response});
    for (socket, error) in [
        (&mut b, "questions_page_not_bound"),
        (&mut a, "unknown_request_id"),
    ] {
        let reply = command(socket, "ui_automation_complete", &args).await;
        assert_eq!(reply["error"], error);
    }
    drop(a);
    tokio::time::timeout(Duration::from_secs(2), async {
        while page.is_live(ep) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(page.send_request(request).is_err());
    stop.cancel();
}
