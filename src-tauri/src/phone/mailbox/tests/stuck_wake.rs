//! #3263 - an owned-replacement wake that cannot write input ends with a
//! counted error instead of holding its worker forever.
use super::support_core::make_mailbox_fixture_in;
use super::*;
use crate::phone::mailbox::handoff::is_permanent_delivery_error;
use crate::session::selection::{
    ReplacementFixtureAction, ReplacementFixtureControl, ReplacementFixtureCut as Cut,
    SelectionCoordinator,
};

const CHILD: &str = "AC_3263_STUCK_WAKE_CHILD";
const WAIT: Duration = Duration::from_secs(15);

/// The fixture is unsafe in-process (#2854 stack, global `config_dir()`,
/// process-wide carrier protections), so every integration test runs in a child.
async fn run_child(name: &str) {
    let config = tempfile::tempdir().unwrap();
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .env("AGENTSCOMMANDER_CONFIG_DIR", config.path())
        .env("AGENTSCOMMANDER_TEST_CONFIG_DIR", config.path())
        .env("RUST_MIN_STACK", "33554432")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().unwrap();
    use tokio::io::AsyncReadExt;
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = tokio::spawn(async move {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await.unwrap();
        bytes
    });
    let err = tokio::spawn(async move {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).await.unwrap();
        bytes
    });
    let status = tokio::time::timeout(Duration::from_secs(45), child.wait()).await;
    let timed_out = status.is_err();
    if timed_out {
        child.kill().await.unwrap();
    }
    let output = std::process::Output {
        status: if let Ok(status) = status {
            status.unwrap()
        } else {
            child.wait().await.unwrap()
        },
        stdout: out.await.unwrap(),
        stderr: err.await.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!timed_out, "#3263 child timed out:\n{stdout}\n{stderr}");
    assert!(
        stdout.contains("test result: ok. 1 passed;"),
        "{stdout}\n{stderr}"
    );
    assert!(output.status.success(), "{stdout}\n{stderr}");
}

struct ChildFixture {
    fixture: MailboxFixture,
    coordinator: SelectionCoordinator,
    control: Arc<ReplacementFixtureControl>,
    poller: MailboxPoller,
}

fn fixture_control(
    pause: Option<tokio::sync::oneshot::Receiver<()>>,
) -> Arc<ReplacementFixtureControl> {
    let control = Arc::new(ReplacementFixtureControl::default());
    control.mock_backend.store(true, Ordering::Release);
    control.ticket_only.store(false, Ordering::Release);
    if let Some(resume) = pause {
        control
            .actions
            .lock()
            .unwrap()
            .push(ReplacementFixtureAction::Pause {
                cut: Cut::SourceCoreEntered,
                resume,
            });
    }
    control
}

async fn child_fixture(pause: Option<tokio::sync::oneshot::Receiver<()>>) -> ChildFixture {
    let fixture = make_mailbox_fixture_in(tempfile::tempdir().unwrap());
    let (coordinator, _, _, _) = prepare_retained_exited_respawn(&fixture).await;
    let control = fixture_control(pause);
    let hooks = MailboxTestHooks::default();
    *hooks.replacement_fixture.lock().unwrap() = Some(control.clone());
    let poller = MailboxPoller::new_with_test_hooks(hooks);
    ChildFixture {
        fixture,
        coordinator,
        control,
        poller,
    }
}

async fn close_child(coordinator: &SelectionCoordinator) {
    coordinator.shutdown_token().cancel();
    tokio::time::timeout(Duration::from_secs(5), coordinator.close_and_join())
        .await
        .unwrap();
}

fn second_message() -> OutboxMessage {
    let mut msg = wake_message_to_target();
    msg.id = "issue-3263-second".into();
    msg
}

