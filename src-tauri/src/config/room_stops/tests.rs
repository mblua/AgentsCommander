use super::*;

use std::sync::{Arc, Mutex};

const ROOM: &str = "/w/.ac/room-1-t";

fn store_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(ROOM_STOPS_FILE_NAME)
}

// Writes `rooms` as the whole store.
fn save(path: &Path, rooms: &[RoomStop]) {
    let wrote = update_in(path, |stored| {
        for room in rooms {
            stored.insert(replica_key(&room.path), room.clone());
        }
    });
    assert_eq!(wrote, Ok(true));
}

fn load_room(path: &Path, room: &str) -> RoomStop {
    load_in(path).unwrap()[&replica_key(room)].clone()
}

// A room whose agents were working since 1000.
fn busy_room() -> RoomStop {
    RoomStop {
        path: ROOM.to_string(),
        working: true,
        busy: vec![Uuid::from_u128(1)],
        marked_at: 1000,
        ..RoomStop::default()
    }
}

// A room that already stopped at `stopped_at`.
fn stopped_room(path: &str, stopped_at: i64) -> RoomStop {
    RoomStop {
        path: path.to_string(),
        marked_at: stopped_at,
        entry: Some(StopEntry {
            stopped_at,
            ..StopEntry::default()
        }),
        ..RoomStop::default()
    }
}

#[test]
fn stored_entries_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    let mut opened = stopped_room(ROOM, 1500);
    opened.entry.as_mut().unwrap().opened = true;
    let mut dismissed = stopped_room("/w/.ac/room-2-t", 2500);
    dismissed.entry.as_mut().unwrap().dismissed = true;
    save(&path, &[opened.clone(), dismissed.clone()]);

    assert_eq!(recover_in(&path, Some(9000)), Ok(false));

    assert_eq!(load_in(&path).unwrap().len(), 2);
    assert_eq!(load_room(&path, ROOM), opened);
    assert_eq!(load_room(&path, "/w/.ac/room-2-t"), dismissed);
}

#[test]
fn stored_document_has_the_agreed_shape() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    save(&path, &[busy_room()]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        serde_json::json!({ "schemaVersion": 1, "rooms": { ROOM: {
            "path": ROOM,
            "working": true,
            "busy": [Uuid::from_u128(1).to_string()],
            "markedAt": 1000,
            "idleAt": null,
            "entry": null,
        } } })
    );
}

#[test]
fn missing_fields_take_their_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    let doc = serde_json::json!({ "schemaVersion": 1, "rooms": { ROOM: { "path": ROOM,
        "entry": { "stoppedAt": 1500 } } } });
    std::fs::write(&path, doc.to_string()).unwrap();
    let mut expected = stopped_room(ROOM, 1500);
    expected.marked_at = 0;
    assert_eq!(load_room(&path, ROOM), expected);
}

#[test]
fn busy_room_was_closed_while_working_at_the_last_sign_of_life() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    let mut room = busy_room();
    room.entry = Some(StopEntry {
        stopped_at: 500,
        opened: true,
        dismissed: true,
        closed_while_working: false,
    });
    save(&path, &[room]);

    assert_eq!(recover_in(&path, Some(5000)), Ok(true));

    let mut expected = stopped_room(ROOM, 5000);
    expected.marked_at = 1000;
    expected.entry.as_mut().unwrap().closed_while_working = true;
    assert_eq!(load_room(&path, ROOM), expected);
}

#[test]
fn busy_room_without_a_later_sign_of_life_uses_its_mark() {
    for last_alive_ms in [None, Some(400)] {
        let dir = tempfile::tempdir().unwrap();
        let path = store_in(&dir);
        save(&path, &[busy_room()]);

        assert_eq!(recover_in(&path, last_alive_ms), Ok(true));

        let entry = load_room(&path, ROOM).entry.unwrap();
        assert_eq!(entry.stopped_at, 1000, "{last_alive_ms:?}");
        assert!(entry.closed_while_working, "{last_alive_ms:?}");
    }
}

#[test]
fn quiet_room_with_an_unconfirmed_stop_keeps_its_hour() {
    for (idle_at, stopped_at) in [(Some(800), 800), (None, 1000)] {
        let dir = tempfile::tempdir().unwrap();
        let path = store_in(&dir);
        let mut room = busy_room();
        room.busy.clear();
        room.idle_at = idle_at;
        save(&path, &[room]);

        assert_eq!(recover_in(&path, Some(5000)), Ok(true));

        let mut expected = stopped_room(ROOM, stopped_at);
        expected.marked_at = 1000;
        assert_eq!(load_room(&path, ROOM), expected, "{idle_at:?}");
    }
}

