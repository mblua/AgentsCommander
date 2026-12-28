use super::*;

use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;

use crate::telegram::codex_watcher::lock_global_diagnostic_files;
use crate::telegram::output::RecordingEvents;

const CID_A: &str = "11111111-1111-4111-8111-111111111111";
const CID_B: &str = "22222222-2222-4222-8222-222222222222";
const CID_C: &str = "33333333-3333-4333-8333-333333333333";

fn planner_response_value(content: Option<&str>, ts: &str) -> serde_json::Value {
    let mut obj = serde_json::json!({
        "type": "PLANNER_RESPONSE",
        "source": "MODEL",
        "status": "DONE",
        "created_at": ts,
        "thinking": "internal chain-of-thought that must never leak",
    });
    if let Some(text) = content {
        obj["content"] = serde_json::json!(text);
    }
    obj
}

fn planner_line(content: &str, ts: &str) -> String {
    planner_response_value(Some(content), ts).to_string()
}

fn append_line(path: &Path, line: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(f, "{line}").unwrap();
    f.sync_all().unwrap();
}

fn append_raw(path: &Path, raw: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(raw).unwrap();
    f.sync_all().unwrap();
}

fn set_mtime(path: &Path, mtime: SystemTime) {
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(FileTimes::new().set_modified(mtime))
        .unwrap();
}

fn write_history_line(data_dir: &Path, workspace: &str, cid: &str, ts_ms: i64) {
    let line = serde_json::json!({
        "workspace": workspace,
        "conversationId": cid,
        "timestamp": ts_ms,
    })
    .to_string();
    append_line(&data_dir.join("history.jsonl"), &line);
}

fn make_workspace() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    (dir, ws.to_string_lossy().to_string())
}

fn make_state(
    data_dir: &Path,
    cwd: &str,
    pin: Option<&str>,
    attach_time: DateTime<Utc>,
    with_target: bool,
) -> (AntigravityWatchState, Arc<RecordingEvents>) {
    let events = Arc::new(RecordingEvents::default());
    let network = OutboundNetwork::new_for_tests(4);
    let mut state = AntigravityWatchState::new(
        data_dir.to_path_buf(),
        cwd.to_string(),
        pin.map(str::to_owned),
        attach_time,
        network,
        None,
        "test-agy-session".to_string(),
        events.clone(),
    );
    if with_target {
        state.bot_target = Some(BotTarget {
            token: "12345:unit-test-token".to_string(),
            chat_id: 99,
        });
    }
    (state, events)
}

fn message_permits(network: &OutboundNetwork) -> usize {
    network
        .acquired_labels_for_tests()
        .iter()
        .filter(|label| **label == "telegram.send_message")
        .count()
}

const GLOBAL_DIAG_LOGS: [&str; 3] = ["telegram-bridge.log", "diag-raw.log", "diag-sent.log"];

fn file_byte_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

// ── 1. Sanitized agy 1.6.4 fixture extractor tests ──────────

#[test]
fn extractor_accepts_valid_agy_164_fixtures_and_drops_noise() {
    let ts = "2026-12-27T12:00:00.123Z";
    let simple = planner_response_value(Some("  Hello from agy!  "), ts).to_string();
    assert_eq!(
        extract_assistant_content(&simple).as_deref(),
        Some("Hello from agy!")
    );

    let mut with_tools = planner_response_value(Some("Checking files now."), ts);
    with_tools["tool_calls"] = serde_json::json!([{"id": "call_1", "name": "read_file"}]);
    let extracted_tools = extract_assistant_content(&with_tools.to_string()).unwrap();
    assert_eq!(extracted_tools, "Checking files now.");
    assert!(!extracted_tools.contains("chain-of-thought"));

    let long_utf8 = "caf\u{e9} \u{1f680} \u{65e5}\u{672c}\u{8a9e} ".repeat(500);
    assert!(long_utf8.chars().count() > 5000);
    let long_line = planner_line(&long_utf8, ts);
    assert_eq!(
        extract_assistant_content(&long_line).as_deref(),
        Some(long_utf8.trim())
    );

    let mut tools_only = planner_response_value(None, ts);
    tools_only["tool_calls"] = serde_json::json!([{"id": "call_2", "name": "run_command"}]);
    let thinking_only = planner_response_value(None, ts);

    let rejected = [
        tools_only.to_string(),
        thinking_only.to_string(),
        serde_json::json!({
            "type": "USER_INPUT", "source": "USER", "status": "DONE", "content": "hi"
        })
        .to_string(),
        serde_json::json!({
            "type": "GENERIC", "source": "SYSTEM", "status": "DONE", "content": "tool out"
        })
        .to_string(),
        serde_json::json!({
            "type": "SYSTEM_MESSAGE", "source": "SYSTEM", "status": "DONE", "content": "sys"
        })
        .to_string(),
        serde_json::json!({
            "type": "CHECKPOINT", "source": "SYSTEM", "status": "DONE", "content": "cp"
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "USER", "status": "DONE", "content": "x"
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "model", "status": "DONE", "content": "x"
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "RUNNING", "content": "x"
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "done", "content": "x"
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE", "content": " \n\t "
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE", "content": 42
        })
        .to_string(),
        serde_json::json!({
            "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE", "content": ["a"]
        })
        .to_string(),
        "not json at all".to_string(),
        "{\"type\":\"PLANNER_RESPONSE\", broken".to_string(),
    ];
    for sample in rejected {
        assert!(
            extract_assistant_content(&sample).is_none(),
            "must reject: {sample}"
        );
    }
}

