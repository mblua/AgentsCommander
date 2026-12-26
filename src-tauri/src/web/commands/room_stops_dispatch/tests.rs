use std::sync::Mutex;

use serde_json::{json, Value};

use super::{dispatch_room_stops_command, BoxResult, EntryMark, RoomStopsOperations};

#[derive(Default)]
struct FakeOperations(Mutex<Vec<String>>);

impl FakeOperations {
    fn record(&self, call: String) -> BoxResult<'_> {
        self.0.lock().unwrap().push(call.clone());
        Box::pin(async move { Ok(json!(call)) })
    }
}

impl RoomStopsOperations for FakeOperations {
    fn room_stops_list(&self) -> BoxResult<'_> {
        self.record("list".into())
    }

    fn room_stops_mark(&self, path: String, mark: EntryMark) -> BoxResult<'_> {
        self.record(format!("{path}:{mark:?}"))
    }
}

// The answer of the dispatch, which must be what the only operation called returned.
async fn run(cmd: &str, args: Value) -> Option<Result<Value, String>> {
    let ops = FakeOperations::default();
    let answer = dispatch_room_stops_command(&ops, cmd, &args).await;
    let expected: Vec<Value> = answer.iter().flatten().cloned().collect();
    assert_eq!(json!(*ops.0.lock().unwrap()), json!(expected), "{cmd}");
    answer
}

#[tokio::test]
async fn list_and_every_mark_reach_their_operation() {
    let list = run("room_stops_list", json!({})).await;
    assert_eq!(list, Some(Ok(json!("list"))));
    for (mark, expected) in [
        ("opened", "/w/room-1:Opened"),
        ("dismissed", "/w/room-1:Dismissed"),
        ("restored", "/w/room-1:Restored"),
    ] {
        let args = json!({ "path": "/w/room-1", "mark": mark });
        let marked = run("room_stops_mark", args).await;
        assert_eq!(marked, Some(Ok(json!(expected))));
    }
}

#[tokio::test]
async fn an_unknown_mark_or_a_missing_argument_is_an_error() {
    for args in [
        json!({ "path": "/w/room-1", "mark": "closed" }),
        json!({ "path": "/w/room-1", "mark": "Opened" }),
        json!({ "path": "/w/room-1", "mark": null }),
        json!({ "path": "/w/room-1" }),
        json!({ "mark": "opened" }),
        json!({ "path": 1, "mark": "opened" }),
    ] {
        let answer = run("room_stops_mark", args.clone()).await;
        assert!(matches!(answer, Some(Err(_))), "{args}: {answer:?}");
    }
}

#[tokio::test]
async fn settle_is_not_served_to_the_web() {
    let args = json!({ "path": "/w/room-1", "markedAt": 1, "viewed": false });
    assert_eq!(run("room_stops_settle", args).await, None);
}
