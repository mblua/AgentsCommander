use super::*;
use crate::config::settings::{new_settings_state, AppSettings, SettingsState};
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use chrono::Utc;
use std::collections::VecDeque;
use tauri::Manager;

mod capability;
mod clear_watch;
mod hold;
mod seam;
mod submit;

#[derive(Default)]
struct RecordingBackend {
    writes: Mutex<Vec<(Uuid, Vec<u8>)>>,
    watch_barrier: Mutex<Option<Arc<tokio::sync::Barrier>>>,
    frames: Mutex<VecDeque<Option<Vec<String>>>>,
    capture_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    write_faults: Mutex<VecDeque<bool>>,
    watch_timing: Mutex<Option<(std::time::Duration, std::time::Duration)>>,
    /// Scripted screen rows. `None` keeps the `SessionOver` answer,
    /// `Some(None)` answers `Unavailable`, `Some(Some(rows))` answers `Rows`.
    #[expect(
        clippy::option_option,
        reason = "None: SessionOver default; Some(None): Unavailable; Some(Some(rows)): Rows"
    )]
    screen_rows: Mutex<Option<Option<Vec<String>>>>,
}

impl PtyBackend for RecordingBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        _spec: BackendSpawnSpec,
    ) -> futures::future::BoxFuture<'_, Result<(), crate::errors::AppError>> {
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _authority: &crate::pty::manager::BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
        self.writes.lock().unwrap().push((id, data.to_vec()));
        if self
            .write_faults
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(false)
        {
            return Err(crate::errors::AppError::PtyError(
                "scripted write failure".into(),
            ));
        }
        Ok(())
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn kill(&self, _id: Uuid) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn has_session(&self, _id: Uuid) -> bool {
        true
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _id: Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _id: Uuid) -> crate::pty::context_scrape::ScreenRowsRead {
        use crate::pty::context_scrape::ScreenRowsRead;
        let hook = self.capture_hook.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        if let Some(frame) = self.frames.lock().unwrap().pop_front() {
            return match frame {
                Some(rows) => ScreenRowsRead::Rows(rows),
                None => ScreenRowsRead::Unavailable,
            };
        }
        match self.screen_rows.lock().unwrap().clone() {
            None => ScreenRowsRead::SessionOver,
            Some(None) => ScreenRowsRead::Unavailable,
            Some(Some(rows)) => ScreenRowsRead::Rows(rows),
        }
    }

    fn register_response_watcher(
        &self,
        _session_id: Uuid,
        _request_id: String,
        _response_dir: std::path::PathBuf,
    ) {
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

fn mock_app(
    settings: AppSettings,
    configure: impl FnOnce(
        tauri::Builder<tauri::test::MockRuntime>,
    ) -> tauri::Builder<tauri::test::MockRuntime>,
) -> tauri::App<tauri::test::MockRuntime> {
    configure(tauri::test::mock_builder())
        .manage(new_settings_state(settings))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

pub(crate) fn fifo_app(
    guard: Arc<crate::session::purge_guard::PurgeGuard>,
    settings: AppSettings,
) -> (impl Sized, impl crate::phone::mailbox::host::MailboxHost) {
    let app = mock_app(settings, |builder| builder.manage(guard));
    let host = app.handle().clone();
    (app, host)
}

async fn typing_hold_app(
    shell: &str,
) -> (
    tauri::App<tauri::test::MockRuntime>,
    Uuid,
    Arc<RecordingBackend>,
) {
    let session_manager = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let session = session_manager
        .read()
        .await
        .create_session(
            shell.to_string(),
            Vec::new(),
            "C:\\test".to_string(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let id = session.id;
    let backend = Arc::new(RecordingBackend::default());
    let pty = Arc::new(Mutex::new(PtyManager::new_for_test(backend.clone())));
    pty.lock()
        .unwrap()
        .record_route(id, SessionBackendKind::LocalProcess);
    let app = mock_app(AppSettings::default(), |builder| {
        builder
            .manage(session_manager)
            .manage(pty)
            .manage(crate::pty::input_activity::new_typing_hold_state())
    });
    (app, id, backend)
}

fn recorded_writes(backend: &Arc<RecordingBackend>, id: Uuid) -> Vec<Vec<u8>> {
    backend
        .writes
        .lock()
        .unwrap()
        .iter()
        .filter(|(write_id, _)| *write_id == id)
        .map(|(_, bytes)| bytes.clone())
        .collect()
}

// Submit-seam observation sink. Keyed by session id so parallel
// tests never read each other's observations.
static SEAM_OBSERVATIONS: Mutex<Vec<(Uuid, String)>> = Mutex::new(Vec::new());

pub(super) fn record_seam_observation(session_id: Uuid, observation: String) {
    SEAM_OBSERVATIONS
        .lock()
        .unwrap()
        .push((session_id, observation));
}

pub(crate) fn configure_clear_watch(watch: &mut super::clear_watch::ClearWatch) {
    if let Some(timing) = watch
        .backend()
        .as_any()
        .downcast_ref::<RecordingBackend>()
        .and_then(|backend| *backend.watch_timing.lock().unwrap())
    {
        watch.test_timing(timing.0, timing.1);
    }
    let barrier = watch
        .backend()
        .as_any()
        .downcast_ref::<RecordingBackend>()
        .and_then(|backend| backend.watch_barrier.lock().unwrap().clone());
    watch.test_barrier(barrier);
}

#[derive(Clone, Copy)]
enum WatchCase {
    Healthy,
    FailureT1,
    FailureAfterT2,
    BaselineUnavailable,
    IntermediateUnavailable,
    FinalUnavailable,
    RequiredEnterFault,
    RedundantEnterFault,
    Legacy,
    LegacyOtherProvider,
    LegacyCompact,
    WrongProvider,
    WrongCommand,
}

struct WatchRun {
    result: Result<(), String>,
    writes: Vec<Vec<u8>>,
    callbacks: usize,
    armed: bool,
}

async fn run_clear_watch(case: WatchCase) -> WatchRun {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    let shell = if matches!(
        case,
        WatchCase::WrongProvider | WatchCase::LegacyOtherProvider
    ) {
        "claude"
    } else {
        "codex"
    };
    let (app, id, backend) = typing_hold_app(shell).await;
    *backend.screen_rows.lock().unwrap() = Some(Some(Vec::new()));
    *backend.watch_timing.lock().unwrap() =
        Some((Duration::from_millis(1700), Duration::from_millis(10)));
    let failure = || {
        Some(vec![
            "■ Failed to start a fresh session through the app server:".to_string(),
        ])
    };
    let empty = || Some(Vec::new());
    let frames = match case {
        WatchCase::FailureT1 => vec![empty(), failure()],
        WatchCase::FailureAfterT2 => vec![empty(), empty(), empty(), failure()],
        WatchCase::BaselineUnavailable => vec![None],
        WatchCase::IntermediateUnavailable => vec![empty(), None],
        WatchCase::FinalUnavailable => {
            let mut frames = vec![empty(); 3];
            // The remaining loop's first frame is unavailable; a delayed final frame
            // is separately proven through the synthetic deadline tests.
            frames.push(None);
            frames
        }
        _ => Vec::new(),
    };
    *backend.frames.lock().unwrap() = frames.into();
    if matches!(
        case,
        WatchCase::RequiredEnterFault | WatchCase::RedundantEnterFault
    ) {
        *backend.write_faults.lock().unwrap() = if matches!(case, WatchCase::RequiredEnterFault) {
            vec![false, true].into()
        } else {
            vec![false, false, true].into()
        };
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let callback_calls = Arc::clone(&calls);
    let text = if matches!(case, WatchCase::WrongCommand | WatchCase::LegacyCompact) {
        "/compact"
    } else {
        "/clear"
    };
    let result = if matches!(
        case,
        WatchCase::Legacy | WatchCase::LegacyOtherProvider | WatchCase::LegacyCompact
    ) {
        inject_peer_wake_with_current_facts(
            app.handle(),
            id,
            text,
            "watch",
            SettleReadiness::Ready,
            None,
            |_, _| Ok(()),
        )
        .await
    } else {
        inject_peer_wake_with_current_facts(
            app.handle(),
            id,
            text,
            "watch",
            SettleReadiness::Ready,
            Some(Box::new(move || {
                callback_calls.fetch_add(1, Ordering::SeqCst);
            })),
            |_, _| Ok(()),
        )
        .await
    };
    let manager = app
        .state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .read()
        .await
        .clone();
    let armed = manager.get_session(id).await.unwrap().agent_turn_armed;
    WatchRun {
        result,
        writes: recorded_writes(&backend, id),
        callbacks: calls.load(Ordering::SeqCst),
        armed,
    }
}

async fn write_unblocked_inputs(manager: &Arc<Mutex<PtyManager>>, id: Uuid) {
    use std::time::Duration;
    for bytes in [b"k".as_slice(), b"\x03", b"\x1b", b"web", b"privileged"] {
        tokio::time::timeout(
            Duration::from_millis(500),
            test_input_write(manager, id, bytes),
        )
        .await
        .expect("writer blocked by observation")
        .unwrap();
    }
}

async fn write_close_and_other_route(manager: &Arc<Mutex<PtyManager>>, id: Uuid) {
    use std::time::Duration;
    let close = tokio::time::timeout(
        Duration::from_millis(500),
        test_input_write(manager, id, &[b'e', b'x', b'i', b't', 13, 10]),
    )
    .await;
    assert!(
        matches!(close, Ok(Ok(()))),
        "close writer missed observer budget"
    );
    let other = Uuid::new_v4();
    manager
        .lock()
        .unwrap()
        .record_route(other, SessionBackendKind::LocalProcess);
    tokio::time::timeout(
        Duration::from_millis(500),
        test_input_write(manager, other, b"other"),
    )
    .await
    .unwrap()
    .unwrap();
    manager
        .lock()
        .unwrap()
        .try_remove_route_if_kind(other, SessionBackendKind::LocalProcess)
        .unwrap();
}

fn expected_clear_watch_writes(remove: bool, poison: bool) -> Vec<Vec<u8>> {
    let mut expected = vec![
        vec![b'k'],
        vec![3],
        vec![27],
        b"web".to_vec(),
        b"privileged".to_vec(),
    ];
    if !remove && !poison {
        expected.extend([b"second".to_vec(), vec![13], vec![13]]);
    }
    expected.push(vec![b'e', b'x', b'i', b't', 13, 10]);
    expected
}

async fn clear_watch_concurrency(remove: bool, poison: bool, cancel: bool) -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    let (app, id, backend) = typing_hold_app("codex").await;
    *backend.screen_rows.lock().unwrap() = Some(Some(Vec::new()));
    *backend.watch_timing.lock().unwrap() =
        Some((Duration::from_millis(1700), Duration::from_millis(10)));
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    *backend.watch_barrier.lock().unwrap() = Some(Arc::clone(&barrier));
    let submitted = Arc::new(tokio::sync::Notify::new());
    let notice = Arc::clone(&submitted);
    let calls = Arc::new(AtomicUsize::new(0));
    let callback_calls = Arc::clone(&calls);
    let manager = app.state::<Arc<Mutex<PtyManager>>>().inner().clone();
    let sessions = app
        .state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .read()
        .await
        .clone();
    let mut future = Box::pin(inject_peer_wake_with_current_facts(
        app.handle(),
        id,
        "/clear",
        "watch",
        SettleReadiness::Ready,
        Some(Box::new(move || {
            callback_calls.fetch_add(1, Ordering::SeqCst);
            notice.notify_one();
        })),
        |_, _| Ok(()),
    ));
    let baseline_refs = Arc::strong_count(&backend);
    let parallel = async {
        submitted.notified().await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(sessions.get_session(id).await.unwrap().agent_turn_armed);
        assert_eq!(
            recorded_writes(&backend, id),
            vec![b"/clear".to_vec(), vec![13], vec![13]]
        );
        write_unblocked_inputs(&manager, id).await;
        if !remove && !poison && !cancel {
            tokio::time::timeout(
                Duration::from_secs(5),
                inject_text_into_session(app.handle(), id, "second"),
            )
            .await
            .expect("direct submission waited for watch")
            .unwrap();
        }
        write_close_and_other_route(&manager, id).await;
        if remove {
            manager
                .lock()
                .unwrap()
                .try_remove_route_if_kind(id, SessionBackendKind::LocalProcess)
                .expect("observation must not pin route lifecycle");
        }
        if poison {
            manager.lock().unwrap().poison_route_registry_for_test();
        }
        if !cancel {
            barrier.wait().await;
        }
    };
    if cancel {
        tokio::select! {
            result = &mut future => panic!("watch ended before cancellation: {result:?}"),
            () = parallel => {}
        }
        drop(future);
        assert_eq!(Arc::strong_count(&backend), baseline_refs);
        test_input_write(&manager, id, b"after cancel")
            .await
            .unwrap();
        return Err("cancelled".into());
    }
    let (result, ()) = tokio::join!(&mut future, parallel);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let writes = recorded_writes(&backend, id);
    let expected = expected_clear_watch_writes(remove, poison);
    assert_eq!(&writes[3..], expected);
    if poison {
        manager
            .lock()
            .unwrap()
            .clear_route_registry_poison_for_test();
    }
    result
}

async fn capture_watch_route(replace: bool, remove: bool, poison: bool) -> bool {
    let (app, id, backend) = typing_hold_app("codex").await;
    *backend.screen_rows.lock().unwrap() = Some(Some(Vec::new()));
    let manager = app.state::<Arc<Mutex<PtyManager>>>().inner().clone();
    let capture_manager = Arc::clone(&manager);
    *backend.capture_hook.lock().unwrap() = Some(Box::new(move || {
        if replace || remove {
            let manager = capture_manager.lock().unwrap();
            manager
                .try_remove_route_if_kind(id, SessionBackendKind::LocalProcess)
                .unwrap();
            if replace {
                manager.record_route(id, SessionBackendKind::LocalProcess);
            }
        } else if poison {
            capture_manager
                .lock()
                .unwrap()
                .poison_route_registry_for_test();
        }
    }));
    let rows = if !replace && !remove && !poison {
        let permit = PtyManager::acquire_input_writer(&manager, id)
            .await
            .unwrap();
        let observation = permit.observation().unwrap();
        let guard = PtyManager::lock_route_for_write(&permit).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(125)).await;
        let rows = super::clear_watch::capture_rows(&observation, backend.as_ref());
        drop(guard);
        rows
    } else {
        test_capture(&manager, id, backend.as_ref(), false).await
    };
    if poison {
        manager
            .lock()
            .unwrap()
            .clear_route_registry_poison_for_test();
    }
    rows.is_some()
}

fn injection_order(source: &str) -> Result<(), &'static str> {
    let scrubbed = rust_source_scrub::scrub(source, rust_source_scrub::Literals::Drop)?;
    let start = scrubbed
        .find("async fn inject_text_into_session_impl<")
        .ok_or("missing injector")?;
    let rest = &scrubbed[start..];
    let open = rest.find('{').ok_or("missing injector body")?;
    let mut depth = 1usize;
    let close = rest[open + 1..]
        .char_indices()
        .find_map(|(index, ch)| {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + 1 + index)
        })
        .ok_or("unclosed injector body")?;
    let body: String = rest[open + 1..close]
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let anchors = [
        "PtyManager::acquire_input_writer(",
        "check_injection_hold(",
        "write_injected_text_checked(",
        "manager.arm_agent_turn(",
        "drop(permit)",
        "watch.finish()",
    ];
    let mut positions = Vec::new();
    for anchor in anchors {
        let matches: Vec<_> = body.match_indices(anchor).collect();
        if matches.len() != 1 {
            return Err("missing or duplicate injection anchor");
        }
        positions.push(matches[0].0);
    }
    if positions[1] < positions[0] {
        return Err("hold must follow writer");
    }
    if positions[5] < positions[4] {
        return Err("watch must follow permit drop");
    }
    if !positions.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err("injection order changed");
    }
    Ok(())
}

