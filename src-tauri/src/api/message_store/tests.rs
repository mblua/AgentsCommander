mod compaction;
mod enqueue;
mod migration;
mod recovery;

use super::*;
use chrono::{DateTime, Utc};
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::Duration;
use uuid::Uuid;

#[test]
fn message_path_target_root_file_is_io() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    std::fs::write(&root, b"file").unwrap();
    assert!(matches!(
        PtyInputTargetGate::new(root),
        Err(MessageStoreError::Io(_))
    ));
}

#[test]
fn message_path_lock_directory_file_is_unsafe() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    std::fs::write(parent.join("pty-input-locks"), b"file").unwrap();
    assert!(crate::path_identity::verify_directory(parent).is_ok());
    let Err(error) = try_stripe_lock_at(parent, "v", false) else {
        panic!("a file in place of the lock directory must be refused");
    };
    assert!(matches!(error, MessageStoreError::UnsafePath(_)));
    assert_eq!(error.to_string(), "unsafe_store_path");
    let cause = std::error::Error::source(&error).expect("the error keeps its cause");
    assert_eq!(cause.to_string(), "not_a_directory");
}

#[test]
fn a_poisoned_lock_is_store_corrupt_and_keeps_its_cause() {
    let lock = std::sync::Mutex::new(());
    let poisoned = std::panic::catch_unwind(|| {
        let _guard = lock.lock().unwrap();
        panic!("poison the lock");
    });
    assert!(poisoned.is_err());
    let error = MessageStoreError::from(lock.lock().expect_err("the lock is poisoned"));
    assert_eq!(error.to_string(), "store_corrupt");
    let cause = std::error::Error::source(&error).expect("the error keeps its cause");
    assert!(cause.to_string().contains("poisoned"));
}

#[test]
fn an_unknown_stored_reason_code_names_its_column() {
    let error = super::rows::parse_reason_code(17, Some("no_such_code".to_string()))
        .expect_err("the code does not exist");
    assert!(matches!(
        error,
        rusqlite::Error::FromSqlConversionFailure(17, rusqlite::types::Type::Text, _)
    ));
}

#[test]
fn message_path_sqlite_wal_directory_is_unsafe() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join(DB_FILENAME);
    std::fs::create_dir(sqlite_sidecar_paths(&db)[0].clone()).unwrap();
    let error = verify_existing_sqlite_files(&db).expect_err("a directory is not a safe file");
    assert!(matches!(error, MessageStoreError::UnsafePath(_)));
    assert_eq!(error.to_string(), "unsafe_store_path");
    let cause = std::error::Error::source(&error).expect("the error keeps its cause");
    assert_eq!(cause.to_string(), "not_a_regular_file");
    assert!(crate::path_identity::verify_directory(temp.path()).is_ok());
    assert!(matches!(
        MessageStore::open(db.clone()),
        Err(MessageStoreError::UnsafePath(_))
    ));
    assert!(matches!(std::fs::symlink_metadata(&db),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound));
}

#[test]
fn message_path_store_parent_file_is_io() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("parent");
    std::fs::write(&parent, b"file").unwrap();
    assert!(matches!(
        MessageStore::open(parent.join(DB_FILENAME)),
        Err(MessageStoreError::Io(_))
    ));
}

#[test]
fn safe_diagnostic_classifies_causes_without_leaking_inner_text() {
    let busy = || {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            Some("canary-sql".into()),
        )
    };
    let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "canary");
    for (error, expected) in [
        (
            MessageStoreError::UnsafePath("not_empty".into()),
            ("unsafe_path", "not_empty"),
        ),
        (MessageStoreError::Io(denied), ("io", "permission_denied")),
        (
            MessageStoreError::Sqlite(busy()),
            ("sqlite", "database_busy"),
        ),
        (
            MessageStoreError::Sqlite(rusqlite::Error::InvalidQuery),
            ("sqlite", "invalid_query"),
        ),
        (
            MessageStoreError::StoreCorrupt(Box::new(busy())),
            ("store_corrupt", "database_busy"),
        ),
        (
            MessageStoreError::StoreCorrupt(Box::new(std::io::Error::other("canary-msg"))),
            ("store_corrupt", "corrupt"),
        ),
        (
            MessageStoreError::BlockingTask("canary-panic".into()),
            ("blocking_task", "join_failed"),
        ),
    ] {
        assert_eq!(error.safe_diagnostic(), expected);
    }
}

