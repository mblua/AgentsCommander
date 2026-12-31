use super::*;
use std::collections::HashMap;
use std::sync::{mpsc, Mutex, TryLockError};
use std::thread;
use std::time::Duration;

#[test]
fn request_file_parses_ready_and_inflight_names() {
    let id = Uuid::new_v4().to_string();
    let ready = RequestFile::from_path(Path::new(&format!("{id}.json"))).unwrap();
    assert_eq!(ready.request_id, id);
    matches!(ready.kind, RequestFileKind::Ready);

    let inflight = RequestFile::from_path(Path::new(&format!("{id}.inflight.json"))).unwrap();
    assert_eq!(inflight.request_id, id);
    matches!(inflight.kind, RequestFileKind::Inflight);

    assert!(RequestFile::from_path(Path::new("not-a-uuid.json")).is_none());
    assert!(RequestFile::from_path(Path::new(&format!("{id}.tmp"))).is_none());
}

#[test]
fn request_expiry_uses_optional_deadline() {
    let mut request = sample_request(Uuid::new_v4().to_string(), "target");
    request.expires_at_unix_ms = None;
    assert!(!request_expired(&request, 100));

    request.expires_at_unix_ms = Some(99);
    assert!(request_expired(&request, 100));

    request.expires_at_unix_ms = Some(101);
    assert!(!request_expired(&request, 100));
}

#[test]
fn complete_rejects_unknown_request_id() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    let response = UiAutomationResponse::minimal_error(
        &Uuid::new_v4().to_string(),
        "main",
        UiAutomationAction::Query,
        "target",
        "frontend_error",
        "frontend failed",
    );

    assert_eq!(
        state.complete("main", response).unwrap_err(),
        "unknown_request_id"
    );
}

#[test]
fn frontend_ready_registers_dynamic_caller_label() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    state.initialize_files().unwrap();

    state
        .mark_frontend_ready("resource-monitor", Some("resource-monitor"))
        .unwrap();

    let raw = fs::read_to_string(&state.inner.session_path).unwrap();
    let session: UiAutomationSession = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        session.window_labels,
        vec!["main".to_string(), "resource-monitor".to_string()]
    );
    assert_eq!(
        session.ready_window_labels,
        vec!["resource-monitor".to_string()]
    );
}

#[test]
fn live_window_sync_prunes_closed_dynamic_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    state.initialize_files().unwrap();
    state
        .mark_frontend_ready("resource-monitor", Some("resource-monitor"))
        .unwrap();

    state
        .sync_live_window_labels(vec!["main".to_string()])
        .unwrap();

    let raw = fs::read_to_string(&state.inner.session_path).unwrap();
    let session: UiAutomationSession = serde_json::from_str(&raw).unwrap();
    assert_eq!(session.window_labels, vec!["main".to_string()]);
    assert!(session.ready_window_labels.is_empty());
}

#[test]
fn complete_writes_completion_mismatch_response() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    fs::create_dir_all(state.requests_dir()).unwrap();
    fs::create_dir_all(state.responses_dir()).unwrap();

    let request_id = Uuid::new_v4().to_string();
    let request = sample_request(request_id.clone(), "expected");
    let response_path = state.response_path(&request_id);
    let inflight_path = state.inflight_path(&request_id);
    fs::write(&inflight_path, "{}").unwrap();
    state.inner.pending.lock().unwrap().insert(
        request_id.clone(),
        PendingRequest {
            request,
            response_path: response_path.clone(),
            inflight_path: inflight_path.clone(),
        },
    );

    let result = UiAutomationResponse {
        ok: true,
        request_id,
        window: "main".to_string(),
        action: UiAutomationAction::Query,
        selector: "different".to_string(),
        target: Some(json!({ "testId": "different" })),
        error: None,
        message: None,
        available: None,
        diagnostics: None,
        available_windows: None,
        timeout_ms: None,
        phase: None,
    };

    state.complete("main", result).unwrap();

    let raw = fs::read_to_string(response_path).unwrap();
    let written: UiAutomationResponse = serde_json::from_str(&raw).unwrap();
    assert!(!written.ok);
    assert_eq!(written.error.as_deref(), Some("completion_mismatch"));
    assert!(!inflight_path.exists());
}