#[tokio::test]
async fn issue_3263_owned_retained_wake_ends_with_counted_error() {
    const NAME: &str = concat!(
        "phone::mailbox::tests::stuck_wake::",
        "issue_3263_owned_retained_wake_ends_with_counted_error"
    );
    if std::env::var_os(CHILD).is_none() {
        run_child(NAME).await;
        return;
    }
    let child = child_fixture(None).await;
    let app = child.fixture.app.handle();
    set_mock_pty_write_failure(app, true);
    let msg = wake_message_to_target();
    let first = tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &msg)).await;
    let error = first.expect("wake 1 ends within 15 s").unwrap_err();
    assert!(error.starts_with("wake retained without input"), "{error}");
    assert!(error.contains("stage=inject_failed"), "{error}");
    assert!(error.contains("rollback=none"), "{error}");
    assert!(!is_permanent_delivery_error(&error), "{error}");

    set_mock_pty_write_failure(app, false);
    let returned = tokio::time::timeout(
        WAIT,
        retained_source_wait_cut(&child.control, Cut::AdapterReturned),
    )
    .await
    .expect("replacement adapter returned");
    let id = returned.binding.expect("replacement binding").session_id();
    let idle = app.state::<Arc<crate::pty::idle_detector::IdleDetector>>();
    idle.register_session(id, crate::session::profile::IdleTuning::DEFAULT);
    idle.set_pty_input_ready_for_test(id);
    let hooks = child.poller.test_hooks.as_ref().unwrap();
    hooks.real_inject_sessions.lock().unwrap().insert(id);
    let second = second_message();
    let delivered = tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &second))
        .await
        .expect("wake 2 ends within 15 s");
    assert!(delivered.is_ok(), "wake 2: {:?}", delivered.err());
    close_child(&child.coordinator).await;
}

#[tokio::test]
async fn issue_3263_pre_publish_retained_then_second_wake_admitted() {
    const NAME: &str = concat!(
        "phone::mailbox::tests::stuck_wake::",
        "issue_3263_pre_publish_retained_then_second_wake_admitted"
    );
    if std::env::var_os(CHILD).is_none() {
        run_child(NAME).await;
        return;
    }
    let (resume, gate) = tokio::sync::oneshot::channel();
    let child = child_fixture(Some(gate)).await;
    let app = child.fixture.app.handle();
    let msg = wake_message_to_target();
    let cwd = child.fixture.target_cwd.clone();
    let mut away = cwd.clone().into_os_string();
    away.push(".away");
    let away = PathBuf::from(away);
    let (first, renamed) = tokio::join!(
        tokio::time::timeout(WAIT, child.poller.deliver_wake(app, &msg)),
        async {
            tokio::time::timeout(
                WAIT,
                retained_source_wait_cut(&child.control, Cut::SourceCoreEntered),
            )
            .await
            .expect("wake 1 reaches SourceCoreEntered");
            let renamed = std::fs::rename(&cwd, &away);
            let renamed = renamed.and_then(|()| std::fs::create_dir(&cwd));
            resume.send(()).unwrap();
            renamed
        }
    );
    renamed.expect("rename the target cwd away");
    let error = first.expect("wake 1 ends within 15 s").unwrap_err();
    assert!(error.starts_with("wake retained without input"), "{error}");
    assert!(error.contains("stage=source_invalid"), "{error}");
    assert!(error.contains("rollback=done"), "{error}");
    std::fs::remove_dir(&cwd).unwrap();
    std::fs::rename(&away, &cwd).unwrap();

    let (hold, gate) = tokio::sync::oneshot::channel::<()>();
    let fresh = fixture_control(Some(gate));
    let hooks = child.poller.test_hooks.as_ref().unwrap();
    *hooks.replacement_fixture.lock().unwrap() = Some(fresh.clone());
    let second = second_message();
    let reached = tokio::time::timeout(WAIT, async {
        tokio::select! {
            biased;
            _ = retained_source_wait_cut(&fresh, Cut::SourceCoreEntered) => (),
            result = child.poller.deliver_wake(app, &second) => {
                panic!("wake 2 ended before admission: {:?}", result.err())
            }
        }
    })
    .await;
    assert!(
        reached.is_ok(),
        "wake 2 must pass admission (released owner)"
    );
    drop(hold);
    close_child(&child.coordinator).await;
}