// ── 2. Differential single-field fixture-mutation probe ───

#[test]
fn differential_single_field_mutation_probe_on_production_extractor() {
    let ts = "2026-12-27T12:00:00Z";
    let valid = planner_response_value(Some("assistant reply"), ts);
    assert_eq!(
        extract_assistant_content(&valid.to_string()).as_deref(),
        Some("assistant reply")
    );

    let guard_mutations: [(&str, Option<serde_json::Value>); 8] = [
        ("type", Some(serde_json::json!("USER_INPUT"))),
        ("type", None),
        ("source", Some(serde_json::json!("SYSTEM"))),
        ("source", None),
        ("status", Some(serde_json::json!("RUNNING"))),
        ("status", None),
        ("content", Some(serde_json::json!("   "))),
        ("content", None),
    ];
    for (field, replacement) in guard_mutations {
        let mut mutated = valid.clone();
        match replacement {
            Some(val) => {
                mutated[field] = val;
            }
            None => {
                mutated.as_object_mut().unwrap().remove(field);
            }
        }
        assert!(
            extract_assistant_content(&mutated.to_string()).is_none(),
            "mutating `{field}` must flip Some -> None"
        );
    }

    let bad_to_good = [
        (
            "USER_INPUT",
            serde_json::json!({
                "type": "USER_INPUT", "source": "MODEL", "status": "DONE", "content": "ok"
            }),
            vec![("type", serde_json::json!("PLANNER_RESPONSE"))],
        ),
        (
            "GENERIC",
            serde_json::json!({
                "type": "GENERIC", "source": "SYSTEM", "status": "DONE", "content": "ok"
            }),
            vec![
                ("type", serde_json::json!("PLANNER_RESPONSE")),
                ("source", serde_json::json!("MODEL")),
            ],
        ),
        (
            "status=RUNNING",
            serde_json::json!({
                "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "RUNNING", "content": "ok"
            }),
            vec![("status", serde_json::json!("DONE"))],
        ),
        (
            "source=SYSTEM",
            serde_json::json!({
                "type": "PLANNER_RESPONSE", "source": "SYSTEM", "status": "DONE", "content": "ok"
            }),
            vec![("source", serde_json::json!("MODEL"))],
        ),
        (
            "tools-only PLANNER_RESPONSE",
            serde_json::json!({
                "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
                "tool_calls": [{"id": "c1", "name": "read_file"}]
            }),
            vec![("content", serde_json::json!("progress note"))],
        ),
    ];
    for (label, mut fixture, fixes) in bad_to_good {
        assert!(
            extract_assistant_content(&fixture.to_string()).is_none(),
            "{label} must start as None"
        );
        for (k, v) in fixes {
            fixture[k] = v;
        }
        assert!(
            extract_assistant_content(&fixture.to_string()).is_some(),
            "fixing `{label}` must flip None -> Some"
        );
    }
}

// ── 3. Deterministic watcher-state & error-contract tests ─