#[test]
fn expire_pending_requests_writes_timeout_response() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    fs::create_dir_all(state.requests_dir()).unwrap();
    fs::create_dir_all(state.responses_dir()).unwrap();

    let request_id = Uuid::new_v4().to_string();
    let mut request = sample_request(request_id.clone(), "missing.target");
    request.expires_at_unix_ms = Some(now_unix_ms() - 1);
    let response_path = state.response_path(&request_id);
    let inflight_path = state.inflight_path(&request_id);
    fs::write(&inflight_path, "{}").unwrap();
    state.inner.pending.lock().unwrap().insert(
        request_id,
        PendingRequest {
            request,
            response_path: response_path.clone(),
            inflight_path: inflight_path.clone(),
        },
    );

    state.expire_pending_requests();

    let raw = fs::read_to_string(response_path).unwrap();
    let written: UiAutomationResponse = serde_json::from_str(&raw).unwrap();
    assert!(!written.ok);
    assert_eq!(written.error.as_deref(), Some("timeout"));
    assert!(!inflight_path.exists());
    assert!(state.inner.pending.lock().unwrap().is_empty());
}

#[test]
fn session_read_retries_transient_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(SESSION_FILE);
    let writer_path = path.clone();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = count.clone();
    let guard = SessionReadHookGuard::install(path.clone(), move || {
        observed.set(observed.get() + 1);
        write_json_atomic_new(&writer_path, &serde_json::json!({"ok": true})).unwrap_or_else(
            |error| panic!("publish session fixture {}: {error}", writer_path.display()),
        );
    });

    let result = read_session_file_with_retry(&path);
    assert!(
        result.is_ok(),
        "session reader must recover after observed NotFound: {result:?}"
    );
    assert_eq!(result.unwrap(), "{\"ok\":true}");
    assert_eq!(count.get(), 1);
    assert!(!path.with_extension("tmp").exists());
    drop(guard);
    tmp.close().expect("remove transient session fixture");
}

#[test]
fn session_read_not_found_exhausts_attempts() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(SESSION_FILE);
    let error = read_session_file_with_retry(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    tmp.close().expect("remove absent session fixture");
}

#[test]
fn session_read_invalid_utf8_is_not_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(SESSION_FILE);
    fs::write(&path, [0xff]).unwrap();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = count.clone();
    let guard = SessionReadHookGuard::install(path.clone(), move || {
        observed.set(observed.get() + 1);
    });
    let error = read_session_file_with_retry(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(count.get(), 0);
    drop(guard);
    tmp.close().expect("remove invalid UTF-8 session fixture");
}

#[test]
fn session_read_empty_success_is_not_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(SESSION_FILE);
    fs::write(&path, "").unwrap();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = count.clone();
    let guard = SessionReadHookGuard::install(path.clone(), move || {
        observed.set(observed.get() + 1);
    });
    assert_eq!(read_session_file_with_retry(&path).unwrap(), "");
    assert_eq!(count.get(), 0);
    drop(guard);
    tmp.close().expect("remove empty session fixture");
}

#[test]
fn initialization_failure_can_disable_state() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().to_path_buf());
    fs::create_dir_all(&state.inner.automation_dir).unwrap();
    fs::write(state.requests_dir(), "not a directory").unwrap();

    assert!(state.initialize_files().is_err());
    state.mark_unavailable();
    assert!(!state.enabled());
}

#[test]
fn cleanup_stale_automation_files_removes_request_and_response_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let automation_dir = tmp.path().join(UI_AUTOMATION_DIR);
    let requests_dir = automation_dir.join(REQUESTS_DIR);
    let responses_dir = automation_dir.join(RESPONSES_DIR);
    fs::create_dir_all(&requests_dir).unwrap();
    fs::create_dir_all(&responses_dir).unwrap();
    fs::write(requests_dir.join("stale.json"), "{}").unwrap();
    fs::write(responses_dir.join("stale.json"), "{}").unwrap();

    cleanup_stale_automation_files(&automation_dir).unwrap();

    assert!(!requests_dir.exists());
    assert!(!responses_dir.exists());
}

