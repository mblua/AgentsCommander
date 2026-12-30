use super::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::Listener;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::config::sessions_persistence::{
    load_sessions_from_dir, persist_current_state_to_dir_result,
};
use crate::config::settings::{new_settings_state, AppSettings};
use crate::pty::backend::{BackendSpawnSpec, PtyBackend, SessionBackendKind};
use crate::telegram::manager::OutputSenderMap;

const TEST_BOT_ID: &str = "bot-1";
const TEST_BOT_LABEL: &str = "OpsBot";
const TEST_BOT_TOKEN: &str = "123456:RAW_TEST_SECRET_TOKEN";
const TEST_BOT_CHAT_ID: i64 = 900_001;

#[derive(Default)]
struct MockTransferPtyBackend {
    live_sessions: Mutex<HashSet<Uuid>>,
    writes: Mutex<Vec<(Uuid, Vec<u8>)>>,
    fail_writes_for: Mutex<HashSet<Uuid>>,
}

impl MockTransferPtyBackend {
    fn mark_live(&self, id: Uuid) {
        self.live_sessions.lock().unwrap().insert(id);
    }

    fn set_fail_writes(&self, id: Uuid, fail: bool) {
        let mut set = self.fail_writes_for.lock().unwrap();
        if fail {
            set.insert(id);
        } else {
            set.remove(&id);
        }
    }

    fn recorded_writes(&self, id: Uuid) -> Vec<String> {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(sid, _)| *sid == id)
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).to_string())
            .collect()
    }
}

impl PtyBackend for MockTransferPtyBackend {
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
        if self.fail_writes_for.lock().unwrap().contains(&id) {
            return Err(crate::errors::AppError::PtyError(
                "scripted PTY write failure".to_string(),
            ));
        }
        self.writes.lock().unwrap().push((id, data.to_vec()));
        Ok(())
    }

    fn resize(&self, _id: Uuid, _cols: u16, _rows: u16) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn kill(&self, _id: Uuid) -> Result<(), crate::errors::AppError> {
        Ok(())
    }

    fn has_session(&self, id: Uuid) -> bool {
        self.live_sessions.lock().unwrap().contains(&id)
    }

    fn get_screen_snapshot(&self, _id: Uuid) -> Option<crate::pty::output::PtyScreenSnapshot> {
        None
    }

    fn get_pty_size(&self, _id: Uuid) -> Option<(u16, u16)> {
        None
    }

    fn get_screen_rows(&self, _id: Uuid) -> crate::pty::context_scrape::ScreenRowsRead {
        crate::pty::context_scrape::ScreenRowsRead::SessionOver
    }

    fn register_response_watcher(
        &self,
        _session_id: Uuid,
        _request_id: String,
        _response_dir: PathBuf,
    ) {
    }

    fn terminate_job_for_session(&self, _id: Uuid) -> bool {
        false
    }

    fn kill_all_jobs(&self) -> (usize, usize) {
        (0, 0)
    }
}

type CapturedChatNotices = Arc<Mutex<Vec<(String, i64, String)>>>;

struct TransferHarness {
    app: tauri::App<tauri::test::MockRuntime>,
    session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    pty_mgr: Arc<Mutex<PtyManager>>,
    pty_backend: Arc<MockTransferPtyBackend>,
    tg_mgr: TelegramBridgeState,
    network: OutboundNetwork,
    persist_dir: tempfile::TempDir,
    chat_notices: CapturedChatNotices,
    chat_error: Arc<Mutex<Option<String>>>,
}

fn sample_bot(id: &str, label: &str, token: &str) -> TelegramBotConfig {
    TelegramBotConfig {
        id: id.to_string(),
        label: label.to_string(),
        token: token.to_string(),
        chat_id: TEST_BOT_CHAT_ID,
        color: "#229ED9".to_string(),
    }
}

fn default_bot() -> TelegramBotConfig {
    sample_bot(TEST_BOT_ID, TEST_BOT_LABEL, TEST_BOT_TOKEN)
}