#[test]
fn stripe_lock_warn_throttle_suppresses_repeats_within_cooldown_window() {
    let throttle = super::locks::StripeLockWarnThrottle::default();
    let cooldown = super::locks::STRIPE_LOCK_WARN_COOLDOWN;
    let t0 = std::time::Instant::now();
    let not_empty = ("unsafe_path", "not_empty");
    let denied = ("io", "permission_denied");
    for (key, seconds, expected) in [
        (not_empty, 0, true),
        (denied, 1, true),
        (not_empty, 59, false),
        (denied, 59, false),
        (not_empty, 60, true),
    ] {
        let now = t0 + Duration::from_secs(seconds);
        assert_eq!(
            throttle.should_log_at(key, now, cooldown),
            expected,
            "{key:?} at {seconds}s"
        );
    }
}

/// The `[message-store]` lines of the log since `before`.
fn store_log_since(before: usize) -> Vec<String> {
    crate::logging::test_tee_snapshot()[before..]
        .iter()
        .filter(|line| line.contains("[message-store]"))
        .cloned()
        .collect()
}

fn count_warnings(lines: &[String], text: &str) -> usize {
    lines
        .iter()
        .filter(|line| line.starts_with("WARN ") && line.contains(text))
        .count()
}

fn assert_no_store_popup() {
    assert!(crate::logging::error_sink()
        .drain()
        .iter()
        .all(|entry| !entry.message.contains("[message-store]")));
}

fn assert_unsafe_lock(
    result: Result<Option<PtyInputStripeGuard>, MessageStoreError>,
    expected_cause: &str,
) {
    let Err(error) = result else {
        panic!("the lock must be refused");
    };
    assert_eq!(error.to_string(), "unsafe_store_path");
    let cause = std::error::Error::source(&error).expect("the error keeps its cause");
    assert_eq!(cause.to_string(), expected_cause);
}

fn target_gate_loop_warns_once_without_the_path() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("canary-secret-path-6269");
    let gate = PtyInputTargetGate::new(root.clone()).unwrap();
    drop(
        gate.try_target_lock("v")
            .unwrap()
            .expect("the lock is free"),
    );
    let mut locks = std::fs::read_dir(root.join("pty-input-locks")).unwrap();
    let lock = locks.next().unwrap().unwrap().path();
    assert!(locks.next().is_none());
    std::fs::write(lock, b"canary-lock-bytes").unwrap();

    crate::logging::error_sink().drain();
    let before = crate::logging::test_tee_snapshot().len();
    for _ in 0..20 {
        assert_unsafe_lock(gate.try_target_lock("v"), "not_empty");
    }
    let lines = store_log_since(before);
    let expected = "[message-store] stage=stripe_lock code=stripe_lock_failed \
        kind=unsafe_path detail=not_empty";
    assert_eq!(count_warnings(&lines, expected), 1);
    for canary in ["canary-secret-path-6269", "canary-lock-bytes"] {
        assert!(lines.iter().all(|line| !line.contains(canary)));
    }
    assert_no_store_popup();
}

fn store_operation_loop_warns_once() {
    let temp = tempfile::tempdir().unwrap();
    let store = MessageStore::open(temp.path().join(DB_FILENAME)).unwrap();
    std::fs::write(temp.path().join("pty-input-locks"), b"file").unwrap();

    let before = crate::logging::test_tee_snapshot().len();
    for index in 0..20 {
        assert_unsafe_lock(
            store.try_operation_lock(&format!("op-{index}")),
            "not_a_directory",
        );
    }
    let expected = "[message-store] stage=stripe_lock code=stripe_lock_failed \
        kind=unsafe_path detail=not_a_directory";
    assert_eq!(count_warnings(&store_log_since(before), expected), 1);
    store.close_for_test();
}

fn gate_constructor_warns_without_the_path() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("canary-gate-secret-6269");
    std::fs::write(&root, b"file").unwrap();

    let before = crate::logging::test_tee_snapshot().len();
    let error = PtyInputTargetGateState::for_root(root).gate.err();
    assert_eq!(error.as_deref(), Some("target_gate_unavailable"));
    let lines = store_log_since(before);
    let expected = "stage=target_gate_for_root code=target_gate_unavailable kind=io detail=";
    assert!(count_warnings(&lines, expected) > 0);
    assert!(lines
        .iter()
        .all(|line| !line.contains("canary-gate-secret-6269")));
    assert_no_store_popup();
}

#[tokio::test]
async fn store_failures_reach_the_log_once_and_without_private_text() {
    let _drain_guard = crate::logging::ERROR_SINK_TEST_DRAIN_LOCK.lock().await;
    crate::logging::test_install_logger();
    target_gate_loop_warns_once_without_the_path();
    store_operation_loop_warns_once();
    gate_constructor_warns_without_the_path();
}