#[test]
fn state_buffer_exact_payload_separation_utf8_and_none_guard() {
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();
    let ts = now.to_rfc3339();

    let transcript = transcript_full_path(dir.path(), CID_A);
    let long_utf8 = "hola-\u{e9}-\u{2705}-".repeat(600);
    assert!(long_utf8.chars().count() > 5000);
    append_line(
        &transcript,
        &serde_json::json!({
            "type": "USER_INPUT", "source": "USER", "status": "DONE",
            "created_at": ts, "content": "user prompt"
        })
        .to_string(),
    );
    append_line(&transcript, &planner_line("First reply", &ts));
    append_line(
        &transcript,
        &serde_json::json!({
            "type": "GENERIC", "source": "SYSTEM", "status": "DONE",
            "created_at": ts, "content": "tool stdout"
        })
        .to_string(),
    );
    let mut second = planner_response_value(Some(&long_utf8), &ts);
    second["tool_calls"] = serde_json::json!([{"id": "t1"}]);
    append_line(&transcript, &second.to_string());
    write_history_line(dir.path(), &ws_str, CID_A, now.timestamp_millis());

    let (mut state, _events) = make_state(dir.path(), &ws_str, None, now, true);
    state.rescan();
    state.read_current();
    assert_eq!(state.buffer, format!("First reply\n\n{}", long_utf8.trim()));
    assert!(!state.buffer.contains("chain-of-thought"));
    assert!(!state.buffer.contains("user prompt"));
    assert!(!state.buffer.contains("tool stdout"));

    // With bot_target == None, buffer stays empty across fresh bind and read_current.
    let (mut no_target, _) = make_state(dir.path(), &ws_str, None, now, false);
    no_target.rescan();
    no_target.read_current();
    assert!(no_target.buffer.is_empty());
}

#[test]
fn missing_history_waits_without_bridge_error_and_read_error_reports_event() {
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();

    let (mut state, events) = make_state(dir.path(), &ws_str, None, now, true);
    state.rescan();
    assert!(state.current_file.is_none());
    assert!(state.search_warned);
    assert!(events.0.lock().unwrap().is_empty());

    let transcript = transcript_full_path(dir.path(), CID_A);
    append_line(&transcript, &planner_line("bound", &now.to_rfc3339()));
    write_history_line(dir.path(), &ws_str, CID_A, now.timestamp_millis());
    state.rescan();
    assert_eq!(state.current_file.as_deref(), Some(transcript.as_path()));

    // Remove bound transcript before read_current() -> cross-platform I/O error.
    fs::remove_file(&transcript).unwrap();
    state.read_current();
    let recorded = events.0.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].0, "test-agy-session");
    assert!(
        recorded[0].1.starts_with("Antigravity JSONL read error: "),
        "unexpected error: {}",
        recorded[0].1
    );
    assert_eq!(recorded[0].2, None);
}

#[tokio::test]
async fn async_watch_task_sends_zero_permits_on_noise_and_sends_on_valid_reply() {
    let _logs = lock_global_diagnostic_files().await;
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();
    let ts = now.to_rfc3339();

    let transcript = transcript_full_path(dir.path(), CID_A);
    append_line(
        &transcript,
        &serde_json::json!({
            "type": "USER_INPUT", "source": "USER", "status": "DONE",
            "created_at": ts, "content": "hello"
        })
        .to_string(),
    );
    append_line(&transcript, &planner_response_value(None, &ts).to_string());
    write_history_line(dir.path(), &ws_str, CID_A, now.timestamp_millis());

    let events = Arc::new(RecordingEvents::default());
    let network = OutboundNetwork::new_for_tests(2);
    let cancel = CancellationToken::new();
    let target = BotTarget {
        token: "99999:secret-async-token".to_string(),
        chat_id: 77,
    };
    let (_dest_tx, dest_rx) = tokio::sync::watch::channel(Some(target));

    let task = spawn_watch_task(
        dir.path().to_path_buf(),
        ws_str,
        None,
        now,
        network.clone(),
        dest_rx,
        "async-agy-session".to_string(),
        cancel.clone(),
        events.clone(),
    );

    tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS * 3)).await;
    assert_eq!(
        message_permits(&network),
        0,
        "noise-only transcript must acquire zero send_message permits"
    );

    let live_ts = Utc::now().to_rfc3339();
    append_line(
        &transcript,
        &planner_line("Real assistant answer", &live_ts),
    );

    let deadline = Instant::now() + Duration::from_secs(15);
    while message_permits(&network) < 1 {
        assert!(Instant::now() < deadline, "expected telegram.send_message");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("watcher exits")
        .expect("watcher joins");
}

// ── 4. Discovery, pinning, rotation & timing tests ────────