#[test]
fn timeout_phase_uses_ready_window_labels_for_inflight() {
    let tmp = tempfile::tempdir().unwrap();
    let request_path = tmp.path().join("request.json");
    let inflight_path = tmp.path().join("request.inflight.json");
    let session_path = tmp.path().join(SESSION_FILE);
    fs::write(&request_path, "{}").unwrap();
    assert_eq!(
        timeout_phase(&request_path, &inflight_path, &session_path, "main"),
        "awaiting_gui_poller"
    );

    fs::remove_file(&request_path).unwrap();
    fs::write(&inflight_path, "{}").unwrap();
    fs::write(
        &session_path,
        serde_json::to_string(&UiAutomationSession {
            pid: std::process::id(),
            token: "token".to_string(),
            exe_path: current_exe_path_string(),
            config_dir: tmp.path().to_string_lossy().into_owned(),
            window_labels: vec!["main".to_string()],
            ready_window_labels: vec![],
            started_at_unix_ms: 1,
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        timeout_phase(&request_path, &inflight_path, &session_path, "main"),
        "awaiting_frontend_ready"
    );

    fs::write(
        &session_path,
        serde_json::to_string(&UiAutomationSession {
            pid: std::process::id(),
            token: "token".to_string(),
            exe_path: current_exe_path_string(),
            config_dir: tmp.path().to_string_lossy().into_owned(),
            window_labels: vec!["main".to_string()],
            ready_window_labels: vec!["main".to_string()],
            started_at_unix_ms: 1,
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        timeout_phase(&request_path, &inflight_path, &session_path, "main"),
        "awaiting_frontend_response"
    );
}

#[test]
fn issue_3355_atomic_new_stage_collision() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("request.json");
    let stage = path.with_extension("tmp");
    fs::write(&stage, "stage sentinel").unwrap();
    let error = write_json_atomic_new(&path, &json!({"ok": true})).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&stage).unwrap(), "stage sentinel");
    assert!(!path.exists());
    fs::write(&path, "destination sentinel").unwrap();
    let error = write_json_atomic_new(&path, &json!({"ok": true})).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        error.to_string(),
        format!("destination already exists: {}", path.display())
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "destination sentinel");
    assert_eq!(fs::read_to_string(stage).unwrap(), "stage sentinel");
}

#[test]
fn issue_3355_atomic_new_and_replace_preserve_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("request.json");
    let value = json!({"text": "unicode λ", "ok": true});
    write_json_atomic_new(&path, &value).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        serde_json::to_vec(&value).unwrap()
    );
    assert!(!path.with_extension("tmp").exists());
    fs::write(
        path.with_extension("tmp"),
        "stale stage longer than replacement",
    )
    .unwrap();
    let replacement = json!({"n": 1});
    super::super::files::write_json_atomic_replace(&path, &replacement).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        serde_json::to_vec(&replacement).unwrap()
    );
    assert!(!path.with_extension("tmp").exists());
}

#[test]
fn issue_3355_atomic_serialize_error_keeps_stage() {
    struct Failing;
    impl serde::Serialize for Failing {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("intentional serialize failure"))
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("request.json");
    fs::write(&path, "original").unwrap();
    let error = super::super::files::write_json_atomic_replace(&path, &Failing).unwrap_err();
    assert!(error.to_string().contains("intentional serialize failure"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert_eq!(
        fs::read(path.with_extension("tmp")).unwrap(),
        Vec::<u8>::new()
    );
}

#[test]
fn issue_3355_retry_contract() {
    use super::super::files::retry_fs;
    let mut attempts = 0;
    retry_fs(|| {
        attempts += 1;
        if attempts == 8 {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "transient"))
        }
    })
    .unwrap();
    assert_eq!(attempts, 8);
    attempts = 0;
    let error = retry_fs(|| {
        attempts += 1;
        Err(io::Error::new(io::ErrorKind::InvalidInput, "permanent"))
    })
    .unwrap_err();
    assert_eq!(attempts, 1);
    assert_eq!(error.to_string(), "permanent");
    attempts = 0;
    let error = retry_fs(|| {
        attempts += 1;
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("attempt{attempts}"),
        ))
    })
    .unwrap_err();
    assert_eq!(attempts, 8);
    assert_eq!(error.to_string(), "attempt8");
}

