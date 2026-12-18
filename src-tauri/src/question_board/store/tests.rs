use super::*;
use crate::question_board::Turn;

const OWNER: &str = "p:r/a";
const OTHER: &str = "p:r/ab";

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-08T10:00:00Z")
        .expect("fixed time")
        .with_timezone(&Utc)
}

fn owner() -> Owner {
    Owner {
        fqn: OWNER.to_string(),
        root: "/roots/a".to_string(),
    }
}

fn new_question(multiple: bool) -> NewQuestion {
    NewQuestion {
        question: " Which one? ".to_string(),
        level1: "Short context.".to_string(),
        level2: "Long context.".to_string(),
        options: vec![" yes ".to_string(), "no".to_string(), "maybe".to_string()],
        multiple,
        blocking: true,
    }
}

fn fixture() -> (tempfile::TempDir, QuestionStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = QuestionStore::open(dir.path().join("q.sqlite3")).expect("open store");
    (dir, store)
}

fn post(store: &QuestionStore, multiple: bool) -> i64 {
    store
        .post(&owner(), &new_question(multiple), now())
        .expect("post")
}

fn picks(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn wrong_state(id: i64, state: &'static str) -> QuestionBoardError {
    QuestionBoardError::WrongState { id, state }
}

fn schema_version(path: &std::path::Path) -> i64 {
    let conn = Connection::open(path).expect("raw open");
    conn.query_row("SELECT version FROM question_board_schema", [], |row| {
        row.get(0)
    })
    .expect("version")
}

#[test]
fn post_and_list_round_trip_with_camel_case_serde() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let list = store.list().expect("list");
    assert_eq!(list.len(), 1);
    let question = &list[0];
    assert_eq!(question.id, id);
    assert_eq!(question.owner_fqn, OWNER);
    assert_eq!(
        (question.project.as_str(), question.room.as_deref()),
        ("p", Some("r"))
    );
    assert_eq!(question.agent, "a");
    assert_eq!(question.question, "Which one?");
    assert_eq!(question.options, picks(&["yes", "no", "maybe"]));
    assert!(!question.multiple && question.blocking);
    assert_eq!(question.state, QuestionState::Open);
    assert_eq!(question.turn, Some(Turn::User));
    assert_eq!(question.created_at, "2026-12-08T10:00:00Z");
    assert_eq!(question.closed_at, None);
    let json = serde_json::to_value(question).expect("serialize");
    assert_eq!(json["ownerFqn"], OWNER);
    assert_eq!(json["createdAt"], "2026-12-08T10:00:00Z");
    assert_eq!(json["closedAt"], serde_json::Value::Null);
    assert_eq!(json["state"], "open");
    assert_eq!(json["turn"], "user");
    assert_eq!(json["messages"], serde_json::json!([]));
}

#[test]
fn reopening_the_file_keeps_rows_and_version_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("q.sqlite3");
    let first = QuestionStore::open(path.clone()).expect("open");
    let id = post(&first, false);
    drop(first);
    Connection::open(&path)
        .expect("v1")
        .execute_batch("DROP TABLE hidden_question_rooms")
        .expect("simulate older installation");
    let second = QuestionStore::open(path.clone()).expect("reopen");
    assert_eq!(second.list().expect("list")[0].id, id);
    drop(second);
    assert_eq!(schema_version(&path), 1);
}

#[test]
fn an_unknown_schema_version_fails_to_open() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("q.sqlite3");
    drop(QuestionStore::open(path.clone()).expect("open"));
    let conn = Connection::open(&path).expect("raw open");
    conn.execute("UPDATE question_board_schema SET version = 2", [])
        .expect("bump");
    drop(conn);
    let error = QuestionStore::open(path).err().expect("open must fail");
    let expected = "unsupported question board schema version 2".to_string();
    assert_eq!(error, QuestionBoardError::Storage(expected));
}

#[test]
fn open_in_a_missing_directory_is_a_storage_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("missing").join("q.sqlite3");
    let error = QuestionStore::open(path).err().expect("open must fail");
    assert!(matches!(error, QuestionBoardError::Storage(_)), "{error:?}");
}

#[test]
fn every_method_reports_not_found() {
    let (_dir, store) = fixture();
    let missing = QuestionBoardError::NotFound(999);
    assert_eq!(
        store.agent_reply(999, OWNER, "x", now()),
        Err(missing.clone())
    );
    assert_eq!(store.agent_close(999, OWNER, now()), Err(missing.clone()));
    assert_eq!(store.get_owned(999, OWNER).err(), Some(missing.clone()));
    assert_eq!(
        store.user_answer(999, &[], "x", now()).err(),
        Some(missing.clone())
    );
    assert_eq!(store.user_close(999, now()).err(), Some(missing.clone()));
    assert_eq!(store.reopen(999), Err(missing.clone()));
    assert_eq!(store.add_system(999, "x", now()), Err(missing));
}