#[test]
fn second_recovery_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    save(&path, &[busy_room()]);
    assert_eq!(recover_in(&path, Some(5000)), Ok(true));
    let first = std::fs::read(&path).unwrap();

    assert_eq!(recover_in(&path, Some(9000)), Ok(false));

    assert_eq!(std::fs::read(&path).unwrap(), first);
}

#[test]
fn unusable_content_becomes_a_usable_empty_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    for bytes in [
        &b"not json"[..],
        b"",
        b"\xff\xfe",
        br#"{"schemaVersion": 2, "rooms": {}}"#,
        br#"{"schemaVersion": 1, "rooms": []}"#,
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(recover_in(&path, Some(5000)), Ok(true), "{bytes:?}");
        assert_eq!(load_in(&path), Ok(Rooms::new()), "{bytes:?}");
        save(&path, &[busy_room()]);
        assert_eq!(load_room(&path, ROOM), busy_room(), "{bytes:?}");
    }
}

#[test]
fn recovery_does_not_write_after_a_read_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    std::fs::create_dir(&path).unwrap();
    // The error must come from the read, not from a failed attempt to replace the store.
    let error = recover_in(&path, Some(5000)).unwrap_err();
    assert!(error.contains("cannot read"), "{error}");
    assert!(path.is_dir());
}

#[test]
fn missing_store_is_empty_and_is_not_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    assert_eq!(load_in(&path), Ok(Rooms::new()));
    assert_eq!(recover_in(&path, Some(5000)), Ok(false));
    assert_eq!(forget_under_in(&path, ROOM), Ok(false));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn load_reports_unusable_content_and_leaves_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    for bytes in [&b"not json"[..], br#"{"schemaVersion": 2, "rooms": {}}"#] {
        std::fs::write(&path, bytes).unwrap();
        assert!(load_in(&path).is_err());
        assert!(update_in(&path, Rooms::clear).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn update_without_changes_does_not_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    save(&path, &[busy_room()]);
    // Same content in another byte shape: a rewrite would restore the pretty one.
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let compact = doc.to_string();
    std::fs::write(&path, &compact).unwrap();

    assert_eq!(update_in(&path, |_| {}), Ok(false));

    assert_eq!(std::fs::read_to_string(&path).unwrap(), compact);
}

#[test]
fn forget_under_removes_only_that_room() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    save(
        &path,
        &[
            stopped_room("/w/.ac/room-1", 1),
            stopped_room("/w/.ac/room-1/nested", 2),
            stopped_room("/w/.ac/room-10", 3),
        ],
    );

    assert_eq!(forget_under_in(&path, "/w/.ac/room-1/"), Ok(true));

    let rooms = load_in(&path).unwrap();
    assert_eq!(rooms.keys().collect::<Vec<_>>(), ["/w/.ac/room-10"]);
    assert_eq!(forget_under_in(&path, ""), Ok(false));
    assert_eq!(load_in(&path).unwrap(), rooms);
}

const AGENT: &str = "/w/.ac/room-1-t/__agent_a";
const ID: Uuid = Uuid::from_u128(1);

// A worker over the store of `dir` whose `recent_touch` answers what the test sets.
fn worker_in(dir: &tempfile::TempDir) -> (RoomStopsWorker, Arc<Mutex<Option<bool>>>) {
    let touch = Arc::new(Mutex::new(None));
    let answer = Arc::clone(&touch);
    let worker = RoomStopsWorker::new(store_in(dir), 50, move |_| *answer.lock().unwrap());
    (worker, touch)
}

fn armed(id: Uuid, cwd: &str, at: i64) -> RoomMark {
    let cwd = cwd.to_string();
    RoomMark::Armed { id, cwd, at }
}

fn busy(own_write: bool, at: i64) -> RoomMark {
    let id = ID;
    RoomMark::Busy { id, own_write, at }
}

fn idle(own_write: bool, at: i64) -> RoomMark {
    let id = ID;
    RoomMark::Idle { id, own_write, at }
}