#[test]
fn history_isolation_max_backfill_validation_and_shrink_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let ws_a = dir.path().join("ws-a");
    let ws_b = dir.path().join("ws-b");
    fs::create_dir_all(&ws_a).unwrap();
    fs::create_dir_all(&ws_b).unwrap();
    let ws_a_str = ws_a.to_string_lossy().to_string();
    let ws_b_str = ws_b.to_string_lossy().to_string();
    let now = Utc::now();

    write_history_line(dir.path(), &ws_a_str, &CID_A.to_uppercase(), 2000);
    write_history_line(dir.path(), &ws_a_str, CID_A, 1500); // out-of-order older backfill
    write_history_line(dir.path(), &ws_b_str, CID_B, 9000); // other workspace
    write_history_line(dir.path(), &ws_a_str, "../etc/passwd", 9999); // traversal
    write_history_line(dir.path(), &ws_a_str, "not-a-uuid", 9999);
    append_line(&dir.path().join("history.jsonl"), "{\"workspace\":123}");

    let (mut state, _) = make_state(dir.path(), &ws_a_str, None, now, false);
    state.refresh_history_index();
    assert_eq!(state.known_workspace_cids.len(), 1);
    assert_eq!(state.known_workspace_cids.get(CID_A), Some(&2000));

    // Growth updates monotonically to max.
    write_history_line(dir.path(), &ws_a_str, CID_A, 3500);
    state.refresh_history_index();
    assert_eq!(state.known_workspace_cids.get(CID_A), Some(&3500));

    // Shrink rebuilds map from 0 without retaining stale entries.
    let rebuilt = serde_json::json!({
        "workspace": ws_a_str, "conversationId": CID_C, "timestamp": 4000
    })
    .to_string();
    fs::write(dir.path().join("history.jsonl"), format!("{rebuilt}\n")).unwrap();
    state.refresh_history_index();
    assert_eq!(state.known_workspace_cids.len(), 1);
    assert_eq!(state.known_workspace_cids.get(CID_C), Some(&4000));

    // Pin entry validation rejects traversal and normalizes uppercase UUID.
    let (bad_pin, _) = make_state(dir.path(), &ws_a_str, Some("../escape"), now, false);
    assert!(bad_pin.pinned_conversation_id.is_none());
    let upper = format!("  {}  ", CID_B.to_uppercase());
    let (good_pin, _) = make_state(dir.path(), &ws_a_str, Some(&upper), now, false);
    assert_eq!(good_pin.pinned_conversation_id.as_deref(), Some(CID_B));
}

