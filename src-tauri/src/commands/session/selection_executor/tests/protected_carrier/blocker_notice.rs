//! Blocker-notice proof suite (Suite A): negative cases, commit-Busy delivery,
//! closed catalog and privacy, D18 policy preservation, real-Codex post-notice
//! close, and dedup/reset/cap-4096 semantics.

mod races;

use super::super::native_fixture::{test_busy, PortTestBackend};
use super::closing::{exact, owners};
use super::{complete_isolated, run_isolated, run_isolated_case, ProtectedFixture};
use crate::commands::session::destroy::execute_owned_response_close;
use crate::config::settings::SettingsState;
use crate::phone::mailbox::pty_observation::PtyAuthorityState;
use crate::phone::mailbox::response_observation::{
    ResponseAdmissionState, ResponseCompletionState,
};
use crate::phone::mailbox::MailboxPoller;
use crate::phone::types::OutboxMessage;
use crate::pty::backend::PtyBackend;
use crate::pty::inject::BlockedCloseTarget;
use crate::pty::manager::{
    PtyManager, ResponseCloseError, ResponseCloseState, ResponseRouteIdentity, ReturnDeliveryProof,
    ReturnObservationContext,
};
use crate::pty::response_close::{Blocker, DetachedWork};
use crate::session::manager::SessionManager;
use crate::session::selection::response_close::ResponseEffectRegistry;
use crate::session::selection::{response_close_registration, SelectionCoordinator};
use crate::session::session::{Session, SessionStatus};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;
use uuid::Uuid;

const PREFIX: &str =
    "commands::session::selection_executor::tests::protected_carrier::blocker_notice::";
const DIAG_TARGET: &str = "agentscommander_lib::response_close_diag";
const INJECT_TARGET: &str = "agentscommander_lib::pty::inject";

pub(super) type NoticeLog = Arc<Mutex<Vec<(String, String)>>>;

struct NoticeLogger(NoticeLog);
impl log::Log for NoticeLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == DIAG_TARGET || metadata.target().starts_with(INJECT_TARGET)
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            self.0
                .lock()
                .unwrap()
                .push((record.target().to_owned(), record.args().to_string()));
        }
    }
    fn flush(&self) {}
}

pub(super) fn install_notice_logger() -> NoticeLog {
    let log = Arc::new(Mutex::new(Vec::new()));
    log::set_logger(Box::leak(Box::new(NoticeLogger(log.clone())))).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    log
}

pub(super) fn diag_records(log: &NoticeLog, stage: &str) -> Vec<BTreeMap<String, String>> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(target, _)| target == DIAG_TARGET)
        .map(|(_, line)| {
            line.split_whitespace()
                .filter_map(|field| {
                    field
                        .split_once('=')
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                })
                .collect::<BTreeMap<_, _>>()
        })
        .inspect(|record| assert!(!record.contains_key("token"), "token leaked: {record:?}"))
        .filter(|record| record.get("stage").is_some_and(|value| value == stage))
        .collect()
}

pub(super) fn inject_lines(log: &NoticeLog) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|(target, _)| target.starts_with(INJECT_TARGET))
        .map(|(_, line)| line.clone())
        .collect()
}

pub(super) fn assert_no_privacy_leaks(log: &NoticeLog, forbidden: &[&str]) {
    let lines: Vec<String> = log.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
    for needle in forbidden {
        assert!(!needle.is_empty());
        for line in &lines {
            assert!(
                !line.contains(needle),
                "leaked {needle:?} in log line: {line}"
            );
        }
    }
}

pub(super) fn assert_barrier_untouched(rx: &mut tokio::sync::oneshot::Receiver<()>, msg: &str) {
    assert!(
        matches!(
            rx.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ),
        "{msg}"
    );
}