// Knows the session `ID` and leaves its room stopped at 200 with a confirmed entry.
fn confirm_stop(worker: &mut RoomStopsWorker) -> RoomStop {
    worker.receive(armed(ID, AGENT, 100));
    worker.receive(idle(false, 200));
    assert!(worker.step(200).is_some());
    let room = stopped_room(ROOM, 200);
    save(&worker.path, std::slice::from_ref(&room));
    room
}

// The confirmed room after it started to work again at `at`.
fn working_again(stopped: &RoomStop, at: i64) -> RoomStop {
    RoomStop {
        working: true,
        busy: vec![ID],
        marked_at: at,
        ..stopped.clone()
    }
}

// The confirmed room after it went quiet at `at`.
fn quiet_again(stopped: &RoomStop, at: i64) -> RoomStop {
    RoomStop {
        busy: Vec::new(),
        idle_at: Some(at),
        ..working_again(stopped, at)
    }
}

// Makes every write of the store fail, while reads keep working.
fn block_writes(path: &Path) -> PathBuf {
    let lock = path.with_file_name(format!(".{ROOM_STOPS_FILE_NAME}.lock"));
    if lock.is_file() {
        std::fs::remove_file(&lock).unwrap();
    }
    std::fs::create_dir(&lock).unwrap();
    lock
}

#[test]
fn a_message_starts_the_work_and_settles_the_doubt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    *touch.lock().unwrap() = Some(false);
    worker.receive(busy(true, 300));
    worker.receive(armed(ID, AGENT, 310));

    assert!(worker.doubts.is_empty());
    assert!(worker.step(400).is_some());
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 310));

    // A second message while it works moves the mark and does not repeat the session.
    worker.receive(armed(ID, AGENT, 500));
    assert!(worker.step(500).is_some());
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 500));
}

#[test]
fn activity_without_a_write_of_ours_is_work() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    *touch.lock().unwrap() = Some(true);
    worker.receive(busy(true, 290));
    worker.receive(busy(false, 300));
    assert!(worker.doubts.is_empty());
    assert!(worker.step(300).is_some());
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 300));

    worker.receive(busy(false, 400));
    assert_eq!(worker.step(400), None, "it was already busy");
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 300));
}

#[test]
fn activity_after_a_write_of_ours_waits_in_doubt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    *touch.lock().unwrap() = Some(true);
    worker.receive(busy(true, 300));
    assert_eq!(worker.step(300), None);
    assert_eq!(worker.doubts, HashSet::from([ID]));
    assert_eq!(load_room(&worker.path, ROOM), stopped);
}

#[test]
fn a_doubt_that_outlives_the_write_is_work_from_that_moment() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    *touch.lock().unwrap() = Some(false);
    worker.receive(busy(true, 300));
    assert!(worker.step(6400).is_some());
    assert!(worker.doubts.is_empty());
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 6400));
}

#[test]
fn a_doubt_without_a_marked_write_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    worker.receive(busy(true, 300));
    assert_eq!(worker.step(300), None);
    assert!(worker.doubts.is_empty());
    assert_eq!(load_room(&worker.path, ROOM), stopped);
}

#[test]
fn a_quiet_edge_ends_the_work_whoever_wrote_last() {
    for own_write in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut worker, _touch) = worker_in(&dir);
        let stopped = confirm_stop(&mut worker);
        worker.receive(busy(false, 300));
        worker.receive(idle(own_write, 400));
        assert!(worker.step(400).is_some());
        assert_eq!(
            load_room(&worker.path, ROOM),
            quiet_again(&stopped, 400),
            "{own_write}"
        );
    }
}

#[test]
fn a_quiet_edge_settles_the_doubt() {
    for own_write in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut worker, touch) = worker_in(&dir);
        let stopped = confirm_stop(&mut worker);
        *touch.lock().unwrap() = Some(true);
        worker.receive(busy(true, 300));
        worker.receive(idle(own_write, 400));
        assert!(worker.doubts.is_empty(), "{own_write}");
        // Only a quiet edge far from our last write ends real work.
        assert_eq!(worker.step(400).is_some(), !own_write);
        let expected = if own_write {
            stopped
        } else {
            quiet_again(&stopped, 400)
        };
        assert_eq!(load_room(&worker.path, ROOM), expected, "{own_write}");
    }
}

