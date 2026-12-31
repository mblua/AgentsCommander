//! The per-room part of `status`: which rooms it lists and the question text each one carries.
//! Also its totals per project.

use super::*;

#[test]
fn status_groups_only_user_turns_by_full_room_path() {
    let (_dir, store) = fixture();
    let empty = serde_json::json!({"openCount": 0, "hasBlocking": false, "rooms": []});
    assert_eq!(status_json(&store), empty);
    let a = "439db738f9ae42e39c2a292e978450d0";
    let b = "7256ab22723fcc4b94f04fe896fbfb9f";
    let fqn = "Foo:room-1-x/a";
    let id = post_at(&store, fqn, "/a/Foo/.ac/room-1-x/__agent_a", true);
    let red =
        serde_json::json!({"roomKey": a, "count": 1, "blocking": true, "question": "Which one?"});
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 1, "hasBlocking": true, "rooms": [red]})
    );
    post_at(&store, fqn, "/b/Foo/.ac/room-1-x/__agent_a", false);
    let yellow =
        serde_json::json!({"roomKey": b, "count": 1, "blocking": false, "question": "Which one?"});
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 2, "hasBlocking": true, "rooms": [red, yellow]})
    );
    post_at(
        &store,
        "Foo:room-1-x/b",
        "/a/Foo/.ac/room-1-x/__agent_b",
        false,
    );
    post_at(&store, "Foo/origin", "/a/Foo/.ac/_agent_origin", true);
    let other = "/a/Foo/.ac/room-2-y/__agent_c";
    post_at(&store, "Foo:room-2-y/c", other, false);
    let c = room_key(other, "room-2-y").unwrap();
    let mut rooms = vec![
        serde_json::json!({"roomKey": a, "count": 2, "blocking": true, "question": "Which one?"}),
        yellow,
        serde_json::json!({"roomKey": c, "count": 1, "blocking": false, "question": "Which one?"}),
    ];
    rooms.sort_by_key(|r| r["roomKey"].as_str().unwrap().to_owned());
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 5, "hasBlocking": true, "rooms": rooms})
    );
    store.user_answer(id, &[], "ok", now()).unwrap();
    store.add_system(id, "notice", now()).unwrap();
    assert_eq!(store.open_count().unwrap(), 5);
    let group = rooms.iter_mut().find(|r| r["roomKey"] == a).unwrap();
    *group =
        serde_json::json!({"roomKey": a, "count": 1, "blocking": false, "question": "Which one?"});
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 4, "hasBlocking": true, "rooms": rooms})
    );
    store.user_close(id, now()).unwrap();
    assert_eq!(status_json(&store)["openCount"], 4);
    store.reopen(id).unwrap();
    assert_eq!(status_json(&store)["openCount"], 4);
    store.agent_reply(id, fqn, "again", now()).unwrap();
    store.add_system(id, "notice", now()).unwrap();
    assert_eq!(status_json(&store)["openCount"], 5);
    store.agent_close(id, fqn, now()).unwrap();
    assert_eq!(status_json(&store)["openCount"], 4);
}

const ROOM_AGENT: &str = "Foo:room-1-x/a";
const ROOM_ROOT: &str = "/a/Foo/.ac/room-1-x/__agent_a";

fn ask(store: &QuestionStore, text: &str, blocking: bool) -> i64 {
    let owner = Owner {
        fqn: ROOM_AGENT.into(),
        root: ROOM_ROOT.into(),
    };
    let mut question = new_question(false);
    question.question = text.into();
    question.blocking = blocking;
    store.post(&owner, &question, now()).unwrap()
}