/// Each of these errors quotes a private text, so its own message must not be in the log.
#[test]
fn an_error_with_private_text_logs_only_its_kind_and_detail() {
    const PRIVATE: &str = "canary-private-text-6269";
    const STAGE: &str = "private_text_test";
    let busy = || {
        let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY);
        rusqlite::Error::SqliteFailure(code, Some(PRIVATE.into()))
    };
    let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, PRIVATE);
    let errors = [
        MessageStoreError::Sqlite(busy()),
        MessageStoreError::Io(denied),
        MessageStoreError::BlockingTask(PRIVATE.into()),
        MessageStoreError::corrupt(busy()),
        MessageStoreError::corrupt(PRIVATE),
    ];
    crate::logging::test_install_logger();
    for error in &errors {
        assert!(format!("{error:?}").contains(PRIVATE));
        error.log_safe_diagnostic(STAGE, "private_text_code");
    }
    let lines: Vec<String> = store_log_since(0)
        .into_iter()
        .filter(|line| line.contains(STAGE))
        .collect();
    let expected = [
        "kind=sqlite detail=database_busy",
        "kind=io detail=permission_denied",
        "kind=blocking_task detail=join_failed",
        "kind=store_corrupt detail=database_busy",
        "kind=store_corrupt detail=corrupt",
    ]
    .map(|cause| {
        format!(
            "WARN agentscommander_lib::api::message_store::types [message-store] \
             stage={STAGE} code=private_text_code {cause}"
        )
    });
    assert_eq!(lines, expected);
}

fn store() -> MessageStore {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join(DB_FILENAME);
    let store = MessageStore::open(path).unwrap();
    #[expect(
        clippy::mem_forget,
        reason = "Keep this database directory alive for the returned MessageStore"
    )]
    std::mem::forget(dir);
    store
}

fn request(op: &str, body: &str) -> EnqueueRequest {
    EnqueueRequest {
        sender_fqn: "proj:wg-1/a".into(),
        target_fqn: "proj:wg-1/b".into(),
        op_id: op.into(),
        content_type: DEFAULT_CONTENT_TYPE.into(),
        body: body.into(),
        source_plane: "api_inline".into(),
        source_ref: None,
    }
}

fn pty_request(op_id: &str, text: &str) -> PtyInputEnqueueRequest {
    let now = Utc::now();
    PtyInputEnqueueRequest {
        injection_id: op_id.to_string(),
        sender_fqn: "proj:wg-1-team/lead".into(),
        target_fqn: "proj:wg-1-team/dev".into(),
        op_id: op_id.to_string(),
        nonce_sha256: sha256_hex(Uuid::new_v4().to_string().as_bytes()),
        request_fingerprint: sha256_hex(format!("request:{text}").as_bytes()),
        confirmation_tag: None,
        requested_agent_id: None,
        payload: text.as_bytes().to_vec(),
        source_plane: crate::phone::types::PtyInputSourcePlane::ContainerApi,
        sender_incarnation_fingerprint: "a".repeat(64),
        sender_identity_fingerprint: "b".repeat(64),
        target_identity_fingerprint: "c".repeat(64),
        authority_session_id: Uuid::new_v4().to_string(),
        authority_client_id: Some("client".into()),
        authority_client_generation: Some(Uuid::new_v4().to_string()),
        issued_at: crate::phone::types::canonical_pty_timestamp(now),
        expires_at: crate::phone::types::canonical_pty_timestamp(
            now + chrono::Duration::minutes(10),
        ),
    }
}

fn enqueue_claim_actuating(store: &MessageStore, sender_index: usize) -> (String, DateTime<Utc>) {
    let id = Uuid::new_v4().to_string();
    let mut request = pty_request(&id, "exact text");
    request.sender_fqn = format!("proj:wg-1-team/lead-{sender_index}");
    request.request_fingerprint =
        sha256_hex(format!("request:{sender_index}:{}", request.op_id).as_bytes());
    store.enqueue_pty_input(request).unwrap();
    let transition_at = Utc::now();
    store
        .claim_pty_input(
            crate::phone::types::PtyInputSourcePlane::ContainerApi,
            Some(&id),
            &format!("lease-{id}"),
            transition_at,
        )
        .unwrap()
        .unwrap();
    store
        .begin_pty_actuating(
            &id,
            &format!("lease-{id}"),
            &Uuid::new_v4().to_string(),
            "localProcess",
            transition_at,
        )
        .unwrap();
    (id, transition_at)
}