#[test]
fn a_prefix_sharing_fqn_is_not_the_owner() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let foreign = QuestionBoardError::NotOwner(id);
    assert_eq!(
        store.agent_reply(id, OTHER, "x", now()),
        Err(foreign.clone())
    );
    assert_eq!(store.agent_close(id, OTHER, now()), Err(foreign.clone()));
    assert_eq!(store.get_owned(id, OTHER).err(), Some(foreign));
    assert_eq!(store.get_owned(id, OWNER).expect("owned").id, id);
    assert_eq!(store.agent_reply(id, OWNER, "x", now()), Ok(()));
    assert_eq!(store.agent_close(id, OWNER, now()), Ok(()));
}

#[test]
fn closed_questions_reject_writes_and_open_ones_reject_reopen() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    assert_eq!(store.reopen(id), Err(wrong_state(id, "open")));
    store.agent_close(id, OWNER, now()).expect("close");
    let closed = wrong_state(id, "closed-by-agent");
    assert_eq!(
        store.agent_reply(id, OWNER, "x", now()),
        Err(closed.clone())
    );
    assert_eq!(store.agent_close(id, OWNER, now()), Err(closed.clone()));
    assert_eq!(
        store.user_answer(id, &picks(&["yes"]), "", now()).err(),
        Some(closed.clone())
    );
    assert_eq!(store.user_close(id, now()).err(), Some(closed));
}

#[test]
fn user_answer_rejects_two_picks_on_single_choice_and_empty_answers() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let two = store.user_answer(id, &picks(&["yes", "no"]), "", now());
    assert!(
        matches!(two, Err(QuestionBoardError::Invalid(_))),
        "{two:?}"
    );
    let empty = store.user_answer(id, &[], "  ", now());
    let expected = "choose an option or write a text".to_string();
    assert_eq!(empty.err(), Some(QuestionBoardError::Invalid(expected)));
    let reply = store.agent_reply(id, OWNER, " \n", now());
    assert_eq!(
        reply,
        Err(QuestionBoardError::Invalid(
            "reply text is empty".to_string()
        ))
    );
}

#[test]
fn user_answer_accepts_a_pick_only_and_a_text_only_answer() {
    let (_dir, store) = fixture();
    let pick_only = post(&store, false);
    let answer = store.user_answer(pick_only, &picks(&["yes"]), "", now());
    assert!(answer.is_ok(), "{answer:?}");
    let text_only = post(&store, false);
    let answer = store.user_answer(text_only, &[], "my own answer", now());
    assert!(answer.is_ok(), "{answer:?}");
}

#[test]
fn user_close_then_reopen() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let pending = store.user_close(id, now()).expect("user close");
    assert_eq!(pending.target.owner_fqn, OWNER);
    assert_eq!(pending.target.owner_root, "/roots/a");
    assert_eq!(pending.target.agent, "a");
    let closed = store.get_owned(id, OWNER).expect("owned");
    assert_eq!(closed.state, QuestionState::ClosedByUser);
    assert_eq!(closed.closed_at.as_deref(), Some("2026-12-08T10:00:00Z"));
    assert_eq!(closed.turn, None);
    store.reopen(id).expect("reopen");
    let reopened = store.get_owned(id, OWNER).expect("owned");
    assert_eq!(reopened.state, QuestionState::Open);
    assert_eq!(reopened.closed_at, None);
}

#[test]
fn add_system_on_a_closed_question_keeps_the_turn() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    store.agent_close(id, OWNER, now()).expect("close");
    store
        .add_system(id, "delivery failed", now())
        .expect("system");
    let question = store.get_owned(id, OWNER).expect("owned");
    assert_eq!(question.turn, None);
    assert_eq!(question.messages.len(), 1);
    assert_eq!(question.messages[0].author, Author::System);
    assert_eq!(question.messages[0].text, "delivery failed");
}