pub(super) fn expected_notice_text(label: &str, pid: u32, count: usize) -> String {
    format!(
        "Se intentó cerrar tu sesión. Lo impide {label} (PID {pid}). \
         Hay {count} procesos bloqueantes. Verificá su identidad. \
         Respetá el trabajo en curso. Si lo iniciaste intencionalmente y \
         confirmás que quedó colgado, cerralo. Si necesitás intervención, \
         avisá al usuario según tus instrucciones."
    )
}

pub(super) fn assert_notice_written_once(writes: &[Vec<u8>], expected_text: &str) {
    assert_eq!(writes.len(), 3, "expected text + 2 enters: {writes:?}");
    assert_eq!(writes[0].as_slice(), expected_text.as_bytes());
    assert_eq!(writes[1].as_slice(), b"\r");
    assert_eq!(writes[2].as_slice(), b"\r");
}

pub(super) fn busy_with(pid: u32, start: u64, label: &'static str, count: usize) -> DetachedWork {
    DetachedWork::Busy {
        count,
        first: Blocker { pid, start, label },
    }
}

#[derive(Clone)]
struct NoticeHost {
    sessions: Arc<tokio::sync::RwLock<SessionManager>>,
    routes: Arc<Mutex<PtyManager>>,
    settings: SettingsState,
    tracker: ResponseCloseState,
    coordinator: SelectionCoordinator,
}

impl PtyAuthorityState for NoticeHost {
    fn pty_sessions(&self) -> &Arc<tokio::sync::RwLock<SessionManager>> {
        &self.sessions
    }
    fn pty_routes(&self) -> &Arc<Mutex<PtyManager>> {
        &self.routes
    }
    fn pty_settings(&self) -> &SettingsState {
        &self.settings
    }
}
impl ResponseAdmissionState for NoticeHost {
    fn response_tracker(&self) -> Option<&ResponseCloseState> {
        Some(&self.tracker)
    }
}
impl ResponseCompletionState for NoticeHost {
    fn response_selection(&self) -> Option<&SelectionCoordinator> {
        Some(&self.coordinator)
    }
}

pub(super) struct NoticeHarness {
    pub(super) f: ProtectedFixture,
    poller: Arc<MailboxPoller>,
    host: NoticeHost,
    pub(super) tracker: ResponseCloseState,
    pub(super) member: ResponseRouteIdentity,
    pub(super) leader: ResponseRouteIdentity,
    outbox: PathBuf,
    pub(super) log: NoticeLog,
}

impl NoticeHarness {
    pub(super) async fn start_codex() -> Self {
        Self::start_with(true).await
    }
    pub(super) async fn start_plain() -> Self {
        Self::start_with(false).await
    }
    async fn start_with(codex: bool) -> Self {
        let log = install_notice_logger();
        let f = if codex {
            ProtectedFixture::new_codex().await
        } else {
            ProtectedFixture::new(false).await
        };
        let (tracker, member, leader, _past) = f.prepare_policy(1).await;
        f.remember_registration(&tracker, member.clone(), leader.clone());
        let host = NoticeHost {
            sessions: f.native.manager.clone(),
            routes: f.native.pty.clone(),
            settings: f.native.app.state::<SettingsState>().inner().clone(),
            tracker: tracker.clone(),
            coordinator: f.native.coordinator.clone(),
        };
        let outbox = f.native.cwd.path().join("outbox");
        std::fs::create_dir_all(&outbox).unwrap();
        Self {
            f,
            poller: Arc::new(MailboxPoller::delivery_only_for_tests()),
            host,
            tracker,
            member,
            leader,
            outbox,
            log,
        }
    }

    pub(super) fn backend(&self) -> &Arc<PortTestBackend> {
        &self.f.native.backend
    }
    pub(super) fn clear_logs(&self) {
        self.log.lock().unwrap().clear();
    }
    pub(super) async fn session(&self, id: Uuid) -> Session {
        self.f
            .native
            .manager
            .read()
            .await
            .get_session(id)
            .await
            .unwrap()
    }