#[test]
fn issue_3355_automation_ports_preserve_native_results() {
    use crate::filesystem::{directories as dirs, documents as docs};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("text");
    let error = |e: io::Error| (e.kind(), e.raw_os_error(), e.to_string());
    for text in ["", " \u{feff}λ\n", "plain"] {
        fs::write(&path, text).unwrap();
        assert_eq!(
            docs::read_ui_automation_text(&path).unwrap(),
            fs::read_to_string(&path).unwrap()
        );
    }
    fs::write(&path, [0xff]).unwrap();
    for bad in [
        path.clone(),
        tmp.path().join("missing"),
        tmp.path().to_path_buf(),
    ] {
        assert_eq!(
            error(docs::read_ui_automation_text(&bad).unwrap_err()),
            error(fs::read_to_string(&bad).unwrap_err())
        );
    }
    let directory = tmp.path().join("nested").join("directory");
    dirs::ensure_ui_automation_directory(&directory).unwrap();
    assert!(directory.is_dir());
    for p in [&directory, &path, &tmp.path().join("missing")] {
        assert_eq!(dirs::ui_automation_path_exists(p), p.exists());
    }
    assert_eq!(
        error(dirs::ensure_ui_automation_directory(&path).unwrap_err()),
        error(fs::create_dir_all(&path).unwrap_err())
    );
    let absent = tmp.path().join("absent");
    let destination = tmp.path().join("renamed");
    assert_eq!(
        error(docs::rename_ui_automation_file(&absent, &destination).unwrap_err()),
        error(fs::rename(&absent, &destination).unwrap_err())
    );
    assert_eq!(
        error(docs::remove_ui_automation_file(&absent).unwrap_err()),
        error(fs::remove_file(&absent).unwrap_err())
    );
    super::super::files::retry_remove_file(&absent).unwrap();
    super::super::files::retry_remove_dir_all(&absent).unwrap();
    docs::rename_ui_automation_file(&path, &destination).unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read(&destination).unwrap(), vec![0xff]);
    docs::remove_ui_automation_file(&destination).unwrap();
    assert!(!destination.exists());
    let resolved = directory.canonicalize().unwrap();
    assert!(resolved.starts_with(tmp.path().canonicalize().unwrap()));
    dirs::remove_ui_automation_directory(&resolved).unwrap();
    assert!(!directory.exists());
}

#[test]
fn wait_retryable_errors_are_only_startup_preflight_errors() {
    assert!(is_wait_retryable_error(&preflight_error(
        "automation_not_enabled",
        "not enabled",
        None
    )));
    assert!(is_wait_retryable_error(&preflight_error(
        "automation_session_missing",
        "missing",
        None
    )));
    for code in [
        "automation_filesystem_error",
        "automation_session_stale",
        "window_unavailable",
    ] {
        assert!(!is_wait_retryable_error(&preflight_error(code, "x", None)));
    }
    assert!(!is_wait_retryable_error(&json!({})));
}

#[test]
fn wait_timeout_error_keeps_diagnostic_and_adds_timeout_fields() {
    let error = preflight_error("automation_not_enabled", "not enabled", None);
    let timed_out = wait_timeout_error(error, 1234);
    assert_eq!(timed_out["ok"], false);
    assert_eq!(timed_out["error"], "automation_not_enabled");
    assert_eq!(timed_out["message"], "not enabled");
    assert_eq!(timed_out["timeoutMs"], 1234);
    assert_eq!(timed_out["phase"], "wait_startup_timeout");
}

#[test]
fn ui_automation_session_debug_redacts_token() {
    let session = UiAutomationSession {
        pid: 4637,
        token: "ui-secret-4637".to_string(),
        exe_path: "/app/ac-4637.exe".to_string(),
        config_dir: "/cfg".to_string(),
        window_labels: vec!["main".to_string()],
        ready_window_labels: Vec::new(),
        started_at_unix_ms: 0,
    };
    let out = format!("{session:?}");
    assert!(!out.contains("ui-secret-4637"));
    assert!(out.contains("[REDACTED]"));
    assert!(out.contains("ac-4637.exe"));
}

#[test]
fn ui_automation_request_debug_redacts_token() {
    let request = UiAutomationRequest {
        request_id: "req-4637".to_string(),
        token: "ui-req-secret-4637".to_string(),
        window: "main".to_string(),
        action: UiAutomationAction::Query,
        selector: "sel".to_string(),
        value: None,
        expires_at_unix_ms: None,
    };
    let out = format!("{request:?}");
    assert!(!out.contains("ui-req-secret-4637"));
    assert!(out.contains("[REDACTED]"));
    assert!(out.contains("req-4637"));
}

