use super::*;
use crate::pty::output::UI_HISTORY_REPLAY_PROLOGUE;
use crate::session::manager::SessionManager;

fn test_backend() -> LocalProcessBackend {
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let git_watcher = GitWatcher::new_headless_for_tests(session_mgr);
    let idle_detector = IdleDetector::new(|_| {}, |_| {});
    let output_senders: OutputSenderMap = Arc::new(Mutex::new(HashMap::new()));
    LocalProcessBackend::new(output_senders, idle_detector, git_watcher, None)
}

#[test]
fn local_backend_get_replay_snapshot_replays_64k_history_while_screen_snapshot_stays_viewport() {
    let backend = test_backend();
    let id = Uuid::new_v4();
    let token = backend
        .fanout
        .register_session_for_test(id, crate::session::profile::IdleTuning::DEFAULT, 24, 80)
        .expect("register test session");
    let session_id = id.to_string();
    for index in 0..60 {
        let line = format!("local-line-{index}\r\n");
        backend
            .fanout
            .handle_output(&token, &session_id, line.as_bytes());
    }

    // Positive control: `get_screen_snapshot` remains strictly viewport-only.
    let viewport = PtyBackend::get_screen_snapshot(&backend, id).expect("viewport snapshot");
    assert!(!viewport.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let viewport_text = String::from_utf8_lossy(&viewport.data);
    assert!(!viewport_text.contains("local-line-0\r\n"));

    // Mutation probe: deleting `LocalProcessBackend::get_replay_snapshot` falls back to
    // `get_screen_snapshot` and immediately fails both assertions below.
    let replay = PtyBackend::get_replay_snapshot(&backend, id).expect("replay snapshot");
    assert!(replay.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let replay_text = String::from_utf8_lossy(&replay.data);
    assert!(replay_text.contains("local-line-0\r\n"));
    assert!(replay_text.contains("local-line-59"));
    assert_eq!((replay.rows, replay.cols, replay.sequence), (24, 80, 60));
    assert!(backend.fanout.attached_labels_for_test(id).is_empty());
}