fn transfer_spec(
    src: Option<(Uuid, &str)>,
    target: (Uuid, &str),
    notify: Option<Uuid>,
    note: Option<&str>,
) -> TransferSpec {
    TransferSpec {
        bot_id: TEST_BOT_ID.to_string(),
        source_session_id: src.map(|(id, _)| id),
        source_label: src.map(|(_, label)| label.to_string()),
        target_session_id: target.0,
        target_label: target.1.to_string(),
        notify_session_id: notify,
        note: note.map(str::to_string),
    }
}

fn detach_spec(
    src: (Uuid, &str),
    actor_is_root: bool,
    notify: Option<Uuid>,
    note: Option<&str>,
) -> DetachSpec {
    DetachSpec {
        bot_id: TEST_BOT_ID.to_string(),
        source_session_id: src.0,
        source_label: src.1.to_string(),
        actor_is_root,
        notify_session_id: notify,
        note: note.map(str::to_string),
    }
}

fn simple_transfer(src: Uuid, target: Uuid) -> TransferSpec {
    transfer_spec(
        Some((src, "proj:room-1/s1")),
        (target, "proj:room-1/t2"),
        None,
        None,
    )
}

fn seed_config_file(dir: &tempfile::TempDir, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(concat!("config", ".", "json"));
    std::fs::write(&path, bytes).expect("seed config file");
    path
}