#[test]
fn complete_from_another_window_leaves_the_request_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().into());
    state.initialize_files().unwrap();
    let insert = |window: &str| {
        let request_id = Uuid::new_v4().to_string();
        let mut request = sample_request(request_id.clone(), "expected");
        request.window = window.into();
        let response_path = state.response_path(&request_id);
        let inflight_path = state.inflight_path(&request_id);
        fs::write(&inflight_path, "{}").unwrap();
        state.inner.pending.lock().unwrap().insert(
            request_id.clone(),
            PendingRequest {
                request,
                response_path,
                inflight_path,
            },
        );
        UiAutomationResponse {
            ok: true,
            request_id,
            window: window.into(),
            action: UiAutomationAction::Query,
            selector: "expected".into(),
            target: Some(json!({"testId":"expected"})),
            error: None,
            message: None,
            available: None,
            diagnostics: None,
            available_windows: None,
            timeout_ms: None,
            phase: None,
        }
    };
    let main = insert("main");
    let questions = insert("questions");
    assert_eq!(
        state.complete("questions", main.clone()).unwrap_err(),
        "unknown_request_id"
    );
    assert!(state.is_pending(&main.request_id));
    assert!(!state.response_path(&main.request_id).exists());
    for (caller, response) in [("main", main), ("questions", questions)] {
        let path = state.response_path(&response.request_id);
        state.complete(caller, response).unwrap();
        let written: UiAutomationResponse =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(written.ok);
    }
}

#[test]
fn questions_readiness_follows_the_live_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().into());
    state.initialize_files().unwrap();
    for extra in [
        None,
        Some("questions"),
        None,
        Some("questions"),
        Some("resource-monitor"),
    ] {
        let mut live = vec!["main".to_string()];
        live.extend(extra.map(str::to_owned));
        state.sync_live_window_labels(live.clone()).unwrap();
        let raw = fs::read(&state.inner.session_path).unwrap();
        let session: UiAutomationSession = serde_json::from_slice(&raw).unwrap();
        assert_eq!(session.window_labels, live);
        if extra == Some("questions") {
            assert_eq!(session.ready_window_labels, ["questions"]);
        } else {
            assert!(session.ready_window_labels.is_empty());
        }
    }
}

const GATE_TIMEOUT: Duration = Duration::from_secs(10);

struct Gate {
    _hook: ReplaceHookGuard,
    arrivals: mpsc::Receiver<String>,
    releases: HashMap<String, mpsc::Sender<()>>,
}

impl Gate {
    fn new(state: &UiAutomationState, paused: &[&str]) -> Self {
        let (send, arrivals) = mpsc::channel();
        let mut releases = HashMap::new();
        let mut waits = HashMap::new();
        for &name in paused {
            let (release, wait) = mpsc::channel();
            releases.insert(name.to_owned(), release);
            waits.insert(name.to_owned(), wait);
        }
        let waits = Mutex::new(waits);
        let path = state.inner.session_path.clone();
        let hook = ReplaceHookGuard::install(path, move || {
            let current = thread::current();
            let name = current.name().unwrap();
            send.send(name.to_owned()).unwrap();
            let wait = waits.lock().unwrap().remove(name);
            if let Some(wait) = wait {
                wait.recv_timeout(GATE_TIMEOUT).unwrap();
            }
        });
        Self {
            _hook: hook,
            arrivals,
            releases,
        }
    }

    fn release(&self, name: &str) {
        self.releases[name].send(()).unwrap();
    }
}

fn writer(state: &UiAutomationState, name: &'static str) -> thread::JoinHandle<()> {
    let state = state.clone();
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || match name {
            "ready" => state.mark_frontend_ready("main", None).unwrap(),
            "poll" => state
                .sync_live_window_labels(vec!["main".into(), "questions".into()])
                .unwrap(),
            _ => unreachable!(),
        })
        .unwrap()
}

#[test]
fn session_writer_holds_publication_lock_while_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().into());
    state.initialize_files().unwrap();
    let gate = Gate::new(&state, &["ready", "poll"]);
    for name in ["ready", "poll"] {
        let handle = writer(&state, name);
        assert_eq!(gate.arrivals.recv_timeout(GATE_TIMEOUT).unwrap(), name);
        let held = matches!(
            state.inner.publication.try_lock(),
            Err(TryLockError::WouldBlock)
        );
        gate.release(name);
        handle.join().unwrap();
        assert!(held, "{name} did not hold the publication lock");
    }
}