    fn make_message(&self, label: &str) -> (PathBuf, OutboxMessage, String) {
        let id = Uuid::new_v4().to_string();
        let value = serde_json::json!({
            "id": id,
            "token": self.member.token.to_string(),
            "from": self.member.target,
            "to": self.leader.target,
            "body": label,
            "timestamp": "2026-12-31T00:00:00Z"
        });
        let content = value.to_string();
        let msg: OutboxMessage = serde_json::from_value(value).unwrap();
        (
            self.outbox.join(format!("{label}-{}.json", msg.id)),
            msg,
            content,
        )
    }

    pub(super) async fn admit(&self, label: &str) -> (PathBuf, ReturnObservationContext) {
        let (path, msg, content) = self.make_message(label);
        let work = self
            .poller
            .admit_response_source(&self.host, &path, &msg, true, &content)
            .await
            .expect("authenticated return must admit");
        (path, work.return_context.expect("return context"))
    }
    pub(super) async fn deliver(&self, path: &Path) {
        self.poller
            .complete_response_delivery(&self.host, path)
            .await;
    }
    pub(super) async fn report(&self, label: &str) -> (PathBuf, ReturnObservationContext) {
        let (path, ctx) = self.admit(label).await;
        self.deliver(&path).await;
        (path, ctx)
    }
    pub(super) async fn restore_idle(&self) {
        let manager = self.f.native.manager.read().await.clone();
        manager.mark_idle(self.member.session_id).await;
        self.tracker
            .observe_detector(self.member.session_id, false, Instant::now());
    }
    pub(super) async fn poll_now(&self) {
        crate::commands::session::selection_executor::poll_response_close(
            self.f.native.app.handle(),
        )
        .await;
        self.f.native.coordinator.snapshot().await.unwrap();
    }
    pub(super) async fn poll(&self) {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        self.poll_now().await;
    }

    pub(super) async fn assert_open(&self) {
        let id = self.member.session_id;
        assert_eq!(self.backend().kill_count(id), 0);
        assert!(self.backend().has_session(id));
        assert!(owners(&self.f).is_empty());
        assert!(response_close_registration(id).is_some());
        assert!(!matches!(
            self.session(id).await.status,
            SessionStatus::Exited(_)
        ));
    }
    pub(super) async fn assert_closed(&self) {
        let id = self.member.session_id;
        assert_eq!(self.backend().kill_count(id), 1);
        assert!(!self.backend().has_session(id));
        assert!(owners(&self.f).is_empty());
        assert!(response_close_registration(id).is_none());
        assert_eq!(self.session(id).await.status, SessionStatus::Exited(0));
    }

    pub(super) async fn finish(self) {
        self.f.native.coordinator.close_and_join().await;
    }
}

pub(super) async fn run_cases<F, Fut>(name: &str, count: usize, mut case_fn: F)
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    if std::env::var("AC_P17_CARRIER_CHILD").is_ok() {
        let case: usize = std::env::var("AC_WORK_VETO_CASE").unwrap().parse().unwrap();
        run_isolated_case(name, Some(case), async {
            case_fn(case).await;
            complete_isolated(name);
        })
        .await;
        return;
    }
    for case in 0..count {
        run_isolated_case(name, Some(case), std::future::pending::<()>()).await;
    }
}

// Group 1 — Negative cases (9 sub-cases)