#[test]
fn a_session_without_messages_is_never_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    *touch.lock().unwrap() = Some(false);
    for mark in [
        busy(false, 1),
        idle(false, 2),
        busy(true, 3),
        idle(true, 4),
        busy(true, 5),
    ] {
        worker.receive(mark);
        assert_eq!(worker.step(9000), None);
    }
    assert!(!worker.path.exists());
}

#[test]
fn a_long_draft_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    *touch.lock().unwrap() = Some(true);
    worker.receive(busy(true, 1000));
    for tick in 1..=40 {
        assert_eq!(worker.step(1000 + tick * 500), None, "{tick}");
    }
    worker.receive(idle(true, 21_500));
    assert_eq!(worker.step(21_500), None);
    assert_eq!(load_room(&worker.path, ROOM), stopped);
}

#[test]
fn a_queued_quiet_edge_wins_over_an_expired_doubt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    let path = worker.path.clone();
    *touch.lock().unwrap() = Some(false);
    worker.receive(busy(true, 300));
    // The quiet edge is behind another mark: the thread must take the whole queue.
    let other = Uuid::from_u128(2);
    let (sender, marks) = channel();
    for mark in [
        armed(other, "/w/.ac/room-2-t/__agent_b", 390),
        idle(true, 400),
    ] {
        sender.send(Message::Mark(mark)).unwrap();
    }
    drop(sender);
    worker.run(&marks, |_| {});
    assert_eq!(load_room(&path, ROOM), stopped);
    assert_eq!(load_room(&path, "/w/.ac/room-2-t").busy, [other]);
}

#[test]
fn the_thread_records_an_expired_doubt_without_another_mark() {
    let patience = Duration::from_secs(20);
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    let touch = Arc::new(Mutex::new(Some(true)));
    let answer = Arc::clone(&touch);
    let (asked_tx, asked) = channel();
    let (published_tx, published) = channel();
    let handle = RoomStopsWorker::start(
        path.clone(),
        None,
        move |_| {
            let _ = asked_tx.send(());
            *answer.lock().unwrap()
        },
        move |content| {
            let _ = published_tx.send(content);
        },
    )
    .unwrap();
    handle.mark(armed(ID, AGENT, 100));
    handle.mark(idle(false, 200));
    while load_in(&path).unwrap().is_empty() || !load_room(&path, ROOM).busy.is_empty() {
        published.recv_timeout(patience).unwrap();
    }
    let stopped = stopped_room(ROOM, 200);
    save(&path, std::slice::from_ref(&stopped));

    handle.mark(busy(true, 300));
    asked.recv_timeout(patience).unwrap();
    assert_eq!(load_room(&path, ROOM), stopped);
    *touch.lock().unwrap() = Some(false);

    let content = loop {
        let content = published.recv_timeout(patience).unwrap();
        if content["rooms"][0]["entry"].is_object() {
            break content;
        }
    };
    assert_eq!(content["rooms"][0]["working"], true);
    assert_eq!(load_room(&path, ROOM).busy, [ID]);
}

#[test]
fn next_wait_depends_on_doubts_and_pending_marks() {
    let half_second = Some(Duration::from_millis(500));
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    assert_eq!(worker.next_wait(), None);
    worker.receive(armed(ID, AGENT, 100));
    assert_eq!(worker.next_wait(), Some(Duration::from_secs(5)));
    worker.receive(busy(true, 200));
    assert_eq!(worker.next_wait(), half_second);
    worker.pending.clear();
    assert_eq!(worker.next_wait(), half_second);
}

#[test]
fn a_failed_save_does_not_lose_a_resolved_doubt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    let lock = block_writes(&worker.path);
    *touch.lock().unwrap() = Some(false);
    worker.receive(busy(true, 300));
    assert_eq!(worker.step(6400), None);
    assert_eq!(load_room(&worker.path, ROOM), stopped);
    assert!(worker.doubts.is_empty());

    std::fs::remove_dir(lock).unwrap();
    assert!(worker.step(11_400).is_some());
    assert_eq!(load_room(&worker.path, ROOM), working_again(&stopped, 6400));
}

#[test]
fn marks_queued_before_the_thread_starts_keep_order_and_hour() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, _touch) = worker_in(&dir);
    let path = worker.path.clone();
    let (sender, marks) = channel();
    for mark in [armed(ID, AGENT, 100), idle(false, 200), busy(false, 300)] {
        sender.send(Message::Mark(mark)).unwrap();
    }
    drop(sender);
    worker.run(&marks, |_| {});
    let expected = RoomStop {
        path: ROOM.to_string(),
        working: true,
        busy: vec![ID],
        marked_at: 300,
        idle_at: Some(200),
        entry: None,
    };
    assert_eq!(load_room(&path, ROOM), expected);
}