#[test]
fn issue_3263_pre_publish_exits_roll_back() {
    let source = include_str!("../peer_fallback.rs");
    let start = source
        .find("async fn execute_owned_peer_replacement")
        .expect("owned core");
    let rest = &source[start + "async fn ".len()..];
    let end = rest.find("async fn ").unwrap_or(rest.len());
    let body: String = rest[..end]
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    assert!(body.contains(r#"end_before_publish(continuation,&manager,pty,"source_invalid")"#));
    assert!(
        body.contains(r#"end_before_publish(continuation,&manager,pty,"context_not_prepared")"#)
    );
    assert!(body.contains(r#"retained("create_retained",None)"#));
    assert!(!body.contains(r#"end_before_publish(continuation,&manager,pty,"create_retained")"#));
}

#[test]
fn issue_3263_mailbox_host_create_uses_wake_variant() {
    const SRC: &str = include_str!("../../../commands/phone/mailbox.rs");
    let start = SRC
        .find("async fn create_session_inner<'a>(")
        .expect("MailboxHost create impl");
    let rest = &SRC[start + "async fn ".len()..];
    let end = rest.find("async fn ").unwrap_or(rest.len());
    let body: String = rest[..end]
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    assert!(body.contains("crate::commands::session::create_session_inner_for_wake("));
    assert!(!body.contains("crate::commands::session::create_session_inner("));
}

#[test]
fn issue_3263_create_retained_error_is_counted() {
    use crate::session::create_contracts::ERR_WAKE_CREATE_RETAINED;
    assert!(!is_permanent_delivery_error(ERR_WAKE_CREATE_RETAINED));
}

#[tokio::test]
async fn issue_3263_stalled_wake_delivery_ends_at_deadline() {
    const NAME: &str = concat!(
        "phone::mailbox::tests::stuck_wake::",
        "issue_3263_stalled_wake_delivery_ends_at_deadline"
    );
    if std::env::var_os(CHILD).is_none() {
        run_child(NAME).await;
        return;
    }
    let child = child_fixture(None).await;
    let app = child.fixture.app.handle();
    let (release, gate) = tokio::sync::oneshot::channel();
    *child.control.before_release_gate.lock().unwrap() = Some(gate);
    let hooks = child.poller.test_hooks.as_ref().unwrap();
    *hooks.wake_delivery_deadline.lock().unwrap() = Some(Duration::from_secs(5));
    let msg = wake_message_to_target();
    let temp = tempfile::tempdir().unwrap();
    let outbox = temp.path().join("outbox");
    std::fs::create_dir_all(&outbox).unwrap();
    let source = outbox.join(format!("{}.json", msg.id));
    std::fs::write(&source, serde_json::to_vec(&msg).unwrap()).unwrap();
    let claim = crate::phone::mailbox::handoff::wake_claim_path(&source);
    std::fs::rename(&source, &claim).unwrap();
    let validated = crate::phone::mailbox::poller::ValidatedWake {
        message: msg,
        response: None,
    };
    let (delivered, stalled) = tokio::join!(
        tokio::time::timeout(
            WAIT,
            crate::phone::mailbox::poller::deliver_claimed_wake(
                &child.poller,
                app,
                &claim,
                &source,
                &validated,
            ),
        ),
        tokio::time::timeout(
            WAIT,
            retained_source_wait_cut(&child.control, Cut::AdapterReturned)
        )
    );
    stalled.expect("owned core reaches AdapterReturned");
    let error = delivered.expect("delivery ends within 15 s").unwrap_err();
    assert!(error.starts_with("wake delivery timed out"), "{error}");
    assert!(error.contains("stage=deadline"), "{error}");
    assert!(source.exists() && !claim.exists());
    let cuts: Vec<Cut> = child
        .control
        .receipts
        .lock()
        .unwrap()
        .iter()
        .map(|receipt| receipt.cut)
        .collect();
    assert!(!cuts.contains(&Cut::SourceRetainedReturn), "{cuts:?}");
    assert!(!cuts.contains(&Cut::AfterReleaseBeforeSend), "{cuts:?}");
    release.send(()).unwrap();
    close_child(&child.coordinator).await;
}

use crate::phone::mailbox::host::MailboxHost;
use crate::phone::mailbox::poller::{deliver_claimed_wake, ValidatedWake};
use crate::phone::mailbox::pty_claim::WaitEvent;
use crate::shutdown::ShutdownSignal;
use std::collections::BTreeMap;
use std::sync::mpsc;
use tokio::time::{advance, Instant};

type Counts = BTreeMap<String, usize>;
const REAL: Duration = Duration::from_secs(2);
const MS: Duration = Duration::from_millis(1);

struct WakeLog {
    lines: Mutex<Vec<String>>,
    release: mpsc::Sender<(String, usize)>,
    stall: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl log::Log for WakeLog {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        let t = m.target();
        t.ends_with("teams::discovery")
            || t.ends_with("settings::save::lock")
            || t.contains("phone::mailbox")
            || t.contains("session::selection::continuation_launch")
    }
    fn flush(&self) {}
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = record.args().to_string();
        if line.starts_with("settings-lock phase=acquired") {
            let gate = self.stall.lock().unwrap().take();
            if let Some((ready, resume)) = gate {
                ready.send(()).unwrap();
                resume.recv_timeout(REAL).unwrap();
            }
        }
        let mut lines = self.lines.lock().unwrap();
        lines.push(line.clone());
        if line.starts_with("settings-lock phase=release")
            && line.contains("operation=read_project_paths_from_disk ")
        {
            let _ = self.release.send((line, lines.len()));
        }
    }
}

struct Window {
    log: &'static WakeLog,
    rx: mpsc::Receiver<(String, usize)>,
    dir: tempfile::TempDir,
    serial: usize,
    offset: usize,
    seen: HashSet<Vec<String>>,
    initial: usize,
}

impl Window {
    fn install() -> Self {
        let (release, rx) = mpsc::channel();
        let log = Box::leak(Box::new(WakeLog {
            lines: Mutex::default(),
            release,
            stall: Mutex::default(),
        }));
        log::set_logger(log).unwrap();
        log::set_max_level(log::LevelFilter::Debug);
        Self {
            log,
            rx,
            dir: tempfile::tempdir().unwrap(),
            serial: 0,
            offset: 0,
            seen: HashSet::new(),
            initial: 0,
        }
    }

    fn delay(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (ready, entered) = mpsc::channel();
        let (resume, gate) = mpsc::channel();
        *self.log.stall.lock().unwrap() = Some((ready, gate));
        // Wait for the emitter only after polling delivery.
        (entered, resume)
    }

    fn cut(&mut self, delayed: Option<(mpsc::Receiver<()>, mpsc::Sender<()>)>) -> Counts {
        self.serial += 1;
        let path = self.dir.path().join(format!("m{}", self.serial));
        let marker = format!("target={path:?} ");
        if let Some((entered, _)) = &delayed {
            entered.recv_timeout(REAL).unwrap();
        }
        crate::config::settings::refresh_project_paths_from_path(
            &mut AppSettings::default(),
            &path,
        )
        .unwrap();
        if let Some((_, resume)) = delayed {
            resume.send(()).unwrap();
        }
        let end = loop {
            let (line, n) = self.rx.recv_timeout(REAL).expect("missing settings marker");
            if line.contains(&marker) {
                break n;
            }
            let parent = format!("{:?}", self.dir.path());
            assert!(
                !line.contains(parent.trim_end_matches('"')),
                "duplicate marker {line}"
            );
        };
        let lines = self.log.lines.lock().unwrap();
        let mut counts = Counts::new();
        let mut releases = 0;
        for line in &lines[self.offset..end] {
            if line.starts_with("[teams] discovered ") {
                *counts.entry("discovery".into()).or_default() += 1;
            }
            if !line.starts_with("settings-lock ") {
                continue;
            }
            assert!(line.ends_with("lost_events=0"), "{line}");
            if line.contains(&marker) {
                assert!(line.contains("path_truncated=false"));
                releases += usize::from(line.contains("phase=release "));
            } else if line.contains("phase=acquired ") {
                let key: Vec<_> = ["instance=", "attempt=", "operation="]
                    .into_iter()
                    .map(|k| {
                        line.split_whitespace()
                            .find_map(|s| s.strip_prefix(k))
                            .unwrap()
                            .to_string()
                    })
                    .collect();
                *counts.entry(key[2].clone()).or_default() += 1;
                assert!(self.seen.insert(key), "duplicate {line}");
            }
        }
        assert_eq!(releases, 1);
        self.offset = end;
        counts
    }

    fn quiet(&mut self) {
        assert_eq!(self.cut(None), Counts::new());
    }

    fn diagnostics(&self, reason: &str, stage: &str) {
        let lines = self.log.lines.lock().unwrap();
        let lines = &lines[self.initial..self.offset];
        for (prefix, value) in [
            ("replacement pause", reason),
            ("wake ended without input", stage),
        ] {
            let found: Vec<_> = lines.iter().filter(|l| l.contains(prefix)).collect();
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains(value) && found[0].contains("consume-verdict"));
        }
    }
}

type Delivery<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + 'a>>;

struct Probe<'a> {
    hooks: &'a MailboxTestHooks,
    delivery: Delivery<'a>,
    result: Option<Result<(), String>>,
    start: Instant,
    reason: &'static str,
}

impl Probe<'_> {
    fn events(&self, point: &str) -> Vec<WaitEvent> {
        self.hooks
            .replacement
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| e.point == point)
            .cloned()
            .collect()
    }

    async fn poll(&mut self, n: usize) {
        for _ in 0..n {
            if self.result.is_some() {
                return;
            }
            if let std::task::Poll::Ready(r) = futures::poll!(self.delivery.as_mut()) {
                self.result = Some(r);
                return;
            }
            tokio::task::yield_now().await;
        }
    }

    // Stop at the first poll that records the pause, before sampling idle work.
    async fn poll_to_pause(&mut self, previous: usize) {
        for _ in 0..64 {
            self.poll(1).await;
            if self.result.is_some() || self.events(self.reason).len() > previous {
                break;
            }
        }
    }

    async fn pending(&mut self, n: usize) {
        self.poll(32).await;
        assert_eq!(
            self.events(self.reason).len(),
            n,
            "{} attempts at fixed time",
            self.reason
        );
        assert!(self.result.is_none(), "{:?}", self.result);
    }

    async fn until(&mut self, t: Instant, n: usize, point: &str, window: &mut Window) {
        advance((t - MS).duration_since(Instant::now())).await;
        self.pending(n).await;
        if !point.is_empty() && point != self.reason {
            assert!(self.events(point).is_empty());
        }
        window.quiet();
        for _ in 0..2 {
            advance(MS).await;
            if point == self.reason {
                self.poll_to_pause(n).await;
            } else {
                self.poll(64).await;
            }
            if point.is_empty() {
                if self.result.is_some() {
                    return;
                }
            } else if let Some(event) =
                self.events(point)
                    .get(if point == self.reason { n } else { 0 })
            {
                assert!((t..=t + MS).contains(&event.at));
                return;
            }
        }
        panic!("missing {point} at {t:?}: {:?}", self.result);
    }
}

async fn resources(child: &ChildFixture) {
    let app = child.fixture.app.handle().clone();
    let task = tokio::spawn(async move {
        let store = app.state::<crate::api::message_store::MessageStoreState>();
        let gate = store.target_gate.as_ref().unwrap();
        let target = wake_message_to_target().to;
        let _stripe = gate.acquire_target_lock(&target).await.unwrap();
        let _exact = gate.acquire_exact(&target).await;
        let _permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        drop(app.state::<Arc<Mutex<PtyManager>>>().try_lock().unwrap());
    });
    for _ in 0..128 {
        if task.is_finished() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(task.is_finished(), "resources held");
    task.await.unwrap();
}

impl Probe<'_> {
    async fn blocked_reader(
        &mut self,
        child: &ChildFixture,
        case: &'static str,
        next: Instant,
        window: &mut Window,
    ) {
        let app = child.fixture.app.handle();
        let sessions = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
        let writer = if case.starts_with("carry") {
            let (open, barrier) = tokio::sync::oneshot::channel();
            self.hooks.replacement.lock().unwrap().barrier = Some(barrier);
            self.until(next, 1, "between", window).await;
            let writer = sessions.write().await;
            open.send(()).unwrap();
            self.pending(1).await;
            assert_eq!(self.events("carry").len(), 1);
            writer
        } else {
            let writer = sessions.write().await;
            self.until(next, 1, "list", window).await;
            writer
        };
        self.pending(1).await;
        window.cut(None);
        if case.ends_with("shutdown") {
            app.state::<ShutdownSignal>().trigger();
            self.poll(64).await;
            assert!(Instant::now() <= next + MS);
        } else {
            self.until(self.start + BUDGET, 1, "", window).await;
        }
        assert!(self.result.is_some());
        drop(writer);
    }
    fn script_case(&self, case: &'static str) {
        let mut script = self.hooks.replacement.lock().unwrap();
        if matches!(case, "callback" | "expired") {
            script.mode = "";
        }
        script.cancel = match case {
            "live_shutdown" => "inject",
            "live_success" => "injected",
            "expired" | "callback" | "permit" | "exact" => case,
            _ => "",
        };
    }
    async fn admission(
        &mut self,
        child: &ChildFixture,
        msg: &OutboxMessage,
        case: &'static str,
        next: Instant,
        window: &mut Window,
    ) {
        let app = child.fixture.app.handle();
        let hooks = self.hooks;
        let store = app.state::<crate::api::message_store::MessageStoreState>();
        let gate = store.target_gate.as_ref().unwrap();
        let _exact = match case {
            "exact" => Some(gate.acquire_exact(&msg.to).await),
            _ => None,
        };
        let _permit = if case == "permit" {
            Some(crate::session::manager::acquire_carrier_mutation_permit().await)
        } else {
            None
        };
        let cwd = &child.fixture.target_cwd;
        let away = cwd.with_extension("away");
        if case.ends_with("authority") {
            std::fs::rename(cwd, &away).unwrap();
            std::fs::create_dir(cwd).unwrap();
        }
        if case.starts_with("live") {
            let id =
                add_mailbox_session_with_shell(app, cwd, "live", "bash", SessionStatus::Idle).await;
            hooks.pty_presence.lock().unwrap().insert(id, true);
        }
        window.cut(None);
        self.script_case(case);
        if matches!(case, "permit" | "exact") {
            self.until(next, 1, "blocked", window).await;
            self.pending(1).await;
            app.state::<ShutdownSignal>().trigger();
            self.poll(64).await;
            assert!(self.result.is_some());
        } else if case == "expired" {
            self.until(next, 1, "expired", window).await;
            assert_eq!(Instant::now(), self.start + BUDGET);
        } else {
            self.until(next, 1, "", window).await;
        }
        if case.ends_with("authority") {
            std::fs::remove_dir(cwd).unwrap();
            std::fs::rename(away, cwd).unwrap();
        } else if case == "live_success" {
            self.result.take().unwrap().unwrap();
            assert!(app.state::<ShutdownSignal>().is_cancelled());
            assert_eq!(self.events("injected").len(), 1);
            assert_eq!(hooks.inject_calls.lock().unwrap().len(), 1);
            assert!(self.events("accepted").is_empty());
            return;
        }
        window.cut(None);
    }

    async fn last_round(&mut self, window: &mut Window, first: &Counts, rounds: &[Counts]) {
        let end = self.start + BUDGET;
        self.until(end, 4, "", window).await;
        assert!((end..=end + MS).contains(&Instant::now()));
        assert_eq!(self.events("authority").len(), 4);
        assert_eq!(self.events(self.reason).len(), 4);
        let lists = if self.reason == "relist" { 3 } else { 0 };
        assert_eq!(self.events("list").len(), lists);
        let prepared = usize::from(self.reason == "waiting");
        assert_eq!(self.events("prepared").len(), prepared);
        for (op, limit) in first {
            let total: usize = rounds.iter().filter_map(|r| r.get(op)).sum();
            assert!(total <= 4 * limit, "{op}: {total}");
        }
    }

    async fn rounds(
        &mut self,
        child: &ChildFixture,
        msg: &OutboxMessage,
        case: &'static str,
        window: &mut Window,
        baseline: &mut Vec<Counts>,
        first: Counts,
    ) {
        let app = child.fixture.app.handle();
        let reason = self.reason;
        let end = self.start + BUDGET;
        assert_eq!(self.events(reason).len(), 1, "{:?}", self.result);
        for op in ["discovery", "capture_project_settings"] {
            assert!(first.get(op).is_some_and(|n| *n > 0), "{first:?}");
        }
        let elapsed = if case == "slow" { 500 } else { 0 };
        assert_eq!(self.events(reason)[0].at, self.start + MS * elapsed);
        resources(child).await;
        let mut rounds = vec![first.clone()];
        for (i, ms) in [500, 1000, 2000, 2000].into_iter().enumerate() {
            let pause = self.events(reason)[i].clone();
            assert_eq!(pause.delay, MS * ms);
            assert_eq!(pause.deadline, end);
            assert_eq!(pause.id, msg.id);
            self.pending(i + 1).await;
            window.quiet();
            let next = pause.at + pause.delay;
            match case {
                "list_shutdown" | "list_deadline" | "carry_shutdown" | "carry_deadline" => {
                    self.blocked_reader(child, case, next, window).await;
                    break;
                }
                "permit" | "exact" | "callback" | "expired" | "authority" | "live_authority"
                | "live_shutdown" | "live_success" => {
                    self.admission(child, msg, case, next, window).await;
                    break;
                }
                "shutdown" => {
                    app.state::<ShutdownSignal>().trigger();
                    break;
                }
                "recover" => {
                    self.hooks.replacement.lock().unwrap().mode = "";
                    self.until(next, 1, "accepted", window).await;
                    break;
                }
                _ => {}
            }
            if i == 3 {
                self.last_round(window, &first, &rounds).await;
                if baseline.is_empty() {
                    *baseline = rounds;
                } else {
                    assert_eq!(*baseline, rounds);
                }
                break;
            }
            self.until(next, i + 1, reason, window).await;
            let counts = window.cut(None);
            for (op, n) in &counts {
                let limit = first.get(op).unwrap_or(&0);
                assert!(n <= limit, "{counts:?} vs {first:?}");
            }
            rounds.push(counts);
        }
    }
    async fn success(&mut self, child: &ChildFixture, msg: &OutboxMessage) {
        let app = child.fixture.app.handle();
        let end = self.start + BUDGET;
        let body = msg.body.as_bytes();
        let body_write = |w: &[u8]| w.windows(body.len()).any(|s| s == body);
        // Freeze setup time until the body reaches the PTY, then drive submit timers.
        let started = std::time::Instant::now();
        let mut submitting = false;
        while self.result.is_none() {
            assert!(started.elapsed() < WAIT, "worker completion");
            self.poll(32).await;
            if !submitting {
                // Earlier PTY reads can contend with the creation worker’s try_lock.
                let binding = {
                    let receipts = child.control.receipts.lock().unwrap();
                    receipts
                        .iter()
                        .find(|r| r.cut == Cut::AdapterReturned)
                        .and_then(|r| r.binding)
                };
                submitting = binding.is_some_and(|b| {
                    let writes = mock_pty_writes_for(app, b.session_id());
                    writes.iter().any(|w| body_write(w))
                });
            }
            if submitting && Instant::now() < end {
                advance((end - Instant::now()).min(10 * MS)).await;
            }
        }
        self.result.take().unwrap().unwrap();
        tokio::time::resume();
        let returned = retained_source_wait_cut(&child.control, Cut::AdapterReturned).await;
        let id = returned.binding.unwrap().session_id();
        let writes = mock_pty_writes_for(app, id);
        let count = writes.iter().filter(|w| body_write(w)).count();
        assert_eq!(count, 1, "{writes:?}");
        assert_eq!(self.events("accepted").len(), 1);
    }

    /// Checks how the delivery failed. Returns the text that its error must have.
    fn failure(&mut self, case: &str) -> &'static str {
        let expected = match case {
            "authority" | "live_authority" => "Wake source authority changed before replacement",
            "permit" | "exact" | "callback" | "live_shutdown" | "shutdown" | "list_shutdown"
            | "carry_shutdown" => "stage=shutdown",
            _ => "stage=deadline",
        };
        let error = self.result.take().expect("termination").unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(!is_permanent_delivery_error(&error));
        expected
    }
    /// After a failed delivery, more time brings no more work.
    async fn stays_ended(&self, window: &mut Window) {
        let events = self.hooks.replacement.lock().unwrap().events.clone();
        advance(BUDGET * 2).await;
        tokio::task::yield_now().await;
        window.quiet();
        assert_eq!(self.hooks.replacement.lock().unwrap().events, events);
        assert!(self.events("accepted").is_empty());
        assert!(self.hooks.inject_calls.lock().unwrap().is_empty());
    }
}

const BUDGET: Duration = Duration::from_secs(5);
async fn exercise(reason: &'static str, worker: bool, case: &'static str) {
    let mut window = Window::install();
    let child = child_fixture(None).await;
    let app = child.fixture.app.handle();
    let poller = &child.poller;
    if case != "no_token" {
        assert!(app.manage(ShutdownSignal::new()));
    } else {
        assert!(app.shutdown_opt().is_none());
    }
    let hooks = poller.test_hooks.as_ref().unwrap();
    *hooks.wake_delivery_deadline.lock().unwrap() = Some(BUDGET);
    let validated = ValidatedWake {
        message: wake_message_to_target(),
        response: None,
    };
    let msg = &validated.message;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join(format!("{}.json", msg.id));
    let claim = crate::phone::mailbox::handoff::wake_claim_path(&source);
    let receipt = crate::phone::types::outbox_delivered_receipt(dir.path(), &msg.id);
    let original = serde_json::to_vec(msg).unwrap();
    std::fs::write(&source, &original).unwrap();
    // Complete first-load migrations before comparing normal and delayed logging.
    let _ = crate::config::teams::discover_teams();
    window.cut(None);
    tokio::time::pause();
    let mut baseline = Vec::new();
    for iteration in 0..=usize::from(matches!(case, "stable" | "retry")) {
        let retry = case == "retry" && iteration == 1;
        {
            let mut script = hooks.replacement.lock().unwrap();
            script.events.clear();
            script.mode = if retry { "" } else { reason };
            script.slow_worker = case == "slow";
            script.signal = app.shutdown_opt().cloned();
        }
        if worker {
            std::fs::rename(&source, &claim).unwrap();
        }
        window.initial = window.offset;
        let delay = (case == "stable" && iteration == 1).then(|| window.delay());
        let mut probe = Probe {
            hooks,
            reason,
            start: Instant::now(),
            result: None,
            delivery: if worker {
                Box::pin(deliver_claimed_wake(
                    poller, app, &claim, &source, &validated,
                ))
            } else {
                Box::pin(async { poller.deliver_wake(app, msg).await.map(|_| ()) })
            },
        };
        if !retry {
            probe.poll_to_pause(0).await;
            let first = window.cut(delay);
            probe
                .rounds(&child, msg, case, &mut window, &mut baseline, first)
                .await;
        }
        if case == "live_success" {
            break;
        }
        if retry || case == "recover" {
            probe.success(&child, msg).await;
            assert!(receipt.exists() && !claim.exists() && !source.exists());
            window.cut(None);
            close_child(&child.coordinator).await;
            return;
        }
        probe.poll(128).await;
        let expected = probe.failure(case);
        window.quiet();
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert!(!receipt.exists() && !claim.exists());
        resources(&child).await;
        probe.stays_ended(&mut window).await;
        if !case.ends_with("authority") {
            window.diagnostics(reason, expected);
        }
    }
    tokio::time::resume();
    close_child(&child.coordinator).await;
}

macro_rules! wake_case {
    ($name:ident,$reason:literal,$worker:literal,$case:literal) => {
        #[tokio::test(flavor = "current_thread")]
        async fn $name() {
            if std::env::var_os(CHILD).is_none() {
                let name = concat!("phone::mailbox::tests::stuck_wake::", stringify!($name));
                run_child(name).await;
            } else {
                exercise($reason, $worker, $case).await;
            }
        }
    };
}
wake_case!(issue_6041_no_carrier, "no_carrier", false, "stable");
wake_case!(issue_6041_waiting, "waiting", false, "stable");
wake_case!(issue_6041_relist, "relist", false, "stable");
wake_case!(issue_6041_worker_no_carrier, "no_carrier", true, "stable");
wake_case!(issue_6041_worker_waiting, "waiting", true, "stable");
wake_case!(issue_6041_worker_relist, "relist", true, "stable");
wake_case!(issue_6041_no_token, "waiting", false, "no_token");
wake_case!(issue_6041_shutdown, "waiting", true, "shutdown");
wake_case!(issue_6041_recover, "waiting", true, "recover");
wake_case!(issue_6041_retry, "no_carrier", true, "retry");
wake_case!(issue_6041_list_shutdown, "relist", false, "list_shutdown");
wake_case! { issue_6041_worker_list_shutdown, "relist", true, "list_shutdown" }
wake_case!(issue_6041_list_deadline, "relist", false, "list_deadline");
wake_case! { issue_6041_worker_list_deadline, "relist", true, "list_deadline" }
wake_case!(issue_6041_carry_shutdown, "relist", false, "carry_shutdown");
wake_case! { issue_6041_worker_carry_shutdown, "relist", true, "carry_shutdown" }
wake_case!(issue_6041_carry_deadline, "relist", false, "carry_deadline");
wake_case! { issue_6041_worker_carry_deadline, "relist", true, "carry_deadline" }
wake_case!(issue_6041_authority, "waiting", false, "authority");
wake_case!(issue_6041_live_authority, "relist", false, "live_authority");
wake_case!(issue_6041_live_shutdown, "relist", false, "live_shutdown");
wake_case!(issue_6041_live_success, "relist", false, "live_success");
wake_case!(issue_6041_exact, "waiting", false, "exact");
wake_case!(issue_6041_permit, "waiting", false, "permit");
wake_case!(issue_6041_callback, "waiting", false, "callback");
wake_case!(issue_6041_expired, "waiting", false, "expired");
wake_case!(issue_6041_worker_budget, "waiting", true, "slow");

mod retained_create;
mod selection_event;