#[test]
fn cwd_normalization_and_non_symlink_canonicalization_fallback() {
    assert_eq!(normalize_windows_cwd(r"C:/Users/Dev///"), r"c:\users\dev");
    assert_eq!(normalize_windows_cwd(r"D:\"), r"d:\");
    assert_eq!(normalize_windows_cwd(r"\\\"), r"\");
    assert_eq!(normalize_unix_cwd("/home/Dev/Proj///"), "/home/Dev/Proj");
    assert_eq!(normalize_unix_cwd("///"), "/");

    let parent_a = tempfile::tempdir().unwrap();
    let parent_b = tempfile::tempdir().unwrap();
    let leaf_a = parent_a.path().join("project-leaf");
    let leaf_b = parent_b.path().join("project-leaf");
    fs::create_dir_all(&leaf_a).unwrap();
    fs::create_dir_all(&leaf_b).unwrap();

    let expected = leaf_a.to_string_lossy().to_string();
    let dot_variant = parent_a
        .path()
        .join(".")
        .join("project-leaf")
        .to_string_lossy()
        .to_string();
    assert_ne!(
        canonicalize_cwd_for_antigravity(&expected),
        canonicalize_cwd_for_antigravity(&dot_variant)
    );

    let (state, _) = make_state(parent_a.path(), &expected, None, Utc::now(), false);
    assert!(
        state.workspace_matches(&dot_variant),
        "dot-segment variant of same directory must match via canonical fallback"
    );
    assert!(
        !state.workspace_matches(&leaf_b.to_string_lossy()),
        "same leaf under a different parent directory must not match"
    );
}

#[test]
fn pinned_anti_hijack_holds_across_polls_and_rotates_after_post_attach_write() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    let ws_str = ws.to_string_lossy().to_string();

    let attach_time = Utc::now();
    let old_sys = SystemTime::from(attach_time - chrono::Duration::seconds(60));
    let pre_attach_recent_sys = SystemTime::from(attach_time - chrono::Duration::seconds(2));

    let path_old = transcript_full_path(dir.path(), CID_A);
    let path_newer = transcript_full_path(dir.path(), CID_B);
    append_line(
        &path_old,
        &planner_line(
            "old msg",
            &(attach_time - chrono::Duration::seconds(60)).to_rfc3339(),
        ),
    );
    append_line(
        &path_newer,
        &planner_line(
            "sibling pre-attach",
            &(attach_time - chrono::Duration::seconds(2)).to_rfc3339(),
        ),
    );
    set_mtime(&path_old, old_sys);
    set_mtime(&path_newer, pre_attach_recent_sys);

    write_history_line(
        dir.path(),
        &ws_str,
        CID_A,
        (attach_time - chrono::Duration::seconds(60)).timestamp_millis(),
    );
    write_history_line(
        dir.path(),
        &ws_str,
        CID_B,
        (attach_time - chrono::Duration::seconds(2)).timestamp_millis(),
    );

    let (mut state, _) = make_state(dir.path(), &ws_str, Some(CID_A), attach_time, true);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_A));
    assert!(state.pin_rotate_floor.is_some());

    // Multiple polls after ROTATION_STALE_SECS elapses: pre-attach sibling must NOT hijack.
    for _ in 0..3 {
        state.last_mtime_advance = Instant::now() - Duration::from_secs(ROTATION_STALE_SECS + 2);
        state.rescan();
        assert_eq!(state.current_cid.as_deref(), Some(CID_A));
    }

    // Post-attach /clear creates CID_C with fresh post-attach mtime and history ts.
    let post_ts = Utc::now() + chrono::Duration::seconds(2);
    let path_fresh = transcript_full_path(dir.path(), CID_C);
    append_line(
        &path_fresh,
        &planner_line("fresh clear", &post_ts.to_rfc3339()),
    );
    set_mtime(&path_fresh, SystemTime::from(post_ts));
    write_history_line(dir.path(), &ws_str, CID_C, post_ts.timestamp_millis());

    state.last_mtime_advance = Instant::now() - Duration::from_secs(ROTATION_STALE_SECS + 2);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_C));
    assert!(state.pin_rotate_floor.is_none());
}

#[test]
fn pinned_wait_deadline_falls_back_to_workspace_discovery() {
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();

    let fallback_path = transcript_full_path(dir.path(), CID_B);
    append_line(&fallback_path, &planner_line("fallback", &now.to_rfc3339()));
    write_history_line(dir.path(), &ws_str, CID_B, now.timestamp_millis());

    let (mut state, _) = make_state(dir.path(), &ws_str, Some(CID_A), now, false);
    state.rescan();
    assert!(state.current_file.is_none());
    state.rescan();
    assert!(state.current_file.is_none());

    state.pin_phase =
        PinPhase::Waiting(Instant::now() - Duration::from_secs(PINNED_ATTACH_WAIT_SECS + 1));
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_B));
    assert!(matches!(state.pin_phase, PinPhase::Done));
}