#[test]
fn a_failed_save_is_retried_whole_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let lock = block_writes(&worker.path);
    worker.receive(armed(ID, AGENT, 100));
    worker.receive(idle(false, 200));
    worker.receive(busy(false, 300));
    assert_eq!(worker.step(1000), None);
    assert_eq!(load_in(&worker.path), Ok(Rooms::new()));
    std::fs::remove_dir(lock).unwrap();

    // An open doubt wakes the thread sooner, but the retry still waits.
    *touch.lock().unwrap() = Some(true);
    worker.doubts.insert(ID);
    assert_eq!(worker.step(5999), None);
    assert_eq!(load_in(&worker.path), Ok(Rooms::new()));

    assert!(worker.step(6000).is_some());
    let room = load_room(&worker.path, ROOM);
    assert_eq!((room.marked_at, room.idle_at), (300, Some(200)));
    assert_eq!(room.busy, [ID]);
    assert!(worker.pending.is_empty());
}

#[test]
fn a_new_mark_retries_a_failed_save_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    let lock = block_writes(&worker.path);
    worker.receive(armed(ID, AGENT, 100));
    assert_eq!(worker.step(1000), None);
    std::fs::remove_dir(lock).unwrap();
    worker.receive(idle(false, 1100));
    assert!(worker.step(1100).is_some());
    let room = load_room(&worker.path, ROOM);
    assert_eq!((room.busy, room.idle_at), (Vec::new(), Some(1100)));
}

#[test]
fn every_change_publishes_a_higher_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    worker.receive(armed(ID, AGENT, 300));
    let first = worker.step(300).unwrap();
    worker.receive(idle(false, 400));
    let second = worker.step(400).unwrap();
    let entry = serde_json::to_value(stopped.entry).unwrap();
    let expected = |revision: i64, marked_at: i64| {
        serde_json::json!({ "revision": revision, "rooms": [
            { "path": ROOM, "working": true, "markedAt": marked_at, "entry": entry },
        ] })
    };
    assert_eq!(first, expected(52, 300));
    assert_eq!(second, expected(53, 400));
}

#[test]
fn one_quiet_agent_leaves_the_other_working() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    let other = Uuid::from_u128(2);
    worker.receive(armed(ID, AGENT, 100));
    worker.receive(armed(other, "/w/.ac/room-1-t/__agent_b", 200));
    worker.receive(idle(false, 300));
    assert!(worker.step(300).is_some());
    assert_eq!(load_room(&worker.path, ROOM).busy, [other]);
}

#[test]
fn only_rooms_and_temp_rooms_are_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    let temp_room = dir.path().join("temp-room-tr01");
    let temp_room = temp_room.to_str().unwrap();
    let root_agent = dir.path().join("ac-root-agent");
    let folders = [
        root_agent.to_str().unwrap(),
        "/w/.ac/_agent_x",
        "/w/.ac/other/__agent_a",
        "/w/.ac/room-1-t/loose",
        "/w/.ac/wg-3-t/__agent_a",
        AGENT,
        temp_room,
    ];
    for (n, folder) in (1..).zip(folders) {
        worker.receive(armed(Uuid::from_u128(n), folder, 100));
    }
    assert!(worker.step(100).is_some());
    let rooms = load_in(&worker.path).unwrap();
    let mut paths: Vec<_> = rooms.values().map(|room| room.path.as_str()).collect();
    paths.sort_unstable();
    let mut expected = [ROOM, "/w/.ac/wg-3-t", temp_room];
    expected.sort_unstable();
    assert_eq!(paths, expected);
}

const OTHER: Uuid = Uuid::from_u128(2);

// A session as `SessionManager::list_sessions` returns it.
fn session(id: Uuid, cwd: &str, status: Value, waiting: bool) -> SessionInfo {
    serde_json::from_value(serde_json::json!({
        "id": id.to_string(), "name": "s", "shell": "sh", "shellArgs": [], "createdAt": "now",
        "workingDirectory": cwd, "status": status, "waitingForInput": waiting,
        "lastPrompt": null, "token": "t",
    }))
    .unwrap()
}

