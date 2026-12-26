use super::*;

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