#[test]
fn fresh_large_file_reads_from_zero_and_resume_old_files_do_not_replay() {
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();
    let ts_now = now.to_rfc3339();

    // Fresh >64 KiB file at first bind reads from offset 0 (early + late replies both read).
    let path_a = transcript_full_path(dir.path(), CID_A);
    append_line(&path_a, &planner_line("early-reply", &ts_now));
    let filler = serde_json::json!({
        "type": "GENERIC", "source": "SYSTEM", "status": "DONE",
        "created_at": ts_now, "content": "x".repeat(70 * 1024)
    })
    .to_string();
    append_line(&path_a, &filler);
    append_line(&path_a, &planner_line("late-reply", &ts_now));
    assert!(fs::metadata(&path_a).unwrap().len() > PREAMBLE_MAX_BYTES);
    write_history_line(dir.path(), &ws_str, CID_A, now.timestamp_millis());

    let (mut state, _) = make_state(dir.path(), &ws_str, None, now, true);
    state.rescan();
    assert_eq!(state.file_offset, 0);
    state.read_current();
    assert_eq!(state.buffer, "early-reply\n\nlate-reply");
    state.buffer.clear();

    // Rotate (/clear) to a fresh >64 KiB file -> reads from offset 0 too.
    let path_b = transcript_full_path(dir.path(), CID_B);
    let ts_b = (now + chrono::Duration::seconds(2)).to_rfc3339();
    append_line(&path_b, &planner_line("clear-early", &ts_b));
    append_line(&path_b, &filler);
    append_line(&path_b, &planner_line("clear-late", &ts_b));
    set_mtime(
        &path_b,
        SystemTime::from(now + chrono::Duration::seconds(2)),
    );
    write_history_line(
        dir.path(),
        &ws_str,
        CID_B,
        (now + chrono::Duration::seconds(2)).timestamp_millis(),
    );
    state.last_mtime_advance = Instant::now() - Duration::from_secs(ROTATION_STALE_SECS + 2);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_B));
    assert_eq!(state.file_offset, 0);
    state.read_current();
    assert_eq!(state.buffer, "clear-early\n\nclear-late");
    state.buffer.clear();

    // Rotate (/resume) to an older conversation (>8s old) -> 0 replay of old history.
    let path_c = transcript_full_path(dir.path(), CID_C);
    let ts_old = (now - chrono::Duration::seconds(20)).to_rfc3339();
    append_line(&path_c, &planner_line("historical-reply", &ts_old));
    set_mtime(
        &path_c,
        SystemTime::from(now + chrono::Duration::seconds(5)),
    );
    write_history_line(
        dir.path(),
        &ws_str,
        CID_C,
        (now + chrono::Duration::seconds(5)).timestamp_millis(),
    );
    state.last_mtime_advance = Instant::now() - Duration::from_secs(ROTATION_STALE_SECS + 2);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_C));
    assert!(state.buffer.is_empty(), "old resumed reply must not replay");
    append_line(
        &path_c,
        &planner_line("new-after-resume", &Utc::now().to_rfc3339()),
    );
    state.read_current();
    assert_eq!(state.buffer, "new-after-resume");
    state.buffer.clear();

    // First-bind on a pre-attach conversation (>5s old) -> 0 replay of old history.
    let (mut pre_state, _) = make_state(
        dir.path(),
        &ws_str,
        Some(CID_C),
        now + chrono::Duration::seconds(30),
        true,
    );
    pre_state.rescan();
    assert!(pre_state.buffer.is_empty());
}

#[test]
fn rotate_resume_to_post_attach_conversation_older_than_8s_does_not_replay() {
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();
    let attach_time = now - chrono::Duration::seconds(60);

    // Initial conversation bound after attach (`first_bind == true`).
    let init_ts = attach_time + chrono::Duration::seconds(2);
    let path_a = transcript_full_path(dir.path(), CID_A);
    append_line(
        &path_a,
        &planner_line("initial-reply", &init_ts.to_rfc3339()),
    );
    set_mtime(&path_a, SystemTime::from(init_ts));
    write_history_line(dir.path(), &ws_str, CID_A, init_ts.timestamp_millis());

    let (mut state, _) = make_state(dir.path(), &ws_str, None, attach_time, true);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_A));
    state.read_current();
    state.buffer.clear();

    // Unseen conversation started POST-attach (> attach_time) AND >8s ago (< now - 8s).
    let post_attach_old = now - chrono::Duration::seconds(20);
    assert!(post_attach_old > attach_time);
    let path_b = transcript_full_path(dir.path(), CID_B);
    append_line(
        &path_b,
        &planner_line("old-post-attach-reply", &post_attach_old.to_rfc3339()),
    );
    set_mtime(&path_b, SystemTime::from(now));
    write_history_line(dir.path(), &ws_str, CID_B, now.timestamp_millis());

    state.last_mtime_advance = Instant::now() - Duration::from_secs(ROTATION_STALE_SECS + 2);
    state.rescan();
    assert_eq!(state.current_cid.as_deref(), Some(CID_B));
    assert!(state.file_offset > 0);
    assert_eq!(state.file_offset, fs::metadata(&path_b).unwrap().len());
    assert!(state.buffer.is_empty());

    append_line(
        &path_b,
        &planner_line("live-after-post-attach-resume", &Utc::now().to_rfc3339()),
    );
    state.read_current();
    assert_eq!(state.buffer, "live-after-post-attach-resume");
}