impl TransferHarness {
    fn new(bots: Vec<TelegramBotConfig>) -> Self {
        let persist_dir = tempfile::tempdir().expect("temp persist dir");
        let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
        let pty_backend = Arc::new(MockTransferPtyBackend::default());
        let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(pty_backend.clone())));
        let output_senders: OutputSenderMap = Arc::new(Mutex::new(HashMap::new()));
        let tg_mgr: TelegramBridgeState = Arc::new(tokio::sync::Mutex::new(
            TelegramBridgeManager::new(output_senders),
        ));
        let settings = new_settings_state(AppSettings {
            telegram_bots: bots,
            ..Default::default()
        });
        let network = OutboundNetwork::new_for_tests(0);
        let chat_notices: CapturedChatNotices = Arc::new(Mutex::new(Vec::new()));
        let chat_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let notices_ref = Arc::clone(&chat_notices);
        let err_ref = Arc::clone(&chat_error);
        let sender: TestChatNoticeFn = Arc::new(move |token, chat_id, text| {
            let token = token.to_string();
            let text = text.to_string();
            let notices_ref = Arc::clone(&notices_ref);
            let err_ref = Arc::clone(&err_ref);
            Box::pin(async move {
                notices_ref.lock().unwrap().push((token, chat_id, text));
                if let Some(err) = err_ref.lock().unwrap().clone() {
                    return Err(err);
                }
                Ok(())
            })
        });

        let app = tauri::test::mock_builder()
            .manage(Arc::clone(&session_mgr))
            .manage(Arc::clone(&pty_mgr))
            .manage(Arc::clone(&tg_mgr))
            .manage(settings)
            .manage(network.clone())
            .manage(crate::pty::input_activity::new_typing_hold_state())
            .manage(TestChatNoticeSender(sender))
            .manage(TestPersistDir(persist_dir.path().to_path_buf()))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");

        Self {
            app,
            session_mgr,
            pty_mgr,
            pty_backend,
            tg_mgr,
            network,
            persist_dir,
            chat_notices,
            chat_error,
        }
    }

    async fn create_session(
        &self,
        shell: &str,
        cwd: &str,
        agent_kind: Option<CodingAgentKind>,
        claude_projects_dir: Option<PathBuf>,
        with_live_pty: bool,
    ) -> Uuid {
        let id = {
            let mgr = self.session_mgr.read().await;
            let session = mgr
                .create_session(
                    shell.to_string(),
                    Vec::new(),
                    cwd.to_string(),
                    None,
                    None,
                    Vec::new(),
                    false,
                    SessionBackendKind::LocalProcess,
                )
                .await
                .expect("create session");
            if let Some(kind) = agent_kind {
                mgr.set_agent_kind(session.id, Some(kind)).await;
            }
            if let Some(dir) = claude_projects_dir {
                mgr.set_resolved_claude_projects_dir(session.id, Some(dir))
                    .await;
            }
            session.id
        };
        if with_live_pty {
            self.pty_backend.mark_live(id);
            self.pty_mgr
                .lock()
                .unwrap()
                .record_route(id, SessionBackendKind::LocalProcess);
        }
        id
    }

    async fn create_shell(&self, cwd: &str) -> Uuid {
        self.create_session("bash", cwd, None, None, true).await
    }

    async fn create_claude(&self, cwd: &str, projects: &tempfile::TempDir) -> Uuid {
        self.create_session(
            "claude",
            cwd,
            Some(CodingAgentKind::Claude),
            Some(projects.path().to_path_buf()),
            true,
        )
        .await
    }

    async fn attach_initial_bridge(&self, session_id: Uuid, bot_id: &str) {
        self.tg_mgr
            .lock()
            .await
            .insert_test_bridge(session_id, bot_id);
        let mgr = self.session_mgr.read().await;
        mgr.set_telegram_bot_id(session_id, Some(bot_id.to_string()))
            .await;
        persist_current_state_to_dir_result(&mgr, self.persist_dir.path())
            .await
            .expect("initial persist");
    }

    async fn queue_instant_stop_bridge(&self, session_id: Uuid) {
        self.tg_mgr
            .lock()
            .await
            .queue_test_bridge_task_on_attach(session_id, |cancel| {
                tokio::spawn(async move { cancel.cancelled().await })
            });
    }

    fn try_attach_under_lock(
        &self,
        tg: &mut TelegramBridgeManager,
        session_id: Uuid,
        bot: &TelegramBotConfig,
    ) -> Result<BridgeInfo, crate::errors::AppError> {
        tg.attach(
            session_id,
            bot,
            Arc::clone(&self.pty_mgr),
            self.network.clone(),
            Arc::new(self.app.handle().clone()),
            Arc::new(self.app.handle().clone()),
            false,
            None,
        )
    }

    fn last_chat_notice(&self) -> String {
        self.chat_notices.lock().unwrap().last().unwrap().2.clone()
    }

    fn persisted_bot_id(&self, session_id: Uuid) -> Option<String> {
        let sid = session_id.to_string();
        load_sessions_from_dir(self.persist_dir.path())
            .into_iter()
            .find(|row| row.id.as_deref() == Some(sid.as_str()))
            .and_then(|row| row.telegram_bot_id)
    }

    async fn session_bot_id(&self, session_id: Uuid) -> Option<String> {
        self.session_mgr
            .read()
            .await
            .get_session(session_id)
            .await
            .and_then(|session| session.telegram_bot_id)
    }

    async fn raise_room_reader(&self, session_id: Uuid) {
        assert!(
            super::super::raise_reader_demand(
                self.app.handle(),
                session_id,
                ReaderConsumer::Room,
                None,
            )
            .await
        );
    }

    async fn raise_bot_reader(&self, session_id: Uuid) {
        assert!(
            super::super::raise_reader_demand(
                self.app.handle(),
                session_id,
                ReaderConsumer::Bot,
                Some(ReaderDest {
                    token: TEST_BOT_TOKEN.to_string(),
                    chat_id: TEST_BOT_CHAT_ID,
                }),
            )
            .await
        );
    }

    async fn install_gated_drain(
        &self,
        session_id: Uuid,
    ) -> (oneshot::Receiver<()>, oneshot::Sender<()>, Arc<AtomicBool>) {
        let stopped = Arc::new(AtomicBool::new(false));
        let (cancelled_tx, cancelled_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let mut tg = self.tg_mgr.lock().await;
        let cancel = tg
            .test_bridge_cancel_token(session_id)
            .expect("bridge cancel token");
        let task = spawn_gated_cancel_task(cancel, cancelled_tx, release_rx, Arc::clone(&stopped));
        tg.insert_test_bridge_task_for_test(session_id, task);
        (cancelled_rx, release_tx, stopped)
    }

    async fn install_attach_probe(&self, flag: &Arc<AtomicBool>) -> Arc<Mutex<Vec<(Uuid, bool)>>> {
        let obs = Arc::new(Mutex::new(Vec::new()));
        let obs_clone = Arc::clone(&obs);
        let flag_clone = Arc::clone(flag);
        self.tg_mgr
            .lock()
            .await
            .set_test_on_attach_probe(move |sid| {
                obs_clone
                    .lock()
                    .unwrap()
                    .push((sid, flag_clone.load(Ordering::SeqCst)));
            });
        obs
    }

    async fn assert_session_bot(&self, session_id: Uuid, expected: Option<&str>) {
        assert_eq!(self.session_bot_id(session_id).await.as_deref(), expected);
        assert_eq!(self.persisted_bot_id(session_id).as_deref(), expected);
    }

    async fn teardown(&self) {
        let shutdowns = self.tg_mgr.lock().await.cancel_all();
        for shutdown in shutdowns {
            shutdown.abort_now();
        }
    }
}