fn injection_order_mutant(source: &str, row: usize) -> String {
    let signature = "async fn inject_text_into_session_impl<";
    let next = "
async fn session_injection_mode(";
    let (prefix, injector) = source.split_once(signature).expect("missing injector");
    let (body, suffix) = injector.split_once(next).expect("missing injector end");
    let (moving, before) = match row {
        1 => (
            "    check_injection_hold(app, session_id, &hold_policy).await?;\n",
            "    let permit = PtyManager::acquire_input_writer",
        ),
        2 => (
            "        watch.finish().await.into_result()?;\n",
            "    drop(permit);",
        ),
        _ => panic!("unknown injection mutation"),
    };
    assert_eq!(
        body.matches(moving).count(),
        1,
        "missing mutation statement"
    );
    assert_eq!(
        body.matches(before).count(),
        1,
        "missing mutation destination"
    );
    let without = body.replacen(moving, "", 1);
    let at = without.find(before).unwrap();
    let mut mutant = without;
    mutant.insert_str(at, moving);
    format!("{prefix}{signature}{mutant}{next}{suffix}")
}

fn verify_injection_order_row(source: &str, row: usize) {
    assert_eq!(injection_order(source), Ok(()));
    let reason = match row {
        1 => "hold must follow writer",
        2 => "watch must follow permit drop",
        _ => panic!("unknown injection mutation"),
    };
    assert_eq!(
        injection_order(&injection_order_mutant(source, row)),
        Err(reason)
    );
}

#[test]
fn issue_3946_injection_order() {
    let source = include_str!("../inject.rs");
    for row in 1..=2 {
        verify_injection_order_row(source, row);
    }
}

#[test]
fn issue_3946_injection_order_base() {
    let Some(dir) = std::env::var_os("ISSUE_3946_BASE_DIR") else {
        println!("ISSUE3946 P06 BASE_NOT_REQUESTED");
        return;
    };
    assert!(!dir.is_empty(), "empty base directory");
    let source = std::fs::read_to_string(std::path::PathBuf::from(dir).join("pty/inject.rs"))
        .expect("read pinned injection source");
    for row in 1..=2 {
        verify_injection_order_row(&source, row);
        println!("ISSUE3946 P06 BASE_PASS {row}");
        println!("ISSUE3946 P06 MUTANT_REJECTED {row}");
    }
}

// At most one live registration per session. The Arc identifies its generation.
static WRITER_WAITS: Mutex<Vec<(Uuid, Arc<tokio::sync::Notify>)>> = Mutex::new(Vec::new());

struct WriterWatch(Uuid, Arc<tokio::sync::Notify>);

impl Drop for WriterWatch {
    fn drop(&mut self) {
        WRITER_WAITS
            .lock()
            .unwrap()
            .retain(|(id, signal)| *id != self.0 || !Arc::ptr_eq(signal, &self.1));
    }
}

pub(crate) fn watch_writer(id: Uuid) -> (impl Sized, Arc<tokio::sync::Notify>) {
    let mut waits = WRITER_WAITS.lock().unwrap();
    waits.retain(|(sid, _)| *sid != id);
    let signal = Arc::new(tokio::sync::Notify::new());
    waits.push((id, signal.clone()));
    (WriterWatch(id, signal.clone()), signal)
}

pub(crate) async fn observe_writer<F: std::future::Future>(id: Uuid, writer: F) -> F::Output {
    let mut signal = WRITER_WAITS
        .lock()
        .unwrap()
        .iter()
        .find(|(sid, _)| *sid == id)
        .map(|(_, signal)| signal.clone());
    tokio::pin!(writer);
    std::future::poll_fn(|cx| {
        let result = writer.as_mut().poll(cx);
        if result.is_pending() {
            if let Some(signal) = signal.take() {
                signal.notify_one();
            }
        }
        result
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_writer_wait_typing_and_enter() {
    let (app, id, backend) = typing_hold_app("claude").await;
    let host = app.handle();
    let window = std::time::Duration::from_secs(30);
    let hold = app.state::<crate::pty::input_activity::TypingHoldState>();
    hold.lock().unwrap().note_qualifying_key(id);
    let count = || hold.lock().unwrap().snapshot(id, window).held_count;
    let inject = |message| {
        inject_with_current_facts(
            host,
            id,
            "body",
            message,
            SettleReadiness::Unknown,
            None,
            |session, _| {
                assert_eq!(session.id, id);
                Ok(())
            },
        )
    };

    let permit = PtyManager::acquire_input_writer(host.routes(), id)
        .await
        .unwrap();
    let (old, _) = super::watch_writer(id);
    let (_watch, signal) = super::watch_writer(id);
    drop(old);
    let release = async {
        signal.notified().await;
        assert!(recorded_writes(&backend, id).is_empty());
        drop(permit);
    };
    let (result, ()) = tokio::join!(inject(None), release);
    result.unwrap();
    let submitted = vec![b"body".to_vec(), vec![13], vec![13]];
    assert_eq!(recorded_writes(&backend, id), submitted);
    assert_eq!(count(), 0);

    let err = inject(Some("msg")).await.unwrap_err();
    assert!(crate::pty::menu_guard::is_typing_hold_deferred_error(&err));
    assert_eq!(recorded_writes(&backend, id), submitted);
    assert_eq!(count(), 1);
    inject(None).await.unwrap();
    assert_eq!(count(), 1);
    assert!(!hold.lock().unwrap().toggle_manual(id, window).closed);
    inject(Some("msg")).await.unwrap();
    assert_eq!(count(), 0);
    let expected = [submitted.clone(), submitted.clone(), submitted].concat();
    assert_eq!(recorded_writes(&backend, id), expected);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_refuses_bad_options_denied_validation_and_menu() {
    use crate::config::settings::{BlockingMenuConfig, BlockingMenuEntry};
    use crate::pty::menu_guard::{is_menu_guard_deferred_error, MenuGuard};
    use crate::pty::watchers::frame::LogicalRow;

    let (app, id, backend) = typing_hold_app("claude").await;
    let inject = |message, settle, observer| {
        inject_with_current_facts(
            app.handle(),
            id,
            "body",
            message,
            settle,
            observer,
            |_, _| panic!("unexpected validation"),
        )
    };
    let unknown = SettleReadiness::Unknown;
    assert!(inject(None, SettleReadiness::Ready, None).await.is_err());
    assert!(inject(None, unknown, Some(Box::new(|| {}))).await.is_err());
    for message in [None, Some("msg")] {
        let result =
            inject_with_current_facts(app.handle(), id, "body", message, unknown, None, |_, _| {
                Err("denied".into())
            })
            .await;
        assert_eq!(result, Err("denied".into()));
    }
    let menu = Arc::new(MenuGuard::new());
    let entry = BlockingMenuEntry::Valid(BlockingMenuConfig {
        pattern: "Do you trust".into(),
        notification: "trust dialog".into(),
        enabled: true,
        captured_against: None,
    });
    let row = LogicalRow {
        text: "Do you trust the authors?".into(),
        start: 0,
        end: 0,
    };
    assert!(menu.evaluate_logical_rows(id, &[row], &[entry]).is_blocked);
    assert!(app.manage(menu));
    for message in [None, Some("msg")] {
        let err = inject(message, unknown, None).await.unwrap_err();
        assert!(is_menu_guard_deferred_error(&err));
    }
    assert!(recorded_writes(&backend, id).is_empty());
}