#[test]
fn clear_resume_roundtrip_lru_cap_64_partial_rewind_and_h2_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    let ws_str = ws.to_string_lossy().to_string();
    let now = Utc::now();
    let ts = now.to_rfc3339();

    let path_a = transcript_full_path(dir.path(), CID_A);
    let path_b = transcript_full_path(dir.path(), CID_B);
    append_line(&path_a, &planner_line("A1", &ts));
    let full_a2 = format!("{}\n", planner_line("A2-split", &ts));
    let split_at = full_a2.len() / 2;
    append_raw(&path_a, &full_a2.as_bytes()[..split_at]);
    append_line(&path_b, &planner_line("B1", &ts));

    let (mut state, _) = make_state(dir.path(), &ws_str, None, now, true);
    state.bind_file(&path_a, CID_A.to_string());
    state.read_current();
    assert_eq!(state.buffer, "A1");
    assert!(!state.line_remainder.is_empty());
    state.buffer.clear();

    // Switch away to B while A has an unterminated partial line.
    state.bind_file(&path_b, CID_B.to_string());
    state.read_current();
    assert_eq!(state.buffer, "B1");
    state.buffer.clear();

    // Complete line A2 on disk, then switch back to A -> extracts A2 once, never replays A1.
    append_raw(&path_a, &full_a2.as_bytes()[split_at..]);
    state.bind_file(&path_a, CID_A.to_string());
    state.read_current();
    assert_eq!(state.buffer, "A2-split");
    state.buffer.clear();

    // H2 truncation: shrink file A below file_offset -> silent skip to EOF, 0 replay.
    let truncated_line = format!("{}\n", planner_line("tiny", &ts));
    assert!((truncated_line.len() as u64) < state.file_offset);
    fs::write(&path_a, &truncated_line).unwrap();
    state.read_current();
    assert!(state.buffer.is_empty());
    assert_eq!(state.file_offset, truncated_line.len() as u64);

    // Deterministic cap-64 LRU: bind_file touches restored oldest entry before evicting f_1.
    let saved_a = state.file_offset;
    state.seen_file_offsets.clear();
    state.seen_touch_seq = 0;
    state.record_seen_offset(path_a.clone(), saved_a);
    for i in 1..MAX_SEEN_FILES {
        state.record_seen_offset(PathBuf::from(format!("f_{i}")), i as u64);
    }
    assert_eq!(state.seen_file_offsets.len(), MAX_SEEN_FILES);
    state.current_file = Some(PathBuf::from("f_64"));
    state.file_offset = 64;
    state.bind_file(&path_a, CID_A.to_string());
    assert_eq!(state.file_offset, saved_a);
    assert_eq!(state.seen_file_offsets.len(), MAX_SEEN_FILES);
    assert!(state.seen_file_offsets.contains_key(&path_a));
    assert!(!state.seen_file_offsets.contains_key(&PathBuf::from("f_1")));
    assert!(state.seen_file_offsets.contains_key(&PathBuf::from("f_64")));
}

#[test]
fn live_preamble_starts_match_raw_bytes_for_utf8_and_crlf_and_debug_redacts_token() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transcript_full.jsonl");
    let now = Utc::now();
    let bodies = ["first", "caf\u{e9} \u{2705} second", "third"];
    let mut raw = Vec::new();
    let mut expected_starts = Vec::new();
    let mut offset = 0u64;
    for (i, body) in bodies.iter().enumerate() {
        let ts = (now - chrono::Duration::milliseconds(100)).to_rfc3339();
        let line = planner_line(body, &ts);
        let bytes = if i == 1 {
            format!("{line}\r\n")
        } else {
            format!("{line}\n")
        };
        expected_starts.push(offset);
        offset += bytes.len() as u64;
        raw.extend_from_slice(bytes.as_bytes());
    }
    fs::write(&path, &raw).unwrap();

    let found = read_preamble_with_starts(&path, now).unwrap();
    assert_eq!(found.len(), bodies.len());
    for ((start, body), (exp_start, exp_body)) in
        found.iter().zip(expected_starts.iter().zip(bodies.iter()))
    {
        assert_eq!(start, exp_start);
        assert_eq!(body, exp_body);
        let slice = &raw[*start as usize..];
        let nl = slice.iter().position(|&b| b == b'\n').unwrap();
        let raw_line = String::from_utf8(slice[..nl].to_vec())
            .unwrap()
            .trim_end_matches('\r')
            .to_string();
        assert_eq!(
            extract_assistant_content(&raw_line).as_deref(),
            Some(*exp_body)
        );
    }

    let target = BotTarget {
        token: "123456:TOP_SECRET_BOT_TOKEN".to_string(),
        chat_id: 42,
    };
    let dbg = format!("{target:?}");
    assert!(dbg.contains("[REDACTED]"));
    assert!(dbg.contains("42"));
    assert!(!dbg.contains("TOP_SECRET_BOT_TOKEN"));
    assert!(!dbg.contains("123456"));
}