#[test]
fn the_thread_and_the_open_count_follow_answers_and_replies() {
    let (_dir, store) = fixture();
    assert_eq!(store.open_count(), Ok(0));
    let id = post(&store, true);
    let other = post(&store, false);
    assert_eq!(store.open_count(), Ok(2));
    let pending = store
        .user_answer(id, &picks(&["yes", "no"]), " why ", now())
        .expect("answer");
    assert_eq!(pending.target.agent, "a");
    let answered = store.get_owned(id, OWNER).expect("owned");
    assert_eq!(answered.turn, Some(Turn::Agent));
    store.add_system(id, "notice sent", now()).expect("system");
    store
        .agent_reply(id, OWNER, " thanks ", now())
        .expect("reply");
    let thread = store.get_owned(id, OWNER).expect("owned");
    assert_eq!(thread.turn, Some(Turn::User));
    let authors: Vec<Author> = thread
        .messages
        .iter()
        .map(|message| message.author)
        .collect();
    assert_eq!(authors, [Author::User, Author::System, Author::Agent]);
    assert_eq!(thread.messages[0].picked, picks(&["yes", "no"]));
    assert_eq!(thread.messages[0].text, "why");
    assert_eq!(thread.messages[2].text, "thanks");
    store.user_close(other, now()).expect("close");
    assert_eq!(store.open_count(), Ok(1));
    let ids: Vec<i64> = store
        .list()
        .expect("list")
        .iter()
        .map(|question| question.id)
        .collect();
    assert_eq!(ids, [other, id]);
}

#[test]
fn two_posts_get_two_distinct_increasing_ids() {
    let (_dir, store) = fixture();
    let first = post(&store, false);
    let mut second_question = new_question(false);
    second_question.question = "Second question?".to_string();
    let second = store.post(&owner(), &second_question, now()).expect("post");
    assert!(first > 0 && second > first, "{first} then {second}");
    assert_eq!(
        store.get_owned(first, OWNER).expect("first").question,
        "Which one?"
    );
    assert_eq!(
        store.get_owned(second, OWNER).expect("second").question,
        "Second question?"
    );
}

#[test]
fn the_managed_state_exposes_the_store_or_its_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = QuestionStore::open(dir.path().join("q.sqlite3")).expect("open");
    let state = QuestionBoardState {
        store: Ok(Arc::new(store)),
    };
    assert_eq!(
        state
            .store
            .as_ref()
            .expect("store")
            .open_count()
            .expect("count"),
        0
    );
    let state = QuestionBoardState {
        store: Err("x".to_string()),
    };
    assert!(state.store.is_err());
}

fn only_pending(store: &QuestionStore) -> PendingNotice {
    let mut notices = store.pending_notices().expect("pending");
    assert_eq!(notices.len(), 1, "{notices:?}");
    notices.remove(0)
}

fn assert_pending(pending: &PendingNotice, id: i64, kind: NoticeKind) {
    assert_eq!(pending.question_id, id);
    assert_eq!(pending.kind, kind);
    assert_eq!(pending.target.owner_fqn, OWNER);
    assert_eq!(pending.target.agent, "a");
}

#[test]
fn user_answer_records_one_pending_answered_notice() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let returned = store
        .user_answer(id, &picks(&["yes"]), "", now())
        .expect("answer");
    let stored = only_pending(&store);
    assert_pending(&stored, id, NoticeKind::Answered);
    assert_eq!(returned, stored);
}

#[test]
fn user_close_records_one_pending_closed_notice() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let returned = store.user_close(id, now()).expect("user close");
    let stored = only_pending(&store);
    assert_pending(&stored, id, NoticeKind::ClosedByUser);
    assert_eq!(returned, stored);
}

#[test]
fn finish_notice_removes_the_row_and_adds_the_system_message() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let pending = store
        .user_answer(id, &picks(&["yes"]), "", now())
        .expect("answer");
    store
        .finish_notice(pending.id, id, "final", now())
        .expect("finish");
    assert_eq!(store.pending_notices(), Ok(Vec::new()));
    let thread = store.get_owned(id, OWNER).expect("owned");
    let last = thread.messages.last().expect("last message");
    assert_eq!(last.author, Author::System);
    assert_eq!(last.text, "final");
    store
        .finish_notice(pending.id, id, "final", now())
        .expect("finish again");
    let thread = store.get_owned(id, OWNER).expect("owned");
    let system = thread
        .messages
        .iter()
        .filter(|message| message.author == Author::System)
        .count();
    assert_eq!(system, 2);
    assert_eq!(store.pending_notices(), Ok(Vec::new()));
}

#[test]
fn pending_notices_survive_reopening_the_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("q.sqlite3");
    let store = QuestionStore::open(path.clone()).expect("open store");
    let id = post(&store, false);
    let pending = store
        .user_answer(id, &picks(&["yes"]), "", now())
        .expect("answer");
    drop(store);
    let reopened = QuestionStore::open(path).expect("reopen store");
    assert_eq!(reopened.pending_notices(), Ok(vec![pending]));
}