fn spawn_gated_cancel_task(
    cancel: CancellationToken,
    cancelled_tx: oneshot::Sender<()>,
    release_rx: oneshot::Receiver<()>,
    stopped: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        cancel.cancelled().await;
        let _ = cancelled_tx.send(());
        let _ = release_rx.await;
        stopped.store(true, Ordering::SeqCst);
    })
}

fn capture_events(
    app: &tauri::App<tauri::test::MockRuntime>,
    names: &[&'static str],
) -> Arc<Mutex<Vec<(String, serde_json::Value)>>> {
    let events = Arc::new(Mutex::new(Vec::new()));
    for &name in names {
        let sink = Arc::clone(&events);
        app.listen_any(name, move |event| {
            let payload: serde_json::Value =
                serde_json::from_str(event.payload()).unwrap_or(serde_json::Value::Null);
            sink.lock().unwrap().push((name.to_string(), payload));
        });
    }
    events
}

#[tokio::test]
async fn positive_controls_transfer_and_self_detach() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let dir_s1 = tempfile::tempdir().expect("s1 dir");
    let dir_t2 = tempfile::tempdir().expect("t2 dir");
    let cfg_s1_bytes = br#"{"tooling":{"telegram_bot":"bot-1"}}"#;
    let cfg_t2_bytes = br#"{"tooling":{"telegram_bot":null}}"#;
    let cfg_s1 = seed_config_file(&dir_s1, cfg_s1_bytes);
    let cfg_t2 = seed_config_file(&dir_t2, cfg_t2_bytes);

    let s1 = harness.create_shell(&dir_s1.path().to_string_lossy()).await;
    let t2 = harness.create_shell(&dir_t2.path().to_string_lossy()).await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.queue_instant_stop_bridge(t2).await;

    assert_eq!(
        configured_bots(harness.app.handle()).await.unwrap(),
        vec![ConfiguredBotSummary {
            id: TEST_BOT_ID.to_string(),
            label: TEST_BOT_LABEL.to_string(),
        }]
    );

    let transferred = execute_transfer(
        harness.app.handle(),
        transfer_spec(
            Some((s1, "proj:room-1/a")),
            (t2, "proj:room-1/b"),
            Some(t2),
            Some("handoff"),
        ),
    )
    .await
    .expect("transfer succeeds");
    assert_eq!(transferred.status, TransferStatus::Transferred);
    assert!(transferred.notifications.telegram_chat.sent);
    assert!(transferred.notifications.agent_notice.sent);
    assert!(!transferred.notifications.agent_notice.skipped);
    harness.assert_session_bot(s1, None).await;
    harness.assert_session_bot(t2, Some(TEST_BOT_ID)).await;
    assert_eq!(
        list_active_bridges(harness.app.handle()).await.unwrap(),
        vec![BridgeSummary {
            session_id: t2,
            bot_id: TEST_BOT_ID.to_string(),
            bot_label: TEST_BOT_LABEL.to_string(),
        }]
    );
    assert_eq!(
        harness.last_chat_notice(),
        "[AgentsCommander] Telegram transferred: proj:room-1/a -> proj:room-1/b \
         (bot: OpsBot). Note: handoff"
    );
    assert_eq!(
        harness.pty_backend.recorded_writes(t2),
        vec![
            "[AgentsCommander] Telegram bot 'OpsBot' (bot-1) has been transferred to this \
             session from proj:room-1/a. Incoming Telegram messages will now arrive here. \
             Handoff note: handoff\n\r"
        ]
    );

    let self_detached = execute_detach(
        harness.app.handle(),
        detach_spec((t2, "proj:room-1/b"), false, None, Some("done")),
    )
    .await
    .expect("self-detach succeeds");
    assert_eq!(self_detached.status, TransferStatus::Detached);
    assert!(self_detached.notifications.telegram_chat.sent);
    assert!(self_detached.notifications.agent_notice.skipped);
    harness.assert_session_bot(t2, None).await;
    assert_eq!(
        harness.last_chat_notice(),
        "[AgentsCommander] Telegram disconnected from proj:room-1/b (bot: OpsBot). Note: done"
    );
    assert_eq!(std::fs::read(&cfg_s1).unwrap(), cfg_s1_bytes);
    assert_eq!(std::fs::read(&cfg_t2).unwrap(), cfg_t2_bytes);
    assert!(harness.network.acquired_labels_for_tests().is_empty());
    harness.teardown().await;
}