// Sessions of the room: the ones of `working` work; `closed` says that none is alive.
fn found(working: &[Uuid], closed: bool) -> RoomSessions {
    let working = working.to_vec();
    RoomSessions { working, closed }
}

#[test]
fn a_room_whose_only_session_exited_is_closed() {
    let exited = serde_json::json!({ "exited": 0 });
    let sessions = [session(ID, AGENT, exited, false)];
    assert_eq!(room_sessions(&sessions, ROOM), found(&[], true));
    assert_eq!(room_sessions(&[], ROOM), found(&[], true));
}

#[test]
fn sessions_of_a_room_with_a_similar_name_do_not_count() {
    let cwd = "/w/.ac/room-10/__agent_a";
    let sessions = [session(ID, cwd, "running".into(), false)];
    let of = |room| room_sessions(&sessions, room);
    assert_eq!(of("/w/.ac/room-1"), found(&[], true));
    assert_eq!(of("/w/.ac/room-10"), found(&[ID], false));
}

#[test]
fn only_the_session_that_does_not_wait_for_input_works() {
    let other = "/w/.ac/room-1-t/__agent_b";
    let sessions = [
        session(ID, AGENT, "running".into(), true),
        session(OTHER, other, "running".into(), false),
    ];
    // The room may arrive written in another way than in the session folder.
    for room in [ROOM, "/w/.ac/room-1-t/"] {
        assert_eq!(room_sessions(&sessions, room), found(&[OTHER], false));
    }
    assert_eq!(room_sessions(&sessions[..1], ROOM), found(&[], false));
}

#[test]
fn a_temp_room_finds_its_own_session() {
    let room = "/home/u/.agentscommander/temp-room-tr01";
    let sessions = [session(ID, room, "active".into(), false)];
    assert_eq!(room_sessions(&sessions, room), found(&[ID], false));
}

fn settle_request(marked_at: i64, viewed: bool, sessions: RoomSessions) -> RoomStopsRequest {
    RoomStopsRequest::Settle {
        path: ROOM.to_string(),
        marked_at,
        viewed,
        sessions,
    }
}

// Twenty minutes after the quiet edge of 800.
const LATER: i64 = 800 + 20 * 60 * 1000;

// The room `before` after asking at `LATER` to settle the mark of `marked_at`.
fn settled(before: &RoomStop, marked_at: i64, viewed: bool, sessions: RoomSessions) -> RoomStop {
    let mut rooms = Rooms::from([(replica_key(ROOM), before.clone())]);
    settle_request(marked_at, viewed, sessions).apply(&mut rooms, LATER);
    rooms[&replica_key(ROOM)].clone()
}

// `ROOM`, marked at 1000, after its stop at `stopped_at` was confirmed.
fn confirmed_room(stopped_at: i64, closed_while_working: bool) -> RoomStop {
    let mut room = stopped_room(ROOM, stopped_at);
    room.marked_at = 1000;
    room.entry.as_mut().unwrap().closed_while_working = closed_while_working;
    room
}

// `ROOM`, marked at 1000, quiet since `idle_at` and with an old entry the user dismissed.
fn quiet_room(idle_at: Option<i64>) -> RoomStop {
    let mut room = confirmed_room(500, true);
    let entry = room.entry.as_mut().unwrap();
    (entry.opened, entry.dismissed) = (true, true);
    (room.working, room.idle_at) = (true, idle_at);
    room
}

#[test]
fn settle_ignores_a_confirmed_room_and_an_old_mark() {
    for (before, marked_at) in [
        (confirmed_room(800, false), 1000),
        (quiet_room(Some(800)), 999),
        (quiet_room(Some(800)), 1001),
    ] {
        let after = settled(&before, marked_at, false, found(&[], true));
        assert_eq!(after, before, "{marked_at}");
    }
}

#[test]
fn settle_waits_for_a_session_that_still_works() {
    let mut before = busy_room();
    before.busy.push(OTHER);
    for viewed in [false, true] {
        let after = settled(&before, 1000, viewed, found(&[OTHER], false));
        assert_eq!(after, before, "{viewed}");
    }
    // Work of a session that the room does not have as busy does not hold the stop.
    let quiet = quiet_room(Some(800));
    let after = settled(&quiet, 1000, false, found(&[OTHER], false));
    assert_eq!(after, confirmed_room(800, false));
}