#[test]
fn existing_v1_file_gains_the_pending_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("q.sqlite3");
    let store = QuestionStore::open(path.clone()).expect("open store");
    let id = post(&store, false);
    drop(store);
    let conn = Connection::open(&path).expect("raw open");
    conn.execute_batch("DROP TABLE question_pending_notices")
        .expect("drop table");
    drop(conn);
    let store = QuestionStore::open(path.clone()).expect("reopen store");
    store
        .user_answer(id, &picks(&["yes"]), "", now())
        .expect("answer");
    assert_eq!(store.pending_notices().expect("pending").len(), 1);
    assert_eq!(schema_version(&path), 1);
}

#[test]
fn rejected_answer_records_no_pending_notice() {
    let (_dir, store) = fixture();
    let id = post(&store, false);
    let answer = store.user_answer(id, &picks(&["yes", "no"]), "", now());
    assert!(answer.is_err(), "{answer:?}");
    assert_eq!(store.pending_notices(), Ok(Vec::new()));
}

fn status_json(store: &QuestionStore) -> serde_json::Value {
    let status = store.status(&[], &[]).expect("status");
    let list = store.list().expect("list");
    let open = list.iter().filter(|q| q.state == QuestionState::Open);
    assert_eq!(store.open_count().unwrap(), open.clone().count() as u64);
    let pending = open.filter(|q| q.turn == Some(Turn::User)).count();
    assert_eq!(status.open_count, pending as u64);
    serde_json::to_value(status).unwrap()
}

fn post_at(store: &QuestionStore, fqn: &str, root: &str, blocking: bool) -> i64 {
    let owner = Owner {
        fqn: fqn.into(),
        root: root.into(),
    };
    let mut question = new_question(false);
    question.blocking = blocking;
    store.post(&owner, &question, now()).unwrap()
}

#[test]
fn status_groups_only_user_turns_by_full_room_path() {
    let (_dir, store) = fixture();
    let empty = serde_json::json!({"openCount": 0, "hasBlocking": false, "rooms": []});
    assert_eq!(status_json(&store), empty);
    let a = "439db738f9ae42e39c2a292e978450d0";
    let b = "7256ab22723fcc4b94f04fe896fbfb9f";
    let fqn = "Foo:room-1-x/a";
    let id = post_at(&store, fqn, "/a/Foo/.ac/room-1-x/__agent_a", true);
    let red = serde_json::json!({"roomKey": a, "count": 1, "blocking": true});
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 1, "hasBlocking": true, "rooms": [red]})
    );
    post_at(&store, fqn, "/b/Foo/.ac/room-1-x/__agent_a", false);
    let yellow = serde_json::json!({"roomKey": b, "count": 1, "blocking": false});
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
        serde_json::json!({"roomKey": a, "count": 2, "blocking": true}),
        yellow,
        serde_json::json!({"roomKey": c, "count": 1, "blocking": false}),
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
    *group = serde_json::json!({"roomKey": a, "count": 1, "blocking": false});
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

#[test]
fn status_matches_room_case_only_on_windows() {
    let (_dir, store) = fixture();
    post_at(
        &store,
        "Foo:room-1-Team/bob",
        "C:/Foo/.ac/room-1-Team/__agent_bob",
        true,
    );
    assert_eq!(
        status_json(&store),
        serde_json::json!({
            "openCount": 1, "hasBlocking": true, "rooms": [{
                "roomKey": "db3c7af2e448c3da9cd6bb0da3917498", "count": 1, "blocking": true
            }]
        })
    );
    let key = room_key("c:/foo/.ac/room-1-team/__agent_bob", "room-1-team").unwrap();
    store.set_room_hidden(&key, true).unwrap();
    assert!(store.status(&[], &[]).unwrap().rooms[0].hidden);
    let (_dir, store) = fixture();
    post_at(
        &store,
        "Foo:room-1-team/bob",
        "/Foo/.ac/room-1-Team/__agent_bob",
        true,
    );
    assert_eq!(
        status_json(&store),
        serde_json::json!({"openCount": 1, "hasBlocking": true, "rooms": []})
    );
}