#[tokio::test]
async fn positive_controls_free_bot_assign_and_root_revoke() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let dir_s1 = tempfile::tempdir().expect("s1 dir");
    let cfg_bytes = br#"{"tooling":{"telegram_bot":null}}"#;
    let cfg_s1 = seed_config_file(&dir_s1, cfg_bytes);
    let s1 = harness.create_shell(&dir_s1.path().to_string_lossy()).await;
    harness.queue_instant_stop_bridge(s1).await;

    let assigned = execute_transfer(
        harness.app.handle(),
        transfer_spec(None, (s1, "proj:room-1/a"), Some(s1), None),
    )
    .await
    .expect("free-bot assign succeeds");
    assert_eq!(assigned.status, TransferStatus::Assigned);
    assert!(assigned.notifications.telegram_chat.sent);
    assert!(assigned.notifications.agent_notice.sent);
    harness.assert_session_bot(s1, Some(TEST_BOT_ID)).await;
    assert_eq!(
        harness.last_chat_notice(),
        "[AgentsCommander] Telegram assigned to proj:room-1/a by agentscommander://root-agent \
         (bot: OpsBot)."
    );

    let revoked = execute_detach(
        harness.app.handle(),
        detach_spec((s1, "proj:room-1/a"), true, Some(s1), Some("reclaiming")),
    )
    .await
    .expect("root revoke succeeds");
    assert_eq!(revoked.status, TransferStatus::Detached);
    assert!(revoked.notifications.telegram_chat.sent);
    assert!(revoked.notifications.agent_notice.sent);
    assert!(!revoked.notifications.agent_notice.skipped);
    harness.assert_session_bot(s1, None).await;
    assert_eq!(
        harness.last_chat_notice(),
        "[AgentsCommander] Telegram revoked from proj:room-1/a by agentscommander://root-agent \
         (bot: OpsBot). Note: reclaiming"
    );
    assert!(harness
        .pty_backend
        .recorded_writes(s1)
        .last()
        .expect("revoke PTY write")
        .contains("has been detached from this session by agentscommander://root-agent"));
    assert_eq!(std::fs::read(&cfg_s1).unwrap(), cfg_bytes);
    assert!(harness.network.acquired_labels_for_tests().is_empty());
    harness.teardown().await;
}