#[tokio::test]
async fn hot_attach_buffers_only_below_offset_and_detach_clears_buffer() {
    let _logs = lock_global_diagnostic_files().await;
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    let ws_str = ws.to_string_lossy().to_string();
    let now = Utc::now();
    let ts = (now - chrono::Duration::milliseconds(200)).to_rfc3339();

    let path = transcript_full_path(dir.path(), CID_A);
    let line1 = format!("{}\n", planner_line("already-consumed", &ts));
    let line2 = format!("{}\n", planner_line("unread-future", &ts));
    append_raw(&path, line1.as_bytes());
    let boundary = line1.len() as u64;
    append_raw(&path, line2.as_bytes());

    let (mut state, _) = make_state(dir.path(), &ws_str, None, now, false);
    state.current_file = Some(path);
    state.file_offset = boundary;

    state.destination_changed(Some(BotTarget {
        token: "123:attach".to_string(),
        chat_id: 7,
    }));
    assert_eq!(state.buffer, "already-consumed");
    assert!(state.logger.is_some());

    state.destination_changed(None);
    assert!(state.buffer.is_empty());
    assert!(state.logger.is_none());
    assert!(state.diag.is_none());
}

#[tokio::test]
async fn dest_none_watcher_never_truncates_global_diagnostic_logs() {
    let _logs = lock_global_diagnostic_files().await;
    let (dir, ws_str) = make_workspace();
    let now = Utc::now();
    let sid = format!("dest-none-agy-{}", uuid::Uuid::new_v4());

    let path = transcript_full_path(dir.path(), CID_A);
    append_line(
        &path,
        &planner_line("unobserved without bot", &now.to_rfc3339()),
    );
    write_history_line(dir.path(), &ws_str, CID_A, now.timestamp_millis());

    // Direct state proof: running the full poll/flush/detach/finish lifecycle
    // with bot_target == None never constructs BridgeLogger or DiagLogger.
    let (mut state, _) = make_state(dir.path(), &ws_str, None, now, false);
    assert!(state.logger.is_none() && state.diag.is_none());
    state.run_poll_cycle(Duration::ZERO).await;
    assert_eq!(state.current_file.as_deref(), Some(path.as_path()));
    assert!(state.file_offset > 0);
    state.destination_changed(None);
    state.finish().await;
    assert!(state.logger.is_none() && state.diag.is_none() && state.buffer.is_empty());

    // End-to-end spawn_watch_task proof safe under concurrent threads and nextest
    // processes: global logs must never shrink and our unique sid must not appear.
    let config_dir = crate::config::config_dir();
    let before_lens = config_dir
        .as_ref()
        .map(|d| GLOBAL_DIAG_LOGS.map(|name| file_byte_len(&d.join(name))));

    let events = Arc::new(RecordingEvents::default());
    let network = OutboundNetwork::new_for_tests(1);
    let cancel = CancellationToken::new();
    let (dest_tx, dest_rx) = tokio::sync::watch::channel(None);
    let task = spawn_watch_task(
        dir.path().to_path_buf(),
        ws_str,
        None,
        now,
        network.clone(),
        dest_rx,
        sid.clone(),
        cancel.clone(),
        events,
    );

    tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS * 3)).await;
    cancel.cancel();
    drop(dest_tx);
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("watcher exits")
        .expect("watcher joins");

    assert!(network.acquired_labels_for_tests().is_empty());
    if let (Some(cfg_dir), Some(before)) = (config_dir, before_lens) {
        for (name, before_len) in GLOBAL_DIAG_LOGS.into_iter().zip(before) {
            let log_path = cfg_dir.join(name);
            let after_len = file_byte_len(&log_path);
            assert!(
                after_len >= before_len,
                "{} truncated while dest is None (before={before_len}, after={after_len})",
                log_path.display()
            );
        }
        let bridge_path = cfg_dir.join(GLOBAL_DIAG_LOGS[0]);
        if let Ok(raw) = fs::read(&bridge_path) {
            assert!(
                !String::from_utf8_lossy(&raw).contains(&format!("sid={sid}")),
                "dest=None watcher wrote BridgeLogger entry for {sid}"
            );
        }
    }
}