#[test]
fn room_keys_normalize_only_platform_separators_and_ascii_case() {
    for (parent, key) in [
        ("/a/Foo/.ac/room-1-x", "439db738f9ae42e39c2a292e978450d0"),
        ("/b/Foo/.ac/room-1-x", "7256ab22723fcc4b94f04fe896fbfb9f"),
        (r"C:\ñ/.ac\\room-1-x", "8736c8ca76dbf934402f218e33171445"),
        (r"\\?\C:\ñ/.AC/ROOM-1-X", "8736c8ca76dbf934402f218e33171445"),
    ] {
        for agent in ["a", "b"] {
            let root = format!("{parent}/__agent_{agent}//");
            assert_eq!(room_key(&root, "room-1-x").as_deref(), Some(key));
        }
    }
    let key = |root| room_key(root, "r");
    let unc = key(r"\\Server\Share\Foo\.ac\r\__agent_a");
    assert!(unc.is_some());
    assert_eq!(unc, key("//?/UNC/server/share/foo/.ac/R/__agent_b"));
    assert_ne!(key("/Foo/.ac/r/__agent_a"), key("/foo/.ac/r/__agent_a"));
    assert_ne!(key(r"/a\b/.ac/r/__agent_a"), key("/a/b/.ac/r/__agent_a"));
    for bad in [
        "/.ac/r/__agent_a",
        "Foo/.ac/r/__agent_a",
        "/Foo/.ac/r/__agent_",
    ] {
        assert_eq!(key(bad), None);
    }
}

#[test]
fn status_propagates_storage_errors() {
    let (_dir, store) = fixture();
    store
        .write(|tx| {
            tx.execute("DROP TABLE question_messages", [])?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.status(&[], &[]),
        Err(QuestionBoardError::Storage(_))
    ));
}

#[test]
fn status_tracks_blocking_origin_only_during_user_turns() {
    let (_dir, store) = fixture();
    let empty = serde_json::json!({"openCount": 0, "hasBlocking": false, "rooms": []});
    assert_eq!(status_json(&store), empty);

    let root = "/a/Foo/.ac/room-1-x/__agent_a";
    let a = post_at(&store, "Foo:room-1-x/a", root, false);
    let room = serde_json::json!({
        "roomKey": room_key(root, "room-1-x").unwrap(), "count": 1, "blocking": false
    });
    let normal = serde_json::json!({"openCount": 1, "hasBlocking": false, "rooms": [room]});
    assert_eq!(status_json(&store), normal);

    let owner = "Foo/origin";
    let id = post_at(&store, owner, "/a/Foo/.ac/_agent_origin", true);
    let blocked = serde_json::json!({"openCount": 2, "hasBlocking": true, "rooms": [room]});
    assert_eq!(status_json(&store), blocked);
    store.user_answer(id, &[], "ok", now()).unwrap();
    assert_eq!(store.open_count().unwrap(), 2);
    assert_eq!(status_json(&store), normal);
    store.add_system(id, "notice", now()).unwrap();
    assert_eq!(status_json(&store), normal);
    store.user_close(id, now()).unwrap();
    assert_eq!(status_json(&store), normal);
    store.reopen(id).unwrap();
    assert_eq!(status_json(&store), normal);

    store.agent_reply(id, owner, "again", now()).unwrap();
    assert_eq!(status_json(&store), blocked);
    store.user_close(id, now()).unwrap();
    assert_eq!(status_json(&store), normal);
    store.reopen(id).unwrap();
    assert_eq!(status_json(&store), blocked);
    store.user_answer(a, &[], "ok", now()).unwrap();
    store.user_answer(id, &[], "done", now()).unwrap();
    assert_eq!(status_json(&store), empty);
}

#[test]
fn board_rows_keep_descending_root_pairs_and_owned_wire_format() {
    let (_dir, store) = fixture();
    let first = post(&store, false);
    let other = Owner {
        fqn: OTHER.into(),
        root: "/roots/ab".into(),
    };
    let last = store.post(&other, &new_question(false), now()).unwrap();
    let rows = store.list_with_roots().unwrap();
    assert_eq!(
        rows.iter()
            .map(|(q, root)| (q.id, root.as_str()))
            .collect::<Vec<_>>(),
        [(last, "/roots/ab"), (first, "/roots/a")]
    );
    let owned = store.get_owned(first, OWNER).unwrap();
    assert_eq!(rows[1].0, owned);
    assert_eq!(
        serde_json::to_value(owned).unwrap(),
        serde_json::json!({
            "id": 1, "ownerFqn": "p:r/a", "project": "p", "room": "r", "agent": "a",
            "question": "Which one?", "level1": "Short context.", "level2": "Long context.",
            "options": ["yes","no","maybe"], "multiple": false, "blocking": true,
            "state": "open", "turn": "user", "createdAt": "2026-12-08T10:00:00Z",
            "closedAt": null, "messages": []
        })
    );
    assert!(!serde_json::to_string(&store.list().unwrap())
        .unwrap()
        .contains("/roots/"));
}