#[tokio::test]
async fn forward_409_drain_barrier_and_drain_window_hijack_rejection() {
    let bot = default_bot();
    let harness = TransferHarness::new(vec![bot.clone()]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t2 = harness.create_shell("/tmp/t2").await;
    let t3 = harness.create_shell("/tmp/t3").await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;

    let (cancelled_rx, release_tx, s1_stopped) = harness.install_gated_drain(s1).await;
    let attach_obs = harness.install_attach_probe(&s1_stopped).await;
    harness.queue_instant_stop_bridge(t2).await;

    let app_handle = harness.app.handle().clone();
    let transfer_task =
        tokio::spawn(async move { execute_transfer(&app_handle, simple_transfer(s1, t2)).await });

    cancelled_rx.await.expect("s1 drain entered");
    {
        let mut tg = harness.tg_mgr.lock().await;
        assert!(tg.is_bot_draining(TEST_BOT_ID));
        assert!(tg.is_bot_busy(TEST_BOT_ID));
        let err = harness
            .try_attach_under_lock(&mut tg, t3, &bot)
            .expect_err("hijack during drain window must fail");
        assert!(err
            .to_string()
            .contains("currently transferring or detaching"));
    }

    release_tx.send(()).expect("release s1 drain");
    let outcome = transfer_task.await.unwrap().expect("transfer succeeds");
    assert_eq!(outcome.status, TransferStatus::Transferred);
    assert_eq!(*attach_obs.lock().unwrap(), vec![(t2, true)]);
    assert!(!harness.tg_mgr.lock().await.is_bot_draining(TEST_BOT_ID));
    assert!(harness.network.acquired_labels_for_tests().is_empty());
    harness.teardown().await;
}

#[tokio::test]
async fn fail_closed_prechecks_never_detach_source() {
    let harness = TransferHarness::new(vec![
        default_bot(),
        sample_bot("bot-2", "SecondBot", "999999:OTHER_SECRET_TOKEN"),
    ]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t_muse = harness
        .create_session("muse", "/tmp/muse", Some(CodingAgentKind::Muse), None, true)
        .await;
    let t_bridged = harness.create_shell("/tmp/bridged").await;
    let t_nopty = harness
        .create_session("bash", "/tmp/nopty", None, None, false)
        .await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.attach_initial_bridge(t_bridged, "bot-2").await;

    for (label, target_id, expected_substr) in [
        ("muse", t_muse, "Muse"),
        (
            "already-bridged",
            t_bridged,
            "already has a Telegram bridge",
        ),
        ("no-pty", t_nopty, "no live PTY"),
    ] {
        let target_label = format!("proj:room-1/{label}");
        let err = execute_transfer(
            harness.app.handle(),
            transfer_spec(
                Some((s1, "proj:room-1/s1")),
                (target_id, &target_label),
                None,
                None,
            ),
        )
        .await
        .expect_err(&format!("precheck {label} must fail"));
        assert!(
            err.contains(expected_substr),
            "case={label} err={err:?} missing {expected_substr:?}"
        );
    }

    let tg = harness.tg_mgr.lock().await;
    assert_eq!(tg.test_detach_count(s1), 0);
    assert_eq!(tg.session_for_bot(TEST_BOT_ID), Some(s1));
    assert!(!tg.is_bot_draining(TEST_BOT_ID));
    drop(tg);
    harness.teardown().await;
}

#[tokio::test]
async fn transfer_persist_failure_runs_two_step_409_safe_rollback() {
    let bot = default_bot();
    let harness = TransferHarness::new(vec![bot.clone()]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t2 = harness.create_shell("/tmp/t2").await;
    let t3 = harness.create_shell("/tmp/t3").await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;

    let t2_stopped = Arc::new(AtomicBool::new(false));
    let (t2_cancelled_tx, t2_cancelled_rx) = oneshot::channel();
    let (t2_release_tx, t2_release_rx) = oneshot::channel();
    {
        let mut tg = harness.tg_mgr.lock().await;
        let stopped_clone = Arc::clone(&t2_stopped);
        tg.queue_test_bridge_task_on_attach(t2, move |cancel| {
            spawn_gated_cancel_task(cancel, t2_cancelled_tx, t2_release_rx, stopped_clone)
        });
    }
    harness.queue_instant_stop_bridge(s1).await;
    let attach_obs = harness.install_attach_probe(&t2_stopped).await;
    super::super::attach_persistence_seam::arm(t2);

    let app_handle = harness.app.handle().clone();
    let transfer_task =
        tokio::spawn(async move { execute_transfer(&app_handle, simple_transfer(s1, t2)).await });

    t2_cancelled_rx.await.expect("t2 rollback drain entered");
    {
        let mut tg = harness.tg_mgr.lock().await;
        assert!(tg.is_bot_draining(TEST_BOT_ID));
        assert!(!tg.has_bridge(t2));
        assert!(!tg.has_bridge(s1));
        assert!(harness.try_attach_under_lock(&mut tg, t3, &bot).is_err());
    }

    t2_release_tx.send(()).expect("release t2 rollback drain");
    let err = transfer_task
        .await
        .unwrap()
        .expect_err("persist failure must error");
    assert!(err.contains("synthetic attach persistence failure"));

    assert_eq!(*attach_obs.lock().unwrap(), vec![(t2, false), (s1, true)]);
    {
        let tg = harness.tg_mgr.lock().await;
        assert_eq!(tg.session_for_bot(TEST_BOT_ID), Some(s1));
        assert!(!tg.has_bridge(t2));
        assert!(!tg.is_bot_draining(TEST_BOT_ID));
    }
    harness.assert_session_bot(s1, Some(TEST_BOT_ID)).await;
    harness.assert_session_bot(t2, None).await;
    harness.teardown().await;
}

#[tokio::test]
async fn detach_persist_failure_rolls_back_and_restores_reader_without_deadlock() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let projects_dir = tempfile::tempdir().expect("claude projects dir");
    let s1 = harness.create_claude("/tmp/claude-s1", &projects_dir).await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.raise_bot_reader(s1).await;
    harness.queue_instant_stop_bridge(s1).await;
    let events = capture_events(&harness.app, &["telegram_bridge_error"]);
    super::super::detach_persistence_seam::arm(s1);

    let err = execute_detach(
        harness.app.handle(),
        detach_spec((s1, "proj:room-1/s1"), false, None, None),
    )
    .await
    .expect_err("detach persist failure must return Err");
    assert!(err.contains("synthetic detach persistence failure"));

    {
        let tg = harness.tg_mgr.lock().await;
        assert_eq!(tg.session_for_bot(TEST_BOT_ID), Some(s1));
        assert!(!tg.is_bot_draining(TEST_BOT_ID));
        assert!(tg.reader_demands(s1).contains(&ReaderConsumer::Bot));
    }
    harness.assert_session_bot(s1, Some(TEST_BOT_ID)).await;
    assert_eq!(events.lock().unwrap().len(), 1);
    assert_eq!(events.lock().unwrap()[0].0, "telegram_bridge_error");
    harness.teardown().await;
}

#[tokio::test]
async fn irrecoverable_rollback_clears_session_and_persisted_state_no_split_brain() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t2 = harness.create_shell("/tmp/t2").await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;

    let (cancelled_rx, release_tx, _s1_stopped) = harness.install_gated_drain(s1).await;
    let events = capture_events(
        &harness.app,
        &["telegram_bridge_detached", "telegram_bridge_error"],
    );

    let app_handle = harness.app.handle().clone();
    let transfer_task =
        tokio::spawn(async move { execute_transfer(&app_handle, simple_transfer(s1, t2)).await });

    cancelled_rx.await.expect("s1 drain entered");
    {
        let mgr = harness.session_mgr.read().await;
        mgr.mark_exited(t2, 0).await;
        mgr.mark_exited(s1, 0).await;
    }
    release_tx.send(()).expect("release s1 drain");

    let err = transfer_task
        .await
        .unwrap()
        .expect_err("irrecoverable rollback must return Err");
    assert!(err.contains("could not be restored"));

    {
        let tg = harness.tg_mgr.lock().await;
        assert!(!tg.has_bridge(s1));
        assert!(!tg.has_bridge(t2));
        assert!(!tg.is_bot_draining(TEST_BOT_ID));
    }
    harness.assert_session_bot(s1, None).await;
    harness.assert_session_bot(t2, None).await;

    let recorded: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(
        recorded,
        vec![
            "telegram_bridge_detached".to_string(),
            "telegram_bridge_error".to_string(),
        ]
    );
    harness.teardown().await;
}

#[tokio::test]
async fn transfer_preserves_co_managed_room_reader_ids_on_source_and_target() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let dir_s1 = tempfile::tempdir().expect("s1 claude dir");
    let dir_t2 = tempfile::tempdir().expect("t2 claude dir");
    let s1 = harness.create_claude("/tmp/c1", &dir_s1).await;
    let t2 = harness.create_claude("/tmp/c2", &dir_t2).await;

    harness.raise_room_reader(s1).await;
    harness.raise_room_reader(t2).await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.raise_bot_reader(s1).await;

    let (s1_reader_before, t2_reader_before) = {
        let tg = harness.tg_mgr.lock().await;
        (
            tg.reader_id(s1).expect("s1 reader"),
            tg.reader_id(t2).expect("t2 reader"),
        )
    };
    harness.queue_instant_stop_bridge(t2).await;

    execute_transfer(harness.app.handle(), simple_transfer(s1, t2))
        .await
        .expect("transfer succeeds");

    let tg = harness.tg_mgr.lock().await;
    assert_eq!(tg.reader_id(s1), Some(s1_reader_before));
    assert_eq!(tg.reader_id(t2), Some(t2_reader_before));
    assert_eq!(
        tg.reader_demands(s1),
        BTreeSet::from([ReaderConsumer::Room])
    );
    assert_eq!(
        tg.reader_demands(t2),
        BTreeSet::from([ReaderConsumer::Bot, ReaderConsumer::Room])
    );
    drop(tg);
    harness.teardown().await;
}