async fn negative_pre_commit_case(h: &NoticeHarness, case: usize) {
    let id = h.member.session_id;
    match case {
        0 => {
            h.backend().set_work(test_busy(1));
            let (p1, _) = h.admit("m1").await;
            h.backend().set_work(DetachedWork::Clear);
            h.deliver(&p1).await;
            h.clear_logs();
            h.poll().await;
        }
        1 => {
            h.report("m1").await;
            h.backend().script_work([test_busy(1), DetachedWork::Clear]);
            h.clear_logs();
            h.poll().await;
        }
        2 => {
            let (_p1, _) = h.admit("m1").await;
            h.backend().set_work(test_busy(1));
            h.clear_logs();
            h.poll().await;
        }
        3 => {
            h.report("m1").await;
            h.backend().set_work(test_busy(1));
            h.f.native.manager.read().await.mark_busy(id).await;
            h.tracker.observe_detector(id, true, Instant::now());
            h.clear_logs();
            h.poll().await;
        }
        4 => {
            h.report("m1").await;
            h.backend().set_work(test_busy(1));
            h.f.native
                .app
                .state::<SettingsState>()
                .write()
                .await
                .response_close_enabled = false;
            h.tracker.apply_settings(false, 1, Instant::now());
            h.clear_logs();
            h.poll().await;
        }
        5 => {
            h.f.native
                .app
                .state::<SettingsState>()
                .write()
                .await
                .response_close_idle_seconds = 60;
            h.tracker.apply_settings(true, 60, Instant::now());
            h.report("m1").await;
            h.backend().set_work(test_busy(1));
            h.clear_logs();
            h.poll_now().await;
        }
        _ => unreachable!(),
    }
}