#[test]
fn board_project_paths_share_the_room_hash_rules() {
    assert_eq!(path_key(r"C:\Foo"), path_key(r"\\?\c:\FOO"));
    assert_eq!(
        path_key(r"\\Server\Share\Foo"),
        path_key("//?/UNC/server/share/foo")
    );
    assert_ne!(path_key("/Foo"), path_key("/foo"));
    assert_ne!(path_key("/a/Foo"), path_key("/b/Foo"));
    assert_eq!(
        path_key("/a/Foo/.ac/room-1-x").unwrap(),
        "439db738f9ae42e39c2a292e978450d0"
    );
}

#[test]
fn board_archive_matches_whole_projects_and_valid_suffixes() {
    let paths = ["/a/Foo", r"C:\Work\Foo", r"\\Server\Share\Foo"].map(String::from);
    let archived = ArchivedProjects::new(&paths, &[], std::iter::empty());
    for root in [
        "/a/Foo/.ac/_agent_a",
        "/a/Foo/.ac/room-1/__agent_a",
        "/a/Foo/.ac/wg-old/__agent_b",
        r"c:\WORK/foo\.AC\ROOM-1\__AGENT_A",
        "//?/UNC/server/share/foo/.ac/_agent_a",
    ] {
        assert!(archived.excludes(root), "{root}");
    }
    for root in [
        "a/Foo/.ac/_agent_a",
        "/a/Foo/./.ac/_agent_a",
        "/a/Foo/.ac/_agent_a\0",
        "/a/Foo/.ac/_agent_",
        "/a/Foo/.ac/room-/__agent_a",
        "/a/Foo/.ac/wg-x/__agent_",
        "/a/Foo/other/_agent_a",
        "/a/foo/.ac/_agent_a",
        "/b/Foo/.ac/_agent_a",
        "/a/Foo/nested/.ac/_agent_a",
        "/a/Foobar/.ac/_agent_a",
    ] {
        assert!(!archived.excludes(root), "{root}");
    }
}

#[test]
fn board_archive_status_skips_blocking_and_preserves_history() {
    let (_tmp, store) = fixture();
    let a = "/a/foo/.ac/room-1/__agent_a";
    let b = "/b/foo/.ac/room-1/__agent_a";
    let post = |root, blocking| post_at(&store, "p:room-1/a", root, blocking);
    post(a, true);
    post(b, false);
    store
        .user_answer(post(b, true), &[], "done", now())
        .unwrap();
    store.user_close(post(b, true), now()).unwrap();
    let before = status_json(&store);
    assert_eq!(before["openCount"], 2);
    assert_eq!(before["hasBlocking"], true);
    let key = room_key(a, "room-1").unwrap();
    store.set_room_hidden(&key, true).unwrap();
    let paths = ["/a/foo".into(), "/b/foo".into()];
    let status = store.status(&paths[..1], &[]).unwrap();
    assert_eq!(status.open_count, 1);
    assert!(!status.has_blocking);
    assert_eq!(status.rooms.len(), 1);
    assert_eq!(status.rooms[0].room_key, room_key(b, "room-1").unwrap());
    assert!(!status.rooms[0].blocking);
    let empty = store.status(&paths, &[]).unwrap();
    assert_eq!(empty.open_count, 0);
    assert!(!empty.has_blocking && empty.rooms.is_empty());
    assert_eq!(store.list().unwrap().len(), 4);
    assert_eq!(store.open_count().unwrap(), 3);
    store.set_room_hidden(&key, false).unwrap();
    assert_eq!(status_json(&store), before);
}

