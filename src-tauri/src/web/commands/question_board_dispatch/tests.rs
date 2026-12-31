use std::sync::Mutex;

use serde_json::{json, Value};

use super::{dispatch_question_board_command, BoxResult, QuestionBoardOperations};

#[derive(Default)]
struct FakeOperations {
    calls: Mutex<Vec<String>>,
}

impl FakeOperations {
    fn record(&self, call: String, result: Value) -> BoxResult<'_> {
        self.calls.lock().unwrap().push(call);
        Box::pin(async move { Ok(result) })
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl QuestionBoardOperations for FakeOperations {
    fn question_board_list(&self) -> BoxResult<'_> {
        self.record("list".into(), json!({"questions": []}))
    }

    fn question_board_answer(&self, id: i64, picked: Vec<String>, text: String) -> BoxResult<'_> {
        self.record(
            format!("answer:{id}:{picked:?}:{text}"),
            json!({"ok": true}),
        )
    }

    fn question_board_close(&self, id: i64) -> BoxResult<'_> {
        self.record(format!("close:{id}"), json!({"ok": true}))
    }

    fn question_board_reopen(&self, id: i64) -> BoxResult<'_> {
        self.record(format!("reopen:{id}"), json!({"ok": true}))
    }

    fn question_board_set_room_hidden(&self, key: String, hidden: bool) -> BoxResult<'_> {
        self.record(format!("hide:{key}:{hidden}"), json!({"ok":true}))
    }

    fn question_board_status(&self) -> BoxResult<'_> {
        self.record(
            "status".into(),
            json!({
                "openCount": 3, "hasBlocking": true, "rooms": [
                    {"roomKey": "439db738f9ae42e39c2a292e978450d0", "count": 2, "blocking": true}
                ]
            }),
        )
    }

    fn question_board_view_changed(&self, project: String, room: String) -> BoxResult<'_> {
        self.record(format!("view:{project}:{room}"), json!({"ok": true}))
    }
}

async fn run(ops: &FakeOperations, cmd: &str, args: Value) -> Option<Result<Value, String>> {
    dispatch_question_board_command(ops, cmd, &args).await
}

#[tokio::test]
async fn each_command_routes_to_its_method_with_parsed_args() {
    let ops = FakeOperations::default();
    let list = run(&ops, "question_board_list", json!({})).await;
    assert_eq!(list, Some(Ok(json!({"questions": []}))));
    assert_eq!(ops.take(), ["list"]);

    let args = json!({"id": 4, "picked": ["a", "b"], "text": "why"});
    let answer = run(&ops, "question_board_answer", args).await;
    assert_eq!(answer, Some(Ok(json!({"ok": true}))));
    assert_eq!(ops.take(), [r#"answer:4:["a", "b"]:why"#]);

    let close = run(&ops, "question_board_close", json!({"id": 5})).await;
    assert_eq!(close, Some(Ok(json!({"ok": true}))));
    assert_eq!(ops.take(), ["close:5"]);

    let reopen = run(&ops, "question_board_reopen", json!({"id": 6})).await;
    assert_eq!(reopen, Some(Ok(json!({"ok": true}))));
    assert_eq!(ops.take(), ["reopen:6"]);
}

#[tokio::test]
async fn status_passes_the_value_through() {
    let ops = FakeOperations::default();
    let status = run(&ops, "question_board_status", json!({})).await;
    assert_eq!(
        status,
        Some(Ok(json!({
            "openCount": 3, "hasBlocking": true, "rooms": [
                {"roomKey": "439db738f9ae42e39c2a292e978450d0", "count": 2, "blocking": true}
            ]
        })))
    );
    assert_eq!(ops.take(), ["status"]);
}

#[tokio::test]
async fn bad_answer_args_are_errors_and_call_nothing() {
    let ops = FakeOperations::default();
    let missing_picked = json!({"id": 4, "text": "why"});
    let result = run(&ops, "question_board_answer", missing_picked).await;
    assert_eq!(
        result,
        Some(Err("Missing required field: picked".to_string()))
    );

    let string_id = json!({"id": "4", "picked": [], "text": "why"});
    let result = run(&ops, "question_board_answer", string_id).await;
    let error = result.unwrap().unwrap_err();
    assert!(error.starts_with("Invalid field id:"), "{error}");

    let result = run(&ops, "question_board_close", json!({"id": "x"})).await;
    assert!(matches!(result, Some(Err(_))));
    assert!(ops.take().is_empty());
}

#[tokio::test]
async fn unknown_command_is_not_owned() {
    let ops = FakeOperations::default();
    assert_eq!(run(&ops, "list_sessions", json!({})).await, None);
    assert!(ops.take().is_empty());
}

#[tokio::test]
async fn room_visibility_requires_both_typed_arguments() {
    let ops = FakeOperations::default();
    let cmd = "question_board_set_room_hidden";
    for hidden in [true, false] {
        let args = json!({"roomKey":"key","hidden":hidden});
        assert_eq!(run(&ops, cmd, args).await, Some(Ok(json!({"ok":true}))));
        assert_eq!(ops.take(), [format!("hide:key:{hidden}")]);
    }
    for args in [
        json!({"roomKey":"key"}),
        json!({"hidden":true}),
        json!({"roomKey":1,"hidden":true}),
        json!({"roomKey":"key","hidden":"false"}),
    ] {
        assert!(matches!(run(&ops, cmd, args).await, Some(Err(_))));
    }
    assert!(ops.take().is_empty());
}

#[tokio::test]
async fn view_changed_requires_both_names_and_accepts_empty_ones() {
    let ops = FakeOperations::default();
    let cmd = "question_board_view_changed";
    for (project, room) in [("Foo", "room-1-x"), ("Foo", ""), ("", "")] {
        let args = json!({"project": project, "room": room});
        assert_eq!(run(&ops, cmd, args).await, Some(Ok(json!({"ok": true}))));
        assert_eq!(ops.take(), [format!("view:{project}:{room}")]);
    }
    for (args, missing) in [
        (json!({"project": "Foo"}), "room"),
        (json!({"room": "room-1-x"}), "project"),
        (json!({"project": "Foo", "room": null}), "room"),
    ] {
        let error = format!("Missing required field: {missing}");
        assert_eq!(run(&ops, cmd, args).await, Some(Err(error)));
    }
    assert!(ops.take().is_empty());
}