fn read(state: &UiAutomationState) -> UiAutomationSession {
    serde_json::from_slice(&fs::read(&state.inner.session_path).unwrap()).unwrap()
}

fn check_publication_order(first: &'static str, second: &'static str) {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().into());
    state.initialize_files().unwrap();
    if first == "ready" {
        state.sync_live_window_labels(vec!["main".into()]).unwrap();
    }
    let gate = Gate::new(&state, &[first]);
    let paused = writer(&state, first);
    assert_eq!(gate.arrivals.recv_timeout(GATE_TIMEOUT).unwrap(), first);
    let serialized = match state.inner.publication.try_lock() {
        Ok(_) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Poisoned(_)) => panic!("publication lock poisoned"),
    };
    let other = writer(&state, second);
    if serialized {
        gate.release(first);
        paused.join().unwrap();
        other.join().unwrap();
    } else {
        // Negative control: make the older snapshot land last.
        let arrived = gate
            .arrivals
            .recv_timeout(GATE_TIMEOUT)
            .expect("inconclusive: second writer did not arrive; repeat");
        assert_eq!(arrived, second);
        other.join().unwrap();
        gate.release(first);
        paused.join().unwrap();
    }
    state
        .sync_live_window_labels(vec!["main".into(), "questions".into()])
        .unwrap();
    let session = read(&state);
    assert_eq!(session.window_labels, ["main", "questions"]);
    assert_eq!(session.ready_window_labels, ["main", "questions"]);
}

#[test]
fn stale_frontend_ready_cannot_overwrite_a_newer_poll() {
    check_publication_order("ready", "poll");
}

#[test]
fn stale_poll_cannot_overwrite_a_newer_frontend_ready() {
    check_publication_order("poll", "ready");
}

use crate::web::automation_page::AutomationPage;
use crate::web::broadcast::WsClient;

#[derive(Clone)]
struct PageHost {
    page: Arc<AutomationPage>,
}

impl UiAutomationEvents for PageHost {
    fn automation_request(&self, _: &str, request: &UiAutomationRequest) -> Result<(), String> {
        self.page
            .send_request(serde_json::to_value(request).unwrap())
    }
}

impl UiAutomationHost for PageHost {
    fn available_windows(&self) -> Vec<String> {
        vec![]
    }
    fn spawn_background(&self, _: BoxFuture<'static, ()>) {}
    fn backend_request<'a>(
        &'a self,
        _: &'a UiAutomationRequest,
    ) -> BoxFuture<'a, UiAutomationResponse> {
        Box::pin(async { unreachable!() })
    }
}

fn board_state() -> (tempfile::TempDir, UiAutomationState, PageHost) {
    let tmp = tempfile::tempdir().unwrap();
    let state = UiAutomationState::new(true, tmp.path().into());
    state.initialize_files().unwrap();
    let page = Arc::new(AutomationPage::new(state.clone()));
    (tmp, state, PageHost { page })
}

fn bind_page(page: &AutomationPage, a: &WsClient) {
    page.page_load(false, Some("127.0.0.1:4111".parse().unwrap()));
    page.ready(a, None).unwrap();
    assert!(page.is_live(Some(("127.0.0.1", 4111))));
}

fn pending_for(state: &UiAutomationState, window: &str, expired: bool) -> UiAutomationRequest {
    let id = Uuid::new_v4().to_string();
    let mut request = sample_request(id.clone(), "expected");
    request.window = window.into();
    request.expires_at_unix_ms = expired.then(|| now_unix_ms() - 1);
    let inflight_path = state.inflight_path(&id);
    fs::write(&inflight_path, "{}").unwrap();
    state.inner.pending.lock().unwrap().insert(
        id.clone(),
        PendingRequest {
            request: request.clone(),
            response_path: state.response_path(&id),
            inflight_path,
        },
    );
    request
}

fn matching(request: &UiAutomationRequest) -> UiAutomationResponse {
    UiAutomationResponse {
        ok: true,
        request_id: request.request_id.clone(),
        window: request.window.clone(),
        action: UiAutomationAction::Query,
        selector: request.selector.clone(),
        target: Some(json!({"testId":"expected"})),
        error: None,
        message: None,
        available: None,
        diagnostics: None,
        available_windows: None,
        timeout_ms: None,
        phase: None,
    }
}