/// The `question` of the only room in `status`.
fn room_question(store: &QuestionStore) -> serde_json::Value {
    let status = status_json(store);
    let rooms = status["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 1);
    rooms[0]["question"].clone()
}

#[test]
fn a_blocking_question_wins_over_an_older_one() {
    let (_dir, store) = fixture();
    ask(&store, "older", false);
    ask(&store, "blocking", true);
    ask(&store, "newest", false);
    assert_eq!(room_question(&store), "blocking");
}

#[test]
fn the_oldest_question_wins_among_equals() {
    for blocking in [false, true] {
        let (_dir, store) = fixture();
        ask(&store, "first", blocking);
        ask(&store, "second", blocking);
        assert_eq!(room_question(&store), "first");
    }
}

#[test]
fn a_question_waiting_for_the_agent_is_never_the_text() {
    let (_dir, store) = fixture();
    let answered = ask(&store, "answered", true);
    ask(&store, "waiting", false);
    store.user_answer(answered, &[], "ok", now()).unwrap();
    assert_eq!(room_question(&store), "waiting");
    store
        .agent_reply(answered, ROOM_AGENT, "again", now())
        .unwrap();
    assert_eq!(room_question(&store), "answered");
}

#[test]
fn a_hidden_room_also_carries_the_blocking_question() {
    let (_dir, store) = fixture();
    ask(&store, "older", false);
    ask(&store, "blocking", true);
    let key = room_key(ROOM_ROOT, "room-1-x").unwrap();
    store.set_room_hidden(&key, true).unwrap();
    let status = serde_json::to_value(store.status(&[], &[]).unwrap()).unwrap();
    assert_eq!(
        status["rooms"],
        serde_json::json!([{
            "roomKey": key, "count": 2, "blocking": false, "question": "blocking", "hidden": true
        }])
    );
}

/// The `projects` of `status` when the projects in `archived` are archived.
fn projects(store: &QuestionStore, archived: &[String]) -> serde_json::Value {
    let status = store.status(archived, &[]).unwrap();
    serde_json::to_value(status).unwrap()["projects"].clone()
}

fn project(path: &str, count: u64, blocking: bool) -> serde_json::Value {
    let key = path_key(path).unwrap();
    serde_json::json!({"projectKey": key, "count": count, "blocking": blocking})
}

#[test]
fn a_project_counts_every_owner_that_waits_for_the_user() {
    let (_dir, store) = fixture();
    assert_eq!(projects(&store, &[]), serde_json::json!([]));
    let id = ask(&store, "blocking", true);
    for (fqn, root) in [
        ("Foo:room-2-y/b", "/a/Foo/.ac/room-2-y/__agent_b"),
        ("Foo/origin", "/a/Foo/.ac/_agent_origin"),
        // On Unix this room gives no key, because its case differs from the folder's.
        ("Foo:room-3-z/c", "/a/Foo/.ac/room-3-Z/__agent_c"),
    ] {
        post_at(&store, fqn, root, false);
    }
    let total = |count, blocking| {
        let expected = project("/a/Foo", count, blocking);
        assert_eq!(projects(&store, &[]), serde_json::json!([expected]));
    };
    total(4, true);
    store.user_answer(id, &[], "ok", now()).unwrap();
    total(3, false);
    store.agent_reply(id, ROOM_AGENT, "again", now()).unwrap();
    total(4, true);
    store.user_close(id, now()).unwrap();
    total(3, false);
    store.reopen(id).unwrap();
    total(4, true);
}

#[test]
fn a_project_leaves_out_hidden_rooms_and_same_named_projects() {
    let (_dir, store) = fixture();
    ask(&store, "hidden", true);
    let key = room_key(ROOM_ROOT, "room-1-x").unwrap();
    store.set_room_hidden(&key, true).unwrap();
    assert_eq!(projects(&store, &[]), serde_json::json!([]));
    let second = "/a/Foo/.ac/room-2-y/__agent_b";
    post_at(&store, "Foo:room-2-y/b", second, false);
    assert_eq!(
        projects(&store, &[]),
        serde_json::json!([project("/a/Foo", 1, false)])
    );
    store.set_room_hidden(&key, false).unwrap();
    let windows = r"C:\Work\Foo\.ac\room-1-x\__agent_a";
    post_at(&store, ROOM_AGENT, windows, false);
    let other = project("c:/work/foo", 1, false);
    let mut both = [project("/a/Foo", 2, true), other.clone()];
    both.sort_by_key(|p| p["projectKey"].as_str().unwrap().to_owned());
    assert_eq!(projects(&store, &[]), serde_json::json!(both));
    assert_eq!(
        projects(&store, &["/a/Foo".into()]),
        serde_json::json!([other])
    );
}