#[test]
fn settle_makes_a_clean_entry_with_the_real_hour_or_none_if_viewed() {
    let mut vanished = busy_room();
    vanished.idle_at = Some(800);
    let mut viewed = confirmed_room(800, false);
    viewed.entry = None;
    for (before, closed, expected) in [
        (quiet_room(Some(800)), false, confirmed_room(800, false)),
        (quiet_room(Some(800)), true, confirmed_room(800, false)),
        (quiet_room(None), false, confirmed_room(LATER, false)),
        // A busy session vanished: with another one alive, and without any.
        (vanished.clone(), false, confirmed_room(800, false)),
        (vanished, true, confirmed_room(LATER, true)),
    ] {
        let after = settled(&before, 1000, false, found(&[], closed));
        assert_eq!(after, expected, "{closed}");
        let after = settled(&before, 1000, true, found(&[], closed));
        assert_eq!(after, viewed, "{closed}");
    }
}

fn mark_request(path: &str, mark: EntryMark) -> RoomStopsRequest {
    let path = path.to_string();
    RoomStopsRequest::Mark { path, mark }
}

#[test]
fn marks_change_only_their_field_of_the_entry() {
    let mut rooms = Rooms::from([(replica_key(ROOM), stopped_room(ROOM, 200))]);
    for (mark, opened, dismissed) in [
        (EntryMark::Dismissed, false, true),
        (EntryMark::Opened, true, true),
        (EntryMark::Restored, true, false),
    ] {
        mark_request("/w/.ac/room-1-t/", mark).apply(&mut rooms, 9000);
        let mut expected = stopped_room(ROOM, 200);
        let entry = expected.entry.as_mut().unwrap();
        (entry.opened, entry.dismissed) = (opened, dismissed);
        assert_eq!(rooms[&replica_key(ROOM)], expected, "{mark:?}");
    }
}

#[test]
fn a_mark_without_an_entry_answers_the_list_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    save(&worker.path, &[busy_room()]);
    let list = worker.save(Some(&RoomStopsRequest::List), 9000);
    assert_eq!(list.as_ref().unwrap().0["rooms"][0]["path"], ROOM);
    for path in [ROOM, "/w/.ac/room-7"] {
        let answer = worker.save(Some(&mark_request(path, EntryMark::Opened)), 9000);
        assert_eq!(answer, list, "{path}");
    }
    assert_eq!(load_in(&worker.path).unwrap().len(), 1);
}

#[test]
fn a_dismissed_room_that_works_and_stops_again_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    confirm_stop(&mut worker);
    let dismiss = mark_request(ROOM, EntryMark::Dismissed);
    assert!(worker.save(Some(&dismiss), 250).unwrap().1);
    assert!(load_room(&worker.path, ROOM).entry.unwrap().dismissed);
    worker.receive(busy(false, 300));
    worker.receive(idle(false, 400));
    let settle = settle_request(400, false, found(&[], false));
    assert!(worker.save(Some(&settle), 900).unwrap().1);
    assert_eq!(load_room(&worker.path, ROOM), stopped_room(ROOM, 400));
}

#[test]
fn a_stop_refused_while_it_works_is_recorded_when_it_stops() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    worker.receive(armed(ID, AGENT, 100));
    let sessions = |waiting| room_sessions(&[session(ID, AGENT, "running".into(), waiting)], ROOM);
    let settle = settle_request(100, false, sessions(false));
    worker.save(Some(&settle), 200).unwrap();
    let room = load_room(&worker.path, ROOM);
    assert_eq!((room.busy, room.entry), (vec![ID], None));

    worker.receive(idle(false, 300));
    let settle = settle_request(300, false, sessions(true));
    assert!(worker.save(Some(&settle), 900).unwrap().1);
    assert_eq!(load_room(&worker.path, ROOM), stopped_room(ROOM, 300));
}

// Runs `worker` over `messages`; returns the answers and the events, each in order.
fn run_all(worker: RoomStopsWorker, messages: Vec<Message>) -> (Vec<Answer>, Vec<Value>) {
    let (sender, queue) = channel();
    let (reply, answers) = channel();
    for mut message in messages {
        if let Message::Request(_, answer) = &mut message {
            *answer = reply.clone();
        }
        sender.send(message).unwrap();
    }
    drop((sender, reply));
    let events = RefCell::new(Vec::new());
    worker.run(&queue, |content| events.borrow_mut().push(content));
    (answers.iter().collect(), events.into_inner())
}