fn written(state: &UiAutomationState, request: &UiAutomationRequest) -> UiAutomationResponse {
    serde_json::from_slice(&fs::read(state.response_path(&request.request_id)).unwrap()).unwrap()
}

fn finish_main(state: &UiAutomationState, main: &UiAutomationRequest) {
    assert!(state.is_pending(&main.request_id));
    assert!(!state.response_path(&main.request_id).exists());
    state.complete("main", matching(main)).unwrap();
    assert!(written(state, main).ok);
}

#[test]
fn page_completes_only_requests_delivered_to_it() {
    let (_tmp, state, host) = board_state();
    let main = pending_for(&state, "main", false);
    let q = pending_for(&state, "questions", false);
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    bind_page(&host.page, &a);
    host.automation_request("questions", &q).unwrap();
    assert_eq!(
        host.page.complete(&a, json!(matching(&main))).unwrap_err(),
        "questions_request_not_delivered"
    );
    assert!(state.is_pending(&main.request_id));
    assert!(!state.response_path(&main.request_id).exists());
    host.page.complete(&a, json!(matching(&q))).unwrap();
    assert!(written(&state, &q).ok);
    finish_main(&state, &main);
}

#[test]
fn stale_completion_after_navigation_is_refused() {
    let (_tmp, state, host) = board_state();
    let q = pending_for(&state, "questions", false);
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    bind_page(&host.page, &a);
    host.automation_request("questions", &q).unwrap();
    host.page.page_load(true, None);
    host.page
        .page_load(false, Some("127.0.0.1:4111".parse().unwrap()));
    host.page.ready(&a, None).unwrap();
    assert_eq!(
        host.page.complete(&a, json!(matching(&q))).unwrap_err(),
        "questions_request_not_delivered"
    );
    assert!(state.is_pending(&q.request_id));
    assert!(!state.response_path(&q.request_id).exists());
}

#[test]
fn page_completion_is_checked_as_questions_not_as_its_window_field() {
    let (_tmp, state, host) = board_state();
    let main = pending_for(&state, "main", false);
    let q = pending_for(&state, "questions", false);
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    bind_page(&host.page, &a);
    host.automation_request("questions", &q).unwrap();
    let mut result = matching(&q);
    result.window = "main".into();
    host.page.complete(&a, json!(result)).unwrap();
    let response = written(&state, &q);
    assert!(!response.ok);
    assert_eq!(response.error.as_deref(), Some("completion_mismatch"));
    finish_main(&state, &main);
}

#[test]
fn delivered_record_is_pruned_after_repeated_timeouts() {
    let (_tmp, state, host) = board_state();
    let (a, _rx) = WsBroadcaster::new().subscribe_client(true);
    bind_page(&host.page, &a);
    for _ in 0..5 {
        let q = pending_for(&state, "questions", true);
        host.automation_request("questions", &q).unwrap();
        state.expire_pending_requests();
        assert_eq!(written(&state, &q).error.as_deref(), Some("timeout"));
        assert!(host.page.delivered_len() <= 1);
    }
    let q = pending_for(&state, "questions", false);
    host.automation_request("questions", &q).unwrap();
    host.page.complete(&a, json!(matching(&q))).unwrap();
    assert!(written(&state, &q).ok);
}

#[tokio::test]
async fn questions_send_failure_writes_webview_unavailable_at_once() {
    let (_tmp, state, host) = board_state();
    let assert_failure = || {
        let mut q = sample_request(Uuid::new_v4().to_string(), "expected");
        q.window = "questions".into();
        let path = state.inflight_path(&q.request_id);
        fs::write(&path, "{}").unwrap();
        state.emit_frontend_request(&host, q.clone(), path);
        assert_eq!(
            written(&state, &q).error.as_deref(),
            Some("webview_unavailable")
        );
        assert!(!state.is_pending(&q.request_id));
    };
    assert_failure();
    let ws = WsBroadcaster::new();
    let (a, mut rx) = ws.subscribe_client(true);
    bind_page(&host.page, &a);
    for _ in 0..1024 {
        ws.broadcast_event("fill", &json!(1));
    }
    assert_failure();
    for _ in 0..1024 {
        assert!(rx.try_recv().is_ok());
    }
    assert!(rx.recv().await.is_none());
}