async fn negative_commit_case(h: &NoticeHarness, case: usize) {
    let id = h.member.session_id;
    match case {
        6 => {
            h.report("m1").await;
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let ticket = h.tracker.select_ticket(id, Instant::now()).unwrap();
            h.tracker.observe_raw_output(id, Instant::now());
            h.backend().set_work(test_busy(1));
            h.clear_logs();
            let tx = h.f.native.transaction();
            execute_owned_response_close(&tx, ticket).await.unwrap();
        }
        7 => {
            let (_p1, m1) = h.report("m1").await;
            assert!(h
                .tracker
                .note_detached_work(m1.work_mark(), test_busy(1), "t"));
            h.backend().set_work(DetachedWork::Clear);
            h.clear_logs();
            h.poll().await;
            let hist: Vec<_> = diag_records(&h.log, "work_veto")
                .into_iter()
                .filter(|r| r.get("source").is_some_and(|s| s == "commit"))
                .collect();
            assert_eq!(hist.len(), 1, "{hist:?}");
            exact(&hist[0], "outcome", "historical");
        }
        8 => {
            h.report("m1").await;
            h.backend().script_work([
                DetachedWork::Clear,
                DetachedWork::Unknown {
                    reason: "proc_read_error",
                },
            ]);
            h.clear_logs();
            h.poll().await;
        }
        _ => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn negative_cases_emit_zero_child_block_logs_and_zero_writes() {
    let name = format!("{PREFIX}negative_cases_emit_zero_child_block_logs_and_zero_writes");
    run_cases(&name, 9, |case| async move {
        let h = NoticeHarness::start_codex().await;
        if case <= 5 {
            negative_pre_commit_case(&h, case).await;
        } else {
            negative_commit_case(&h, case).await;
        }
        h.assert_open().await;
        assert!(diag_records(&h.log, "child_block").is_empty());
        assert!(diag_records(&h.log, "child_block_notice").is_empty());
        assert!(h.backend().written_bytes(h.member.session_id).is_empty());
        assert!(h.backend().written_bytes(h.leader.session_id).is_empty());
        h.finish().await;
    })
    .await;
}

// Group 2 — Validated commit Busy, catalog, forged label, privacy

async fn run_catalog_and_privacy_case(case: usize) {
    let (raw_label, code, text_label, pid, count) = match case {
        0 => (
            "codebase-memory-mcp",
            "codebase-memory-mcp",
            "codebase-memory-mcp",
            4242,
            3,
        ),
        1 => (
            "codebase-memory",
            "codebase-memory",
            "codebase-memory",
            5151,
            1,
        ),
        2 => (
            "codex-code-mode-host",
            "codex-code-mode-host",
            "codex-code-mode-host",
            6262,
            2,
        ),
        3 => (
            "SECRET_COMM --token=/home/secret/cred.key",
            "unknown",
            "proceso desconocido",
            7373,
            4,
        ),
        _ => unreachable!(),
    };
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    h.report("m1").await;
    h.backend().script_work([
        DetachedWork::Clear,
        busy_with(pid, 11 + case as u64, raw_label, count),
    ]);
    h.clear_logs();
    h.poll().await;
    h.assert_open().await;

    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    exact(&blocks[0], "member", id);
    exact(&blocks[0], "count", count);
    exact(&blocks[0], "pid", pid);
    exact(&blocks[0], "label", code);

    let notices = diag_records(&h.log, "child_block_notice");
    assert_eq!(notices.len(), 1, "{notices:?}");
    exact(&notices[0], "nonce", &blocks[0]["nonce"]);
    exact(&notices[0], "member", id);
    exact(&notices[0], "outcome", "sent");
    exact(&notices[0], "partial", false);

    let expected = expected_notice_text(text_label, pid, count);
    assert_notice_written_once(&h.backend().written_bytes(id), &expected);
    assert!(h.backend().written_bytes(h.leader.session_id).is_empty());
    assert!(inject_lines(&h.log).is_empty());

    let token_str = h.member.token.to_string();
    let cwd_str = h.f.native.cwd.path().to_string_lossy().into_owned();
    let mut forbidden = vec![
        token_str.as_str(),
        cwd_str.as_str(),
        "Se intentó cerrar",
        "SECRET_COMM",
        "/home/secret/cred.key",
        "--token",
        "scripted_write_failure",
    ];
    if case != 2 {
        forbidden.push("codex");
    }
    assert_no_privacy_leaks(&h.log, &forbidden);
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validated_commit_busy_catalog_forged_label_and_privacy() {
    let name = format!("{PREFIX}validated_commit_busy_catalog_forged_label_and_privacy");
    run_cases(&name, 4, run_catalog_and_privacy_case).await;
}

// Group 3 — D18 policy preservation + ordinary writer control (real Codex)

async fn d18_commit_busy_preserves_policy() {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    let (_p1, m1) = h.report("m1").await;
    let m1_seq = ResponseCloseState::test_work_mark_sequence(m1.work_mark());
    let (nonce_before, epoch_before, has_success, veto_before) =
        h.tracker.test_policy_snapshot(id).unwrap();
    assert!(has_success && veto_before == 0);

    BlockedCloseTarget::clear_pre_proof_barrier_for_test();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    BlockedCloseTarget::arm_pre_proof_barrier_for_test(entered_tx, release_rx);

    h.backend().script_work([DetachedWork::Clear, test_busy(1)]);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let app = h.f.native.app.handle().clone();
    let coord = h.f.native.coordinator.clone();
    let task = tokio::spawn(async move {
        crate::commands::session::selection_executor::poll_response_close(&app).await;
        coord.snapshot().await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), entered_rx)
        .await
        .unwrap()
        .unwrap();

    let mid = h.tracker.test_policy_snapshot(id).unwrap();
    assert_eq!((mid.0, mid.1, mid.2), (nonce_before, epoch_before, false));
    assert!(mid.3 >= m1_seq && h.tracker.test_writer_count(id) == 0);

    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(h.tracker.test_policy_snapshot(id), Some(mid));
    assert_eq!(h.tracker.test_writer_count(id), 0);
    let expected = expected_notice_text("codebase-memory-mcp", 42, 1);
    assert_notice_written_once(&h.backend().written_bytes(id), &expected);
    h.assert_open().await;

    h.restore_idle().await;
    h.report("m2").await;
    h.poll().await;
    h.assert_closed().await;
    h.finish().await;
}

async fn d18_historical_twin_and_ordinary_control(ordinary_control: bool) {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    if ordinary_control {
        h.report("m1").await;
        assert!(h.tracker.test_policy_snapshot(id).is_some());
        let permit = PtyManager::acquire_input_writer(&h.f.native.pty, id)
            .await
            .unwrap();
        assert!(h.tracker.test_policy_snapshot(id).is_none());
        drop(permit);
        h.poll().await;
        h.assert_open().await;
    } else {
        h.backend().set_work(test_busy(1));
        let (p1, m1) = h.admit("m1").await;
        let m1_seq = ResponseCloseState::test_work_mark_sequence(m1.work_mark());
        let (nonce_before, epoch_before, _, _) = h.tracker.test_policy_snapshot(id).unwrap();
        h.backend().set_work(DetachedWork::Clear);
        h.deliver(&p1).await;
        h.clear_logs();
        h.poll().await;
        h.assert_open().await;
        assert!(h.backend().written_bytes(id).is_empty());
        assert!(diag_records(&h.log, "child_block").is_empty());
        let after = h.tracker.test_policy_snapshot(id).unwrap();
        assert_eq!(
            (after.0, after.1, after.2),
            (nonce_before, epoch_before, false)
        );
        assert!(after.3 >= m1_seq);
        h.report("m2").await;
        h.poll().await;
        h.assert_closed().await;
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn d18_policy_preservation_and_ordinary_writer_control() {
    let name = format!("{PREFIX}d18_policy_preservation_and_ordinary_writer_control");
    run_cases(&name, 3, |case| async move {
        match case {
            0 => d18_commit_busy_preserves_policy().await,
            1 => d18_historical_twin_and_ordinary_control(false).await,
            2 => d18_historical_twin_and_ordinary_control(true).await,
            _ => unreachable!(),
        }
    })
    .await;
}

// Group 4 — Real Codex end-to-end close after notice and work end

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_codex_closes_on_clean_report_after_blocked_close_notice_and_work_end() {
    let name = format!(
        "{PREFIX}real_codex_closes_on_clean_report_after_blocked_close_notice_and_work_end"
    );
    run_isolated(&name, async {
        let h = NoticeHarness::start_codex().await;
        let id = h.member.session_id;
        let row = h.session(id).await;
        assert_eq!(
            (row.shell.as_str(), row.agent_id.as_deref()),
            ("codex", Some("codex"))
        );

        h.backend().set_work(test_busy(1));
        let (nonce_before, epoch_before, _, _) = h.tracker.test_policy_snapshot(id).unwrap();
        let (_p1, m1) = h.report("m1").await;
        let m1_seq = ResponseCloseState::test_work_mark_sequence(m1.work_mark());
        h.clear_logs();
        h.poll().await;
        h.assert_open().await;
        assert_eq!(diag_records(&h.log, "child_block").len(), 1);
        let expected = expected_notice_text("codebase-memory-mcp", 42, 1);
        assert_notice_written_once(&h.backend().written_bytes(id), &expected);
        let after = h.tracker.test_policy_snapshot(id).unwrap();
        assert_eq!(
            (after.0, after.1, after.2),
            (nonce_before, epoch_before, false)
        );
        assert!(after.3 >= m1_seq);

        h.restore_idle().await;
        h.clear_logs();
        h.report("m_mid").await;
        h.poll().await;
        h.assert_open().await;
        assert!(diag_records(&h.log, "child_block").is_empty());
        assert!(diag_records(&h.log, "child_block_notice").is_empty());
        assert_eq!(h.backend().written_bytes(id).len(), 3);

        let (p_late, m_late) = h.admit("m_late").await;
        let late_seq = ResponseCloseState::test_work_mark_sequence(m_late.work_mark());
        assert!(h.tracker.test_policy_snapshot(id).unwrap().3 >= late_seq);
        tokio::time::sleep(Duration::from_millis(1200)).await;
        h.backend().set_work(DetachedWork::Clear);
        h.deliver(&p_late).await;
        h.clear_logs();
        h.poll().await;
        h.assert_open().await;
        assert!(diag_records(&h.log, "child_block").is_empty());
        assert_eq!(h.backend().written_bytes(id).len(), 3);
        let hist: Vec<_> = diag_records(&h.log, "work_veto")
            .into_iter()
            .filter(|r| r.get("source").is_some_and(|s| s == "commit"))
            .collect();
        assert_eq!(hist.len(), 1, "{hist:?}");
        exact(&hist[0], "outcome", "historical");

        assert!(h.f.native.pty.lock().unwrap().has_session(id));
        let before = h.backend().written_bytes(id).len();
        assert!(h.backend().probe_live_input(id, b"ping").is_ok());
        assert_eq!(
            &h.backend().written_bytes(id)[before..],
            &[b"ping".to_vec()]
        );
        h.tracker.observe_raw_output(id, Instant::now());

        h.report("m2").await;
        h.poll().await;
        h.assert_closed().await;
        assert!(!h.f.native.pty.lock().unwrap().has_session(id));
        h.finish().await;
        complete_isolated(&name);
    })
    .await;
}

// Group 5 — Dedup, reset, cap 4096, repeat-at-cap, A/B/A

async fn dedup_initial_and_repeat(h: &NoticeHarness) {
    let id = h.member.session_id;
    h.backend()
        .set_work(busy_with(500, 10, "codebase-memory-mcp", 1));
    h.report("m1").await;
    h.clear_logs();
    h.poll().await;
    h.assert_open().await;
    assert_eq!(diag_records(&h.log, "child_block").len(), 1);
    assert_eq!(h.backend().written_bytes(id).len(), 3);
    assert_eq!(h.tracker.test_notified_len(id), 1);

    h.restore_idle().await;
    h.clear_logs();
    h.report("m2").await;
    h.poll().await;
    h.assert_open().await;
    assert!(diag_records(&h.log, "child_block").is_empty());
    assert!(diag_records(&h.log, "child_block_notice").is_empty());
    assert_eq!(h.backend().written_bytes(id).len(), 3);
}

async fn dedup_end_to_end() {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    dedup_initial_and_repeat(&h).await;

    h.backend()
        .set_work(busy_with(500, 11, "codebase-memory", 2));
    h.clear_logs();
    h.report("m3").await;
    h.poll().await;
    h.assert_open().await;
    let blocks = diag_records(&h.log, "child_block");
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    exact(&blocks[0], "pid", 500);
    exact(&blocks[0], "label", "codebase-memory");
    assert_eq!(h.backend().written_bytes(id).len(), 6);
    assert_eq!(h.tracker.test_notified_len(id), 2);

    h.restore_idle().await;
    h.backend().set_work(DetachedWork::Clear);
    h.report("m4").await;
    h.poll().await;
    h.assert_closed().await;
    h.finish().await;
}

fn commit_unit_step(
    h: &NoticeHarness,
    work: DetachedWork,
    historical: bool,
    past: Instant,
) -> (Result<Uuid, ResponseCloseError>, Option<DetachedWork>) {
    let id = h.member.session_id;
    let ctx = h
        .tracker
        .admit_return(
            &h.member,
            &h.leader,
            format!("unit-{}", Uuid::new_v4()),
            "unit-body".into(),
            past,
        )
        .unwrap();
    if historical {
        assert!(h
            .tracker
            .note_detached_work(ctx.work_mark(), test_busy(1), "u"));
    }
    h.tracker
        .observe_return_success(ReturnDeliveryProof { context: ctx }, past)
        .unwrap();
    let ticket = h.tracker.select_ticket(id, Instant::now()).unwrap();
    let mark = h.tracker.ticket_work_mark(&ticket).unwrap();
    let auth = PtyManager::authority_route_proof(&h.f.native.pty, id).unwrap();
    let mut validated_busy = None;
    let res = auth.try_commit_observed(
        &h.tracker,
        &ticket,
        Instant::now(),
        work,
        mark,
        &mut validated_busy,
    );
    (res, validated_busy)
}

async fn dedup_unit_cap_reset_and_aba() {
    let h = NoticeHarness::start_codex().await;
    let id = h.member.session_id;
    let past = Instant::now() - Duration::from_secs(120);
    let a = busy_with(10, 1, "codebase-memory-mcp", 1);
    let b = busy_with(20, 2, "codebase-memory", 1);

    assert_eq!(
        commit_unit_step(&h, a, false, past),
        (Err(ResponseCloseError::Unknown), Some(a))
    );
    assert_eq!(
        commit_unit_step(&h, b, false, past),
        (Err(ResponseCloseError::Unknown), Some(b))
    );
    assert_eq!(
        commit_unit_step(&h, a, false, past),
        (Err(ResponseCloseError::Unknown), None)
    );
    assert_eq!(h.tracker.test_notified_len(id), 2);

    let unk = DetachedWork::Unknown { reason: "err" };
    assert_eq!(
        commit_unit_step(&h, unk, false, past),
        (Err(ResponseCloseError::Unknown), None)
    );
    assert_eq!(h.tracker.test_notified_len(id), 2);
    assert_eq!(commit_unit_step(&h, a, false, past).1, None);

    assert_eq!(
        commit_unit_step(&h, DetachedWork::Clear, true, past),
        (Err(ResponseCloseError::Unknown), None)
    );
    assert_eq!(h.tracker.test_notified_len(id), 0);
    assert_eq!(commit_unit_step(&h, a, false, past).1, Some(a));

    let (seed_pid, seed_start) = h.tracker.test_seed_notified_to_cap(id);
    assert_eq!(h.tracker.test_notified_len(id), 4096);
    let repeat = busy_with(seed_pid, seed_start, "codebase-memory", 1);
    assert_eq!(commit_unit_step(&h, repeat, false, past).1, None);

    let new1 = busy_with(999_001, 1, "codebase-memory", 1);
    let new2 = busy_with(999_002, 1, "codebase-memory", 1);
    assert_eq!(
        commit_unit_step(&h, new1, false, past).1,
        Some(DetachedWork::Unknown {
            reason: "notice_cap"
        })
    );
    assert_eq!(commit_unit_step(&h, new2, false, past).1, None);

    let _ = h.tracker.test_seed_notified_to_cap(id);
    ResponseEffectRegistry::clear_post_busy_barrier_for_test();
    let (entered_tx, mut entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    drop(release_tx);
    ResponseEffectRegistry::arm_post_busy_barrier_for_test(entered_tx, release_rx);
    h.report("cap-e2e").await;
    h.backend().script_work([DetachedWork::Clear, new1]);
    h.clear_logs();
    h.poll().await;
    assert_barrier_untouched(&mut entered_rx, "notice_cap consumed barrier");
    ResponseEffectRegistry::clear_post_busy_barrier_for_test();
    let sup = diag_records(&h.log, "child_block_suppressed");
    assert_eq!(sup.len(), 1, "{sup:?}");
    exact(&sup[0], "outcome", "suppressed");
    exact(&sup[0], "reason", "notice_cap");
    assert!(diag_records(&h.log, "child_block").is_empty());
    assert!(h.backend().written_bytes(id).is_empty());

    assert_eq!(h.tracker.test_notified_len(id), 4096);
    h.tracker
        .register_route(id, h.member.generation + 1, Instant::now());
    assert_eq!(h.tracker.test_notified_len(id), 0);
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dedup_reset_cap_4096_repeat_at_cap_and_aba() {
    let name = format!("{PREFIX}dedup_reset_cap_4096_repeat_at_cap_and_aba");
    run_cases(&name, 2, |case| async move {
        match case {
            0 => dedup_end_to_end().await,
            1 => dedup_unit_cap_reset_and_aba().await,
            _ => unreachable!(),
        }
    })
    .await;
}