fn ask(request: RoomStopsRequest) -> Message {
    Message::Request(request, channel().0)
}

#[test]
fn an_answer_includes_the_marks_queued_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, _touch) = worker_in(&dir);
    let messages = vec![
        Message::Mark(armed(ID, AGENT, 100)),
        ask(RoomStopsRequest::List),
        Message::Mark(idle(false, 200)),
        ask(settle_request(200, false, found(&[], false))),
        ask(RoomStopsRequest::List),
        Message::Mark(busy(false, 300)),
    ];
    let (answers, events) = run_all(worker, messages);
    let list = |revision: i64, working: bool, marked_at: i64, entry: Value| {
        serde_json::json!({ "revision": revision, "rooms": [
            { "path": ROOM, "working": working, "markedAt": marked_at, "entry": entry },
        ] })
    };
    let entry = serde_json::json!({ "stoppedAt": 200, "opened": false, "dismissed": false,
        "closedWhileWorking": false });
    let first = list(51, true, 100, Value::Null);
    // The mark of 200 and the request behind it are one write.
    let second = list(52, false, 200, entry.clone());
    let answers: Vec<_> = answers.into_iter().map(Result::unwrap).collect();
    assert_eq!(answers, [first.clone(), second.clone(), second.clone()]);
    // Only what changed is published, with the content of its answer.
    assert_eq!(events, [first, second, list(53, true, 300, entry)]);
}

#[test]
fn a_request_leaves_the_doubts_for_the_end_of_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, touch) = worker_in(&dir);
    let stopped = confirm_stop(&mut worker);
    let path = worker.path.clone();
    *touch.lock().unwrap() = Some(false);
    let messages = vec![
        Message::Mark(busy(true, 300)),
        ask(RoomStopsRequest::List),
        Message::Mark(idle(true, 400)),
    ];
    let (answers, events) = run_all(worker, messages);
    assert_eq!(answers[0].as_ref().unwrap()["rooms"][0]["working"], false);
    assert_eq!(events, Vec::<Value>::new());
    assert_eq!(load_room(&path, ROOM), stopped);
}

#[test]
fn an_unreadable_store_is_an_error_and_never_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, _touch) = worker_in(&dir);
    let path = worker.path.clone();
    std::fs::write(&path, "not json").unwrap();
    let messages = vec![
        ask(RoomStopsRequest::List),
        ask(mark_request(ROOM, EntryMark::Opened)),
    ];
    let (answers, events) = run_all(worker, messages);
    assert!(matches!(answers[..], [Err(_), Err(_)]), "{answers:?}");
    assert_eq!(events, Vec::<Value>::new());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
}

#[test]
fn a_failed_request_is_not_repeated_but_its_marks_are() {
    let dir = tempfile::tempdir().unwrap();
    let (mut worker, _touch) = worker_in(&dir);
    confirm_stop(&mut worker);
    let lock = block_writes(&worker.path);
    worker.receive(idle(false, 300));
    let dismiss = mark_request(ROOM, EntryMark::Dismissed);
    assert!(worker.save(Some(&dismiss), 1000).is_err());
    std::fs::remove_dir(lock).unwrap();
    assert_eq!(worker.step(5999), None);
    assert!(worker.step(6000).is_some());
    let room = load_room(&worker.path, ROOM);
    assert_eq!(room.idle_at, Some(300));
    assert!(!room.entry.unwrap().dismissed);
}

#[test]
fn the_handle_brings_the_answer_of_the_thread() {
    let dir = tempfile::tempdir().unwrap();
    let path = store_in(&dir);
    save(&path, &[stopped_room(ROOM, 200)]);
    let (published_tx, published) = channel();
    let publish = move |content| published_tx.send(content).unwrap();
    let handle = RoomStopsWorker::start(path, None, |_| None, publish).unwrap();
    let dismiss = mark_request(ROOM, EntryMark::Dismissed);
    let answer = handle.request(dismiss).unwrap();
    assert_eq!(answer["rooms"][0]["entry"]["dismissed"], true);
    let event = published.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(event, answer);
    let sender = channel().0;
    let without_worker = RoomStopsHandle(sender).request(RoomStopsRequest::List);
    assert_eq!(without_worker, Err(ROOM_STOPS_UNAVAILABLE.to_string()));
}