#[test]
fn board_archive_resolves_only_distinct_unverified_native_owners() {
    #[cfg(unix)]
    let cases = [("/alias/foo", "/real/foo", "/real/foo", "/neighbor/foo")];
    #[cfg(windows)]
    let cases = [
        (
            r"C:\alias\foo",
            r"C:\real\foo",
            r"\\?\C:\real\foo",
            r"C:\neighbor\foo",
        ),
        (
            r"\\host\share\alias\foo",
            r"\\host\share\real\foo",
            r"\\?\UNC\host\share\real\foo",
            r"\\host\share\neighbor\foo",
        ),
    ];
    for (alias, real, canonical, neighbor) in cases {
        let roots = [
            format!("{alias}/.ac/room-one/__agent_a"),
            format!("{alias}/.ac/wg-two/__agent_b"),
            format!("{real}/.ac/_agent_a"),
            format!("{neighbor}/.ac/_agent_a"),
        ];
        for mode in ["valid", "repaired", "failed", "different", "empty", "chain"] {
            let mut calls = Vec::new();
            let mut resolve = |path: &Path| {
                calls.push(path.to_str().unwrap().to_owned());
                if path == Path::new(neighbor) {
                    return Ok(if mode == "chain" {
                        alias.into()
                    } else {
                        path.to_owned()
                    });
                }
                assert_eq!(path.to_str().unwrap(), alias);
                match mode {
                    "failed" => Err(std::io::Error::other("gone")),
                    "different" => Ok(PathBuf::from(neighbor)),
                    "repaired" => Ok(PathBuf::from(canonical)),
                    _ => panic!("unexpected resolution"),
                }
            };
            let registry = if mode == "empty" {
                vec![]
            } else {
                vec![real.into()]
            };
            let valid = matches!(mode, "valid" | "chain");
            let aliases = if valid { vec![alias.into()] } else { vec![] };
            let mut archived = ArchivedProjects::from_paths(&registry, &aliases, &mut resolve);
            archived.prepare(roots.iter().map(String::as_str), &mut resolve);
            let expected = match mode {
                "empty" => vec![],
                "valid" | "chain" => vec![neighbor],
                _ => vec![alias, neighbor],
            };
            assert_eq!(calls, expected);
            for root in &roots[..2] {
                assert_eq!(archived.excludes(root), valid || mode == "repaired");
            }
            assert_eq!(archived.excludes(&roots[2]), mode != "empty");
            assert!(!archived.excludes(&roots[3]));
        }
    }
}

#[cfg(unix)]
#[test]
fn board_archive_parent_components_use_disk_without_lexical_collapse() {
    let (tmp, store) = fixture();
    let base = tmp.path().canonicalize().unwrap().join("a");
    std::fs::create_dir_all(base.join("foo")).unwrap();
    let raw = base.join("x/../foo").to_str().unwrap().to_owned();
    let real = base.join("foo").to_str().unwrap().to_owned();
    let roots = [&raw, &real].map(|path| format!("{path}/.ac/_agent_a"));
    for root in &roots {
        post_at(&store, "foo/a", root, true);
    }
    let paths = [raw.clone(), raw.clone()];
    for exists in [false, true] {
        if exists {
            std::fs::create_dir(base.join("x")).unwrap();
        }
        let archived = ArchivedProjects::new(&paths, &[], roots.iter().map(String::as_str));
        assert!(archived.excludes(&roots[0]));
        assert_eq!(archived.excludes(&roots[1]), exists);
        assert_eq!(
            store.status(&paths, &[]).unwrap().open_count,
            u64::from(!exists)
        );
    }
    let mut calls = 0;
    let archived = ArchivedProjects::from_paths(&paths, &[], &mut |path| {
        calls += 1;
        assert_eq!(path.to_str(), Some(raw.as_str()));
        Ok("/b/foo".into())
    });
    assert_eq!(calls, 1);
    assert!(archived.excludes(&roots[0]));
    assert!(archived.excludes("/b/foo/.ac/_agent_a"));
    assert!(!archived.excludes(&roots[1]));
    let paths = [raw.clone(), "/c/x/../foo".into()];
    let archived = ArchivedProjects::from_paths(&paths, &[], &mut |path| {
        if path == Path::new(&raw) {
            Err(std::io::Error::other("missing"))
        } else {
            Ok("/c/foo".into())
        }
    });
    assert!(archived.excludes(&roots[0]));
    assert!(!archived.excludes(&roots[1]));
    assert!(archived.excludes("/c/foo/.ac/_agent_a"));
}

const ROOM_ROOT: &str = "/p/.ac/room-1/__agent_a";

fn room_post(store: &QuestionStore, root: &str) -> i64 {
    post_at(store, "p:room-1/a", root, true)
}

fn hidden(store: &QuestionStore, key: &str) -> bool {
    store.board_snapshot().unwrap().1.contains(key)
}