#[tokio::test]
async fn notice_failure_isolation_and_raw_token_redaction() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t2 = harness.create_shell("/tmp/t2").await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.queue_instant_stop_bridge(t2).await;
    harness.pty_backend.set_fail_writes(t2, true);

    *harness.chat_error.lock().unwrap() = Some(format!(
        "https://api.telegram.org/bot{TEST_BOT_TOKEN}/sendMessage timed out"
    ));
    let outcome_a = execute_transfer(
        harness.app.handle(),
        transfer_spec(
            Some((s1, "proj:room-1/s1")),
            (t2, "proj:room-1/t2"),
            Some(t2),
            None,
        ),
    )
    .await
    .expect("notice failure must not roll back committed bridge");
    assert_eq!(outcome_a.status, TransferStatus::Transferred);
    assert!(!outcome_a.notifications.telegram_chat.sent);
    let err_a = outcome_a
        .notifications
        .telegram_chat
        .error
        .as_deref()
        .unwrap();
    assert!(!err_a.contains(TEST_BOT_TOKEN));
    assert!(!serde_json::to_string(&outcome_a)
        .unwrap()
        .contains(TEST_BOT_TOKEN));
    assert!(!outcome_a.notifications.agent_notice.sent);
    assert!(!outcome_a.notifications.agent_notice.skipped);
    assert!(outcome_a.notifications.agent_notice.error.is_some());
    assert_eq!(
        harness.tg_mgr.lock().await.session_for_bot(TEST_BOT_ID),
        Some(t2)
    );

    harness.queue_instant_stop_bridge(s1).await;
    *harness.chat_error.lock().unwrap() = Some(format!("send failed: {TEST_BOT_TOKEN}"));
    let outcome_b = execute_transfer(
        harness.app.handle(),
        transfer_spec(
            Some((t2, "proj:room-1/t2")),
            (s1, "proj:room-1/s1"),
            None,
            None,
        ),
    )
    .await
    .expect("transfer succeeds even when raw-token chat notice fails");
    let err_b = outcome_b
        .notifications
        .telegram_chat
        .error
        .as_deref()
        .unwrap();
    assert!(!err_b.contains(TEST_BOT_TOKEN));
    assert!(err_b.contains("<redacted>"));
    assert!(!serde_json::to_string(&outcome_b)
        .unwrap()
        .contains(TEST_BOT_TOKEN));
    assert_eq!(
        harness.tg_mgr.lock().await.session_for_bot(TEST_BOT_ID),
        Some(s1)
    );
    harness.teardown().await;
}

#[tokio::test]
async fn live_ui_events_emitted_in_exact_order_and_payload() {
    let harness = TransferHarness::new(vec![default_bot()]);
    let s1 = harness.create_shell("/tmp/s1").await;
    let t2 = harness.create_shell("/tmp/t2").await;
    harness.attach_initial_bridge(s1, TEST_BOT_ID).await;
    harness.queue_instant_stop_bridge(t2).await;

    let events = capture_events(
        &harness.app,
        &["telegram_bridge_detached", "telegram_bridge_attached"],
    );

    execute_transfer(harness.app.handle(), simple_transfer(s1, t2))
        .await
        .expect("transfer succeeds");

    let recorded = events.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].0, "telegram_bridge_detached");
    assert_eq!(recorded[0].1["sessionId"], s1.to_string());
    assert_eq!(recorded[1].0, "telegram_bridge_attached");
    assert_eq!(recorded[1].1["botId"], TEST_BOT_ID);
    assert_eq!(recorded[1].1["botLabel"], TEST_BOT_LABEL);
    assert_eq!(recorded[1].1["sessionId"], t2.to_string());
    harness.teardown().await;
}