#[test]
fn hidden_room_expires_only_on_last_close_in_either_order() {
    for agent_last in [false, true] {
        let (dir, store) = fixture();
        let path = dir.path().join("q.sqlite3");
        let key = board_room_key(ROOM_ROOT, "room-1").expect("key");
        let first = room_post(&store, ROOM_ROOT);
        for flag in [true, true, false, false, true] {
            assert_eq!(store.set_room_hidden(&key, flag).unwrap(), 1);
            assert_eq!(hidden(&store, &key), flag);
        }
        store
            .write(|tx| {
                tx.execute("INSERT INTO hidden_question_rooms VALUES ('stale')", [])?;
                Ok(())
            })
            .unwrap();
        drop(store);
        let store = QuestionStore::open(path.clone()).expect("restart");
        assert!(hidden(&store, &key));
        assert!(!hidden(&store, "stale"));
        let second = room_post(&store, "/p/.ac/room-1/__agent_b");
        let status = store.status(&[], &[]).unwrap();
        assert_eq!((status.open_count, status.has_blocking), (0, false));
        let group = &status.rooms[0];
        assert!(group.hidden && !group.blocking && group.count == 2);
        room_post(&store, "/other/.ac/room-1/__agent_a");
        store
            .user_answer(second, &picks(&["yes"]), "", now())
            .expect("answer");
        if agent_last {
            store.user_close(first, now()).expect("user first");
        } else {
            store
                .agent_close(first, "p:room-1/a", now())
                .expect("agent first");
        }
        assert!(hidden(&store, &key));
        let status = store.status(&[], &[]).unwrap();
        assert!(status.has_blocking && status.open_count == 1 && status.rooms.len() == 1);
        if agent_last {
            store
                .agent_close(second, "p:room-1/a", now())
                .expect("agent last");
            store.reopen(second).expect("reopen");
        } else {
            store.user_close(second, now()).expect("user last");
            room_post(&store, ROOM_ROOT);
        }
        assert!(!hidden(&store, &key));
        drop(store);
        let store = QuestionStore::open(path).expect("restart");
        assert!(!hidden(&store, &key));
    }
}

#[test]
fn invalid_owners_cannot_keep_a_room_hidden() {
    let (_dir, store) = fixture();
    for root in [
        r"\\server\share\.ac\room-1\__agent_a",
        r"\\?\UNC\server\share\.ac\room-1\__agent_a",
        "/p/other/room-1/__agent_a",
        "/p/x/../.ac/room-1/__agent_a",
        "/.ac/room-1/__agent_a",
        "/p/.ac/room-1/__agent_",
        "/p/.ac/room-1/_agent_a",
        "/p\0/.ac/room-1/__agent_a",
        "C:/p/.ac/room-1/__AGENT_a",
        "C:/p/.ac/ROOM-1/__agent_a",
        "p/.ac/room-1/__agent_a",
    ] {
        assert_eq!(board_room_key(root, "room-1"), None);
        if !root.contains('\0') {
            room_post(&store, root);
        }
    }
    for room in ["room-", "wg-", "other"] {
        assert_eq!(
            board_room_key(&format!("/p/.ac/{room}/__agent_a"), room),
            None
        );
    }
    for root in [
        "/p/.ac/wg-old/__agent_a",
        "C:/p/.ac/wg-old/__agent_a",
        r"\\server\share\p\.ac\wg-old\__agent_a",
        r"\\?\UNC\server\share\p\.ac\wg-old\__agent_a",
    ] {
        let key = board_room_key(root, "wg-old");
        assert!(key.is_some());
        assert_eq!(key, room_key(root, "wg-old"));
    }
    assert!(store.write(open_room_keys).expect("keys").is_empty());
    let raw = room_key("/p/other/room-1/__agent_a", "room-1").unwrap();
    let before = status_json(&store);
    assert_eq!(before["hasBlocking"], true);
    for flag in [true, false] {
        let result = store.set_room_hidden(&raw, flag);
        assert!(matches!(result, Err(QuestionBoardError::Invalid(_))));
    }
    assert_eq!(status_json(&store), before);
    assert!(store.board_snapshot().unwrap().1.is_empty());
    let id = room_post(&store, ROOM_ROOT);
    let key = board_room_key(ROOM_ROOT, "room-1").expect("key");
    store.set_room_hidden(&key, true).unwrap();
    store.user_close(id, now()).expect("close");
    assert!(store.set_room_hidden(&key, true).is_err());
    assert!(!hidden(&store, &key));
}

#[test]
fn failed_expiration_rolls_back_close() {
    let (dir, store) = fixture();
    let id = room_post(&store, ROOM_ROOT);
    let key = board_room_key(ROOM_ROOT, "room-1").expect("key");
    store.set_room_hidden(&key, true).unwrap();
    store
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_delete AFTER DELETE ON hidden_question_rooms
             BEGIN SELECT RAISE(ABORT, 'forced'); END;",
            )?;
            Ok(())
        })
        .expect("trigger");
    assert!(store.set_room_hidden(&key, false).is_err());
    assert!(hidden(&store, &key));
    assert!(store.user_close(id, now()).is_err());
    drop(store);
    let store = QuestionStore::open(dir.path().join("q.sqlite3")).expect("restart");
    assert!(hidden(&store, &key));
    assert_eq!(store.list().expect("rows")[0].state, QuestionState::Open);
    assert!(store.pending_notices().expect("pending").is_empty());
}
