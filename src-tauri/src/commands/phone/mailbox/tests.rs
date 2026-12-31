use super::*;
use crate::phone::mailbox::host::CoordinatorTicket;
use crate::phone::mailbox::pty_observation::WakeDeliveryState;
use crate::phone::terminal_snapshot::TerminalSnapshotHost;
use crate::session::warnings::SessionWarningEvents;
use std::sync::mpsc;
use tauri::Listener;

type Handle = tauri::AppHandle<tauri::test::MockRuntime>;

fn app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(crate::app_state::AppOwners::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock native mailbox app")
}

#[test]
fn issue_3946_adapter_absent_state() {
    let app = app();
    let handle = app.handle();
    assert!(MailboxHost::selection_opt(handle).is_none());
    assert!(MailboxHost::clocks(handle).is_none());
    assert!(MailboxHost::shutdown_opt(handle).is_none());
    assert!(MailboxHost::begin_coordinator_create(handle, "absent").is_none());
    assert!(TerminalSnapshotHost::snapshot_state_opt(handle).is_none());
    assert!(TerminalSnapshotHost::session_manager_opt(handle).is_none());
    assert!(TerminalSnapshotHost::pty_manager_opt(handle).is_none());
    assert!(TerminalSnapshotHost::settings_opt(handle).is_none());
    assert!(TerminalSnapshotHost::restore_opt(handle).is_none());
    assert!(TerminalSnapshotHost::purge_opt(handle).is_none());
    let required: [fn(&Handle); 6] = [
        |host| {
            let _ = MailboxHost::master_required(host);
        },
        |host| {
            let _ = MailboxHost::restore_required(host);
        },
        |host| {
            let _ = MailboxHost::purge_required(host);
        },
        |host| {
            let _ = MailboxHost::pending_clear(host);
        },
        |host| {
            let _ = MailboxHost::outbox(host);
        },
        |host| {
            let _ = WakeDeliveryState::selection(host);
        },
    ];
    for getter in required {
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| getter(handle))).is_err());
    }
    fn warning_bound<T: SessionWarningEvents>(_: &T) {}
    warning_bound(handle);
}

#[test]
fn issue_3946_adapter_live_getters() {
    let app = app();
    let handle = app.handle();
    let restore = Arc::new(RestoreInProgress(std::sync::atomic::AtomicBool::new(false)));
    let purge = Arc::new(PurgeGuard::default());
    let pending = Arc::new(PendingSelfClear::default());
    let clocks: CoordinatorClocksState = Arc::new(Mutex::new(Default::default()));
    assert!(handle.manage(Arc::clone(&restore)));
    assert!(handle.manage(Arc::clone(&purge)));
    assert!(handle.manage(Arc::clone(&pending)));
    assert!(handle.manage(Arc::clone(&clocks)));
    assert!(Arc::ptr_eq(MailboxHost::restore_required(handle), &restore));
    assert!(Arc::ptr_eq(MailboxHost::purge_required(handle), &purge));
    assert!(Arc::ptr_eq(MailboxHost::pending_clear(handle), &pending));
    assert!(Arc::ptr_eq(MailboxHost::clocks(handle).unwrap(), &clocks));
    assert!(Arc::ptr_eq(
        TerminalSnapshotHost::restore_opt(handle).unwrap(),
        &restore
    ));
    assert!(Arc::ptr_eq(
        TerminalSnapshotHost::purge_opt(handle).unwrap(),
        &purge
    ));
    restore.0.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(MailboxHost::restore_required(handle)
        .0
        .load(std::sync::atomic::Ordering::SeqCst));
}

fn seed_markers(
    clocks: &CoordinatorClocksState,
    fqn: &str,
    time: chrono::DateTime<chrono::Utc>,
    manual: bool,
) {
    let mut clocks = clocks.lock().unwrap();
    if manual {
        assert!(clocks.mark_manually_closed(fqn, time));
    } else {
        assert!(clocks.mark_auto_closed(fqn, time));
    }
}

fn assert_markers(
    clocks: &CoordinatorClocksState,
    fqn: &str,
    time: Option<chrono::DateTime<chrono::Utc>>,
    manual: bool,
) {
    let clocks = clocks.lock().unwrap();
    assert_eq!(clocks.auto_closed_at(fqn), time.filter(|_| !manual));
    assert_eq!(clocks.manually_closed_at(fqn), time.filter(|_| manual));
}

#[test]
fn issue_3946_adapter_real_ticket_settlement() {
    let app = app();
    let handle = app.handle();
    let clocks: CoordinatorClocksState = Arc::new(Mutex::new(Default::default()));
    assert!(handle.manage(Arc::clone(&clocks)));
    let cwd = "C:/ac-test/project/.ac/wg-3946-team/__agent_coordinator";
    let fqn = crate::config::teams::agent_fqn_from_path(cwd);
    let time = chrono::Utc::now();
    for (outcome, manual) in [
        ("success", false),
        ("failure", false),
        ("cancel", false),
        ("fenced_failure", false),
        ("fenced_cancel", false),
        ("success", true),
        ("failure", true),
        ("cancel", true),
        ("fenced_failure", true),
        ("fenced_cancel", true),
    ] {
        seed_markers(&clocks, &fqn, time, manual);
        let mut ticket: crate::commands::session::CoordinatorCreateTicket<
            tauri::test::MockRuntime,
        > = MailboxHost::begin_coordinator_create(handle, cwd).expect("real ticket");
        assert_markers(&clocks, &fqn, None, manual);
        ticket.session_may_exist = outcome.starts_with("fenced");
        match outcome {
            "success" => CoordinatorTicket::succeeded(ticket),
            "failure" | "fenced_failure" => CoordinatorTicket::failed(ticket),
            _ => drop(ticket),
        }
        let restored = matches!(outcome, "failure" | "cancel");
        assert_markers(&clocks, &fqn, restored.then_some(time), manual);
        // Reset only the test's clocks between independent ticket scenarios.
        *clocks.lock().unwrap() = Default::default();
    }
}

fn record(
    app: &tauri::App<tauri::test::MockRuntime>,
    name: &'static str,
) -> mpsc::Receiver<(String, serde_json::Value)> {
    let (sender, receiver) = mpsc::sync_channel(4);
    app.listen_any(name, move |event| {
        sender
            .try_send((
                name.into(),
                serde_json::from_str(event.payload()).expect("native event JSON"),
            ))
            .expect("bounded listener");
    });
    receiver
}

#[test]
fn issue_3946_adapter_browser_forwards_and_events() {
    let app = app();
    let handle = app.handle();
    let states = record(&app, "web_browser_state");
    let opens = record(&app, "web_browser_open_requested");
    assert_eq!(
        BrowserHost::snapshot(handle),
        crate::commands::web_browser::snapshot(handle)
    );
    assert_eq!(
        BrowserHost::reload(handle),
        Err("web browser is not open".into())
    );
    assert_eq!(
        BrowserHost::reload(handle),
        crate::commands::web_browser::reload(handle)
    );
    let snapshot = BrowserHost::agent_navigate(handle, "https://example.com/p21").unwrap();
    assert_eq!(snapshot.url, "https://example.com/p21");
    assert_eq!(BrowserHost::snapshot(handle), snapshot);
    let expected = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(
        states.try_recv().unwrap(),
        ("web_browser_state".into(), expected.clone())
    );
    assert_eq!(
        opens.try_recv().unwrap(),
        ("web_browser_open_requested".into(), expected)
    );
    assert!(states.try_recv().is_err());
    assert!(opens.try_recv().is_err());
    let direct = crate::commands::web_browser::agent_navigate(handle, "https://example.com/p21");
    assert_eq!(direct, Ok(snapshot));
}

#[test]
fn issue_3946_adapter_request_event_names_and_payloads() {
    use crate::phone::events::MailboxRequestEvents;
    use crate::phone::mailbox::refresh::ProjectRefreshEventPayload;
    let app = app();
    let refreshes = record(&app, "ac_project_refresh_requested");
    let settings = record(&app, "coding_agent_settings_updated");
    let payload = ProjectRefreshEventPayload {
        id: "request".into(),
        project_path: "project".into(),
        changed_path: Some("changed".into()),
        changed_name: Some("name".into()),
        reason: "agent-created".into(),
    };
    assert!(app.handle().project_refresh(&payload));
    assert_eq!(
        refreshes.try_recv().unwrap(),
        (
            "ac_project_refresh_requested".into(),
            serde_json::to_value(&payload).unwrap(),
        )
    );
    let payload = serde_json::json!({"agentId": "agent", "enabled": false});
    assert!(app.handle().coding_agent_settings_updated(&payload));
    assert_eq!(
        settings.try_recv().unwrap(),
        ("coding_agent_settings_updated".into(), payload)
    );
    assert!(refreshes.try_recv().is_err());
    assert!(settings.try_recv().is_err());
}

#[test]
fn question_store_without_managed_state_is_not_available() {
    let app = app();
    let error = QuestionHost::question_store(app.handle()).err();
    assert_eq!(error.as_deref(), Some("question board is not available"));
}

// ── P02 Offline E2E Telegram Transfer & Detach Proofs ──

const E2E_BOT_ID: &str = "bot-1";
const E2E_BOT_LABEL: &str = "OpsBot";
const E2E_BOT_TOKEN: &str = "123456:OFFLINE_E2E_TOKEN";
const E2E_BOT_CHAT_ID: i64 = 777_001;
const E2E_MASTER_TOKEN: &str = "e2e-master-token";

#[derive(Default)]
struct E2ePtyBackend {
    live: Mutex<std::collections::HashSet<Uuid>>,
    writes: Mutex<Vec<(Uuid, Vec<u8>)>>,
}

impl E2ePtyBackend {
    fn mark_live(&self, id: Uuid) {
        self.live.lock().unwrap().insert(id);
    }

    fn written_text(&self, id: Uuid) -> String {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(sid, _)| *sid == id)
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
            .collect::<Vec<_>>()
            .join("")
    }
}

impl crate::pty::backend::PtyBackend for E2ePtyBackend {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn spawn(
        &self,
        _spec: crate::pty::backend::BackendSpawnSpec,
    ) -> BoxFuture<'_, Result<(), crate::errors::AppError>> {
        Box::pin(async { Ok(()) })
    }

    fn write(
        &self,
        _authority: &crate::pty::manager::BackendWriteAuthority,
        id: Uuid,
        data: &[u8],
    ) -> Result<(), crate::errors::AppError> {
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
        self.live.lock().unwrap().contains(&id)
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

struct TempRoomTr75Guard(std::path::PathBuf);

impl TempRoomTr75Guard {
    fn create() -> Self {
        let base = crate::config::config_dir().expect("config dir");
        let path = base.join(crate::config::temp_rooms::temp_room_dir_name(75));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("messaging")).expect("create temp-room-tr75");
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempRoomTr75Guard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct E2eTransferFixture {
    _temp: tempfile::TempDir,
    root_dir: std::path::PathBuf,
    app_outbox_dir: std::path::PathBuf,
    lead_dir: std::path::PathBuf,
    dev_dir: std::path::PathBuf,
    room2_dev_dir: std::path::PathBuf,
    persist_dir: tempfile::TempDir,
    app: tauri::App<tauri::test::MockRuntime>,
    session_mgr: Arc<RwLock<SessionManager>>,
    pty_mgr: Arc<Mutex<PtyManager>>,
    pty_backend: Arc<E2ePtyBackend>,
    tg_mgr: crate::telegram::manager::TelegramBridgeState,
    chat_notices: Arc<Mutex<Vec<(String, i64, String)>>>,
    poller: crate::phone::mailbox::MailboxPoller,
}

fn seed_e2e_room(project: &std::path::Path, room: &str) {
    let ac = project.join(".ac");
    let team_dir = ac.join("_team_dev-team");
    std::fs::create_dir_all(&team_dir).unwrap();
    for name in ["tech-lead", "dev-rust"] {
        std::fs::create_dir_all(ac.join(format!("_agent_{name}"))).unwrap();
        let replica = ac.join(room).join(format!("__agent_{name}"));
        std::fs::create_dir_all(&replica).unwrap();
        std::fs::write(
            replica.join(concat!("config", ".", "json")),
            format!("{{\"identity\":\"../../_agent_{name}\"}}"),
        )
        .unwrap();
    }
    std::fs::write(
        team_dir.join(concat!("config", ".", "json")),
        concat!(
            r#"{"agents":["../_agent_tech-lead","../_agent_dev-rust"],"#,
            r#""coordinator":"../_agent_tech-lead"}"#,
        ),
    )
    .unwrap();
}

impl E2eTransferFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temp workspace");
        let root_path = crate::path_utils::normalize_windows_verbatim_path_buf(
            &std::fs::canonicalize(temp.path()).expect("canonical temp"),
        );
        let project = root_path.join("proj-a");
        seed_e2e_room(&project, "room-1-dev-team");
        seed_e2e_room(&project, "room-2-dev-team");
        let root_dir = root_path.join("isolated-root-agent");
        let app_outbox_dir = root_path.join("app-outbox");
        std::fs::create_dir_all(&root_dir).unwrap();
        std::fs::create_dir_all(&app_outbox_dir).unwrap();

        let persist_dir = tempfile::tempdir().expect("persist temp dir");
        let owners = crate::app_state::AppOwners::new();
        let session_mgr = Arc::new(RwLock::new(SessionManager::with_activity_coalescer(
            owners.activity.clone(),
        )));
        let pty_backend = Arc::new(E2ePtyBackend::default());
        let pty_mgr = Arc::new(Mutex::new(PtyManager::new_for_test(pty_backend.clone())));
        let tg_mgr: crate::telegram::manager::TelegramBridgeState = Arc::new(
            tokio::sync::Mutex::new(crate::telegram::manager::TelegramBridgeManager::new(
                Arc::new(Mutex::new(std::collections::HashMap::new())),
            )),
        );
        let settings =
            crate::config::settings::new_settings_state(crate::config::settings::AppSettings {
                project_paths: vec![project.to_string_lossy().into_owned()],
                telegram_bots: vec![crate::telegram::types::TelegramBotConfig {
                    id: E2E_BOT_ID.to_string(),
                    label: E2E_BOT_LABEL.to_string(),
                    token: E2E_BOT_TOKEN.to_string(),
                    chat_id: E2E_BOT_CHAT_ID,
                    color: "#229ED9".to_string(),
                }],
                ..Default::default()
            });
        let network = crate::network::OutboundNetwork::new_for_tests(0);
        let chat_notices: Arc<Mutex<Vec<(String, i64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let notices_ref = Arc::clone(&chat_notices);
        let sender: crate::commands::telegram::transfer::TestChatNoticeFn =
            Arc::new(move |token, chat_id, text| {
                let token = token.to_string();
                let text = text.to_string();
                let notices_ref = Arc::clone(&notices_ref);
                Box::pin(async move {
                    notices_ref.lock().unwrap().push((token, chat_id, text));
                    Ok(())
                })
            });
        let idle_detector = crate::pty::idle_detector::IdleDetector::new(|_| {}, |_| {});
        let app = tauri::test::mock_builder()
            .manage(owners)
            .manage(MasterToken::new(E2E_MASTER_TOKEN.to_string()))
            .manage(AppOutbox::new(
                app_outbox_dir.to_string_lossy().into_owned(),
            ))
            .manage(settings)
            .manage(Arc::clone(&session_mgr))
            .manage(Arc::clone(&pty_mgr))
            .manage(Arc::clone(&tg_mgr))
            .manage(network)
            .manage(crate::pty::input_activity::new_typing_hold_state())
            .manage(crate::commands::telegram::transfer::TestChatNoticeSender(
                sender,
            ))
            .manage(crate::commands::telegram::transfer::TestPersistDir(
                persist_dir.path().to_path_buf(),
            ))
            .manage(Arc::new(RestoreInProgress(
                std::sync::atomic::AtomicBool::new(false),
            )))
            .manage(Arc::new(PurgeGuard::default()))
            .manage(Arc::new(PendingSelfClear::default()))
            .manage(idle_detector)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build offline transfer e2e app");

        let poller = crate::phone::mailbox::MailboxPoller::new(Arc::new(
            crate::config::injected_messages::MessageWarnings::new(),
        ));
        Self {
            _temp: temp,
            root_dir,
            app_outbox_dir,
            lead_dir: project.join(".ac/room-1-dev-team/__agent_tech-lead"),
            dev_dir: project.join(".ac/room-1-dev-team/__agent_dev-rust"),
            room2_dev_dir: project.join(".ac/room-2-dev-team/__agent_dev-rust"),
            persist_dir,
            app,
            session_mgr,
            pty_mgr,
            pty_backend,
            tg_mgr,
            chat_notices,
            poller,
        }
    }

    async fn add_session(
        &self,
        cwd: &std::path::Path,
        is_root: bool,
        with_pty: bool,
        exited: bool,
    ) -> (Uuid, String) {
        let (id, token) = {
            let mgr = self.session_mgr.read().await;
            let session = mgr
                .create_session(
                    "bash".to_string(),
                    Vec::new(),
                    cwd.to_string_lossy().into_owned(),
                    None,
                    None,
                    Vec::new(),
                    false,
                    crate::pty::backend::SessionBackendKind::LocalProcess,
                )
                .await
                .expect("create e2e session");
            if is_root {
                mgr.set_is_root_agent(session.id, true).await;
            }
            if exited {
                mgr.mark_exited(session.id, 0).await;
            }
            (session.id, session.token.to_string())
        };
        if with_pty {
            self.pty_backend.mark_live(id);
            self.pty_mgr
                .lock()
                .unwrap()
                .record_route(id, crate::pty::backend::SessionBackendKind::LocalProcess);
        }
        (id, token)
    }

    async fn attach_initial_bot(&self, session_id: Uuid) {
        self.tg_mgr
            .lock()
            .await
            .insert_test_bridge(session_id, E2E_BOT_ID);
        let mgr = self.session_mgr.read().await;
        mgr.set_telegram_bot_id(session_id, Some(E2E_BOT_ID.to_string()))
            .await;
        crate::config::sessions_persistence::persist_current_state_to_dir_result(
            &mgr,
            self.persist_dir.path(),
        )
        .await
        .expect("persist initial bridge");
    }

    async fn queue_instant_bridge(&self, session_id: Uuid) {
        self.tg_mgr
            .lock()
            .await
            .queue_test_bridge_task_on_attach(session_id, |cancel| {
                tokio::spawn(async move { cancel.cancelled().await })
            });
    }

    async fn process_action(
        &self,
        outbox_dir: &std::path::Path,
        origin: crate::phone::mailbox::OutboxOrigin,
        from: &str,
        token: &str,
        action: &str,
        body: serde_json::Value,
    ) -> (String, String) {
        let msg_id = Uuid::new_v4().to_string();
        let request_id = Uuid::new_v4().to_string();
        std::fs::create_dir_all(outbox_dir).unwrap();
        let payload = serde_json::json!({
            "id": msg_id,
            "token": token,
            "from": from,
            "to": "",
            "body": body.to_string(),
            "mode": "wake",
            "requestId": request_id,
            "timestamp": "2026-12-28T13:00:00Z",
            "action": action,
        });
        let file = crate::phone::types::outbox_message_file(outbox_dir, &msg_id);
        std::fs::write(&file, serde_json::to_string_pretty(&payload).unwrap()).unwrap();
        self.poller
            .process_message(self.app.handle(), &file, origin)
            .await
            .expect("process_message ok");
        (msg_id, request_id)
    }

    fn replica_outbox(agent_dir: &std::path::Path) -> std::path::PathBuf {
        agent_dir
            .join(crate::config::agent_local_dir_name())
            .join("outbox")
    }

    fn read_response(
        caller_dir: &std::path::Path,
        request_id: &str,
    ) -> crate::telegram::transfer_contract::TransferOutcome {
        let path = caller_dir
            .join(crate::config::agent_local_dir_name())
            .join("responses")
            .join(format!("{request_id}.json"));
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("missing response {}: {err}", path.display()));
        serde_json::from_str(&raw).expect("valid TransferOutcome JSON")
    }

    fn assert_delivered_outcome(
        outbox_dir: &std::path::Path,
        caller_dir: &std::path::Path,
        msg_id: &str,
        request_id: &str,
    ) -> crate::telegram::transfer_contract::TransferOutcome {
        assert!(crate::phone::types::outbox_delivered_receipt(outbox_dir, msg_id).exists());
        Self::read_response(caller_dir, request_id)
    }

    fn read_rejected_reason(outbox_dir: &std::path::Path, msg_id: &str) -> String {
        std::fs::read_to_string(crate::phone::types::outbox_rejected_reason(
            outbox_dir, msg_id,
        ))
        .expect("rejected reason file")
    }

    fn persisted_bot_id(&self, session_id: Uuid) -> Option<String> {
        let sid = session_id.to_string();
        crate::config::sessions_persistence::load_sessions_from_dir(self.persist_dir.path())
            .into_iter()
            .find(|row| row.id.as_deref() == Some(sid.as_str()))
            .and_then(|row| row.telegram_bot_id)
    }

    fn last_chat_notice(&self) -> String {
        self.chat_notices
            .lock()
            .unwrap()
            .last()
            .expect("chat notice captured")
            .2
            .clone()
    }

    async fn teardown(&self) {
        let shutdowns = self.tg_mgr.lock().await.cancel_all();
        for s in shutdowns {
            s.abort_now();
        }
    }
}

#[tokio::test]
async fn p02_e2e_positive_root_assign_and_room_handoff() {
    use crate::phone::mailbox::OutboxOrigin;
    use crate::telegram::transfer_contract::{TransferStatus, TELEGRAM_TRANSFER_ACTION};

    let fx = E2eTransferFixture::new();
    let (_root_id, root_tok) = fx.add_session(&fx.root_dir, true, true, false).await;
    let (lead_id, lead_tok) = fx.add_session(&fx.lead_dir, false, true, false).await;
    let (dev_id, _dev_tok) = fx.add_session(&fx.dev_dir, false, true, false).await;

    // (a) Root live session token assigns free bot via `<proj>:<room>` with `--note`.
    fx.queue_instant_bridge(lead_id).await;
    let (id_a, rid_a) = fx
        .process_action(
            &fx.app_outbox_dir,
            OutboxOrigin::Master,
            crate::config::root_agent::ROOT_AGENT_SENDER,
            &root_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "proj-a:room-1-dev-team", "note": "boot handoff" }),
        )
        .await;
    let out_a = E2eTransferFixture::assert_delivered_outcome(
        &fx.app_outbox_dir,
        &fx.root_dir,
        &id_a,
        &rid_a,
    );
    assert_eq!(out_a.status, TransferStatus::Assigned);
    assert!(out_a.notifications.telegram_chat.sent && out_a.notifications.agent_notice.sent);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram assigned to proj-a:room-1-dev-team/tech-lead \
         by agentscommander://root-agent (bot: OpsBot). Note: boot handoff"
    );
    assert_eq!(fx.persisted_bot_id(lead_id).as_deref(), Some(E2E_BOT_ID));
    assert_eq!(
        fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID),
        Some(lead_id)
    );
    let lead_pty = fx.pty_backend.written_text(lead_id);
    assert!(
        lead_pty.contains("has been assigned to this session") && lead_pty.contains("boot handoff")
    );

    // (b) Room orchestrator cedes bot to awake own-room teammate with `--note`.
    fx.queue_instant_bridge(dev_id).await;
    let lead_outbox = E2eTransferFixture::replica_outbox(&fx.lead_dir);
    let (id_b, rid_b) = fx
        .process_action(
            &lead_outbox,
            OutboxOrigin::Replica,
            "proj-a:room-1-dev-team/tech-lead",
            &lead_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({
                "to": "proj-a:room-1-dev-team/dev-rust",
                "note": "rust take over",
            }),
        )
        .await;
    let out_b =
        E2eTransferFixture::assert_delivered_outcome(&lead_outbox, &fx.lead_dir, &id_b, &rid_b);
    assert_eq!(out_b.status, TransferStatus::Transferred);
    assert!(out_b.notifications.telegram_chat.sent && out_b.notifications.agent_notice.sent);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram transferred: proj-a:room-1-dev-team/tech-lead -> \
         proj-a:room-1-dev-team/dev-rust (bot: OpsBot). Note: rust take over"
    );
    assert_eq!(fx.persisted_bot_id(lead_id), None);
    assert_eq!(fx.persisted_bot_id(dev_id).as_deref(), Some(E2E_BOT_ID));
    assert_eq!(
        fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID),
        Some(dev_id)
    );
    let dev_pty = fx.pty_backend.written_text(dev_id);
    assert!(
        dev_pty.contains("has been transferred to this session")
            && dev_pty.contains("rust take over")
    );

    fx.teardown().await;
}

#[tokio::test]
async fn p02_e2e_positive_return_to_root_and_root_revoke() {
    use crate::phone::mailbox::OutboxOrigin;
    use crate::telegram::transfer_contract::{
        TransferStatus, TELEGRAM_DETACH_ACTION, TELEGRAM_TRANSFER_ACTION,
    };

    let fx = E2eTransferFixture::new();
    let (root_id, root_tok) = fx.add_session(&fx.root_dir, true, true, false).await;
    let (dev_id, dev_tok) = fx.add_session(&fx.dev_dir, false, true, false).await;
    fx.attach_initial_bot(dev_id).await;

    // (c) Teammate returns bot to awake Root.
    fx.queue_instant_bridge(root_id).await;
    let dev_outbox = E2eTransferFixture::replica_outbox(&fx.dev_dir);
    let (id_c, rid_c) = fx
        .process_action(
            &dev_outbox,
            OutboxOrigin::Replica,
            "proj-a:room-1-dev-team/dev-rust",
            &dev_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "agentscommander://root-agent" }),
        )
        .await;
    let out_c =
        E2eTransferFixture::assert_delivered_outcome(&dev_outbox, &fx.dev_dir, &id_c, &rid_c);
    assert_eq!(out_c.status, TransferStatus::Transferred);
    assert!(out_c.notifications.telegram_chat.sent && out_c.notifications.agent_notice.sent);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram transferred: proj-a:room-1-dev-team/dev-rust -> \
         agentscommander://root-agent (bot: OpsBot)."
    );
    assert_eq!(fx.persisted_bot_id(root_id).as_deref(), Some(E2E_BOT_ID));
    assert!(fx
        .pty_backend
        .written_text(root_id)
        .contains("has been transferred to this session"));

    // (e) Root revokes bot from awake teammate via `--detach --from`.
    fx.teardown().await;
    fx.attach_initial_bot(dev_id).await;
    let (id_e, rid_e) = fx
        .process_action(
            &fx.app_outbox_dir,
            OutboxOrigin::Master,
            crate::config::root_agent::ROOT_AGENT_SENDER,
            &root_tok,
            TELEGRAM_DETACH_ACTION,
            serde_json::json!({
                "from": "proj-a:room-1-dev-team/dev-rust",
                "note": "incident closed",
            }),
        )
        .await;
    let out_e = E2eTransferFixture::assert_delivered_outcome(
        &fx.app_outbox_dir,
        &fx.root_dir,
        &id_e,
        &rid_e,
    );
    assert_eq!(out_e.status, TransferStatus::Detached);
    assert!(out_e.notifications.telegram_chat.sent && out_e.notifications.agent_notice.sent);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram revoked from proj-a:room-1-dev-team/dev-rust \
         by agentscommander://root-agent (bot: OpsBot). Note: incident closed"
    );
    assert_eq!(fx.persisted_bot_id(dev_id), None);
    assert_eq!(fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID), None);
    let dev_after = fx.pty_backend.written_text(dev_id);
    assert!(
        dev_after.contains("has been detached from this session")
            && dev_after.contains("incident closed")
    );

    fx.teardown().await;
}

#[tokio::test]
async fn p02_e2e_positive_temp_room_tr75_return_to_root_and_self_detach() {
    use crate::phone::mailbox::OutboxOrigin;
    use crate::telegram::transfer_contract::{
        TransferStatus, TELEGRAM_DETACH_ACTION, TELEGRAM_TRANSFER_ACTION,
    };

    let fx = E2eTransferFixture::new();
    let tr75 = TempRoomTr75Guard::create();
    let (root_id, _) = fx.add_session(&fx.root_dir, true, true, false).await;
    let (tr_id, tr_tok) = fx.add_session(tr75.path(), false, true, false).await;
    fx.attach_initial_bot(tr_id).await;

    // (d1) Temp Room returns bot to awake Root.
    fx.queue_instant_bridge(root_id).await;
    let tr_outbox = E2eTransferFixture::replica_outbox(tr75.path());
    let (id_1, rid_1) = fx
        .process_action(
            &tr_outbox,
            OutboxOrigin::Replica,
            "agentscommander://temp-room/tr75",
            &tr_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "agentscommander://root-agent", "note": "tr75 done" }),
        )
        .await;
    let out_1 =
        E2eTransferFixture::assert_delivered_outcome(&tr_outbox, tr75.path(), &id_1, &rid_1);
    assert_eq!(out_1.status, TransferStatus::Transferred);
    assert!(out_1.notifications.telegram_chat.sent && out_1.notifications.agent_notice.sent);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram transferred: agentscommander://temp-room/tr75 -> \
         agentscommander://root-agent (bot: OpsBot). Note: tr75 done"
    );
    assert_eq!(fx.persisted_bot_id(root_id).as_deref(), Some(E2E_BOT_ID));
    assert!(fx.pty_backend.written_text(root_id).contains("tr75 done"));

    // (d2) Temp Room self-detaches.
    fx.teardown().await;
    fx.attach_initial_bot(tr_id).await;
    let (id_2, rid_2) = fx
        .process_action(
            &tr_outbox,
            OutboxOrigin::Replica,
            "agentscommander://temp-room/tr75",
            &tr_tok,
            TELEGRAM_DETACH_ACTION,
            serde_json::json!({ "note": "closing tr75" }),
        )
        .await;
    let out_2 =
        E2eTransferFixture::assert_delivered_outcome(&tr_outbox, tr75.path(), &id_2, &rid_2);
    assert_eq!(out_2.status, TransferStatus::Detached);
    assert!(out_2.notifications.telegram_chat.sent && out_2.notifications.agent_notice.skipped);
    assert_eq!(
        fx.last_chat_notice(),
        "[AgentsCommander] Telegram disconnected from agentscommander://temp-room/tr75 \
         (bot: OpsBot). Note: closing tr75"
    );
    assert_eq!(fx.persisted_bot_id(tr_id), None);
    assert_eq!(fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID), None);

    fx.teardown().await;
}

#[tokio::test]
async fn p02_e2e_negative_master_token_exited_no_pty_and_cross_room_rejected() {
    use crate::phone::mailbox::OutboxOrigin;
    use crate::telegram::transfer_contract::TELEGRAM_TRANSFER_ACTION;

    let fx = E2eTransferFixture::new();
    let (lead_id, lead_tok) = fx.add_session(&fx.lead_dir, false, true, false).await;
    let _ = fx.add_session(&fx.dev_dir, false, false, true).await;
    let _ = fx.add_session(&fx.room2_dev_dir, false, true, false).await;
    fx.attach_initial_bot(lead_id).await;

    // 1. Master token via OutboxOrigin::Master rejected.
    let (id_m, rid_m) = fx
        .process_action(
            &fx.app_outbox_dir,
            OutboxOrigin::Master,
            crate::config::root_agent::ROOT_AGENT_SENDER,
            E2E_MASTER_TOKEN,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "proj-a:room-1-dev-team" }),
        )
        .await;
    assert!(
        E2eTransferFixture::read_rejected_reason(&fx.app_outbox_dir, &id_m)
            .contains("requires a live session token")
    );
    assert!(!fx
        .root_dir
        .join(crate::config::agent_local_dir_name())
        .join("responses")
        .join(format!("{rid_m}.json"))
        .exists());

    // 2. Exited(0) target rejected: zero sessions spawned, source untouched.
    let before = fx.session_mgr.read().await.list_sessions().await.len();
    let lead_outbox = E2eTransferFixture::replica_outbox(&fx.lead_dir);
    let (id_ex, _) = fx
        .process_action(
            &lead_outbox,
            OutboxOrigin::Replica,
            "proj-a:room-1-dev-team/tech-lead",
            &lead_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "proj-a:room-1-dev-team/dev-rust" }),
        )
        .await;
    let reason_ex = E2eTransferFixture::read_rejected_reason(&lead_outbox, &id_ex);
    assert!(reason_ex.contains("is not awake") && reason_ex.contains("implicit wake is disabled"));
    assert_eq!(
        fx.session_mgr.read().await.list_sessions().await.len(),
        before
    );
    assert_eq!(
        fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID),
        Some(lead_id)
    );

    // 3. Active session WITHOUT live PTY rejected, source untouched.
    let _ = fx.add_session(&fx.dev_dir, false, false, false).await;
    let (id_np, _) = fx
        .process_action(
            &lead_outbox,
            OutboxOrigin::Replica,
            "proj-a:room-1-dev-team/tech-lead",
            &lead_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "proj-a:room-1-dev-team/dev-rust" }),
        )
        .await;
    assert!(
        E2eTransferFixture::read_rejected_reason(&lead_outbox, &id_np).contains("is not awake")
    );
    assert_eq!(
        fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID),
        Some(lead_id)
    );

    // 4. Cross-room same-team transfer rejected even when target is awake.
    let (id_cr, _) = fx
        .process_action(
            &lead_outbox,
            OutboxOrigin::Replica,
            "proj-a:room-1-dev-team/tech-lead",
            &lead_tok,
            TELEGRAM_TRANSFER_ACTION,
            serde_json::json!({ "to": "proj-a:room-2-dev-team/dev-rust" }),
        )
        .await;
    assert!(
        E2eTransferFixture::read_rejected_reason(&lead_outbox, &id_cr)
            .contains("Permission denied")
    );
    assert_eq!(
        fx.tg_mgr.lock().await.session_for_bot(E2E_BOT_ID),
        Some(lead_id)
    );

    fx.teardown().await;
}

mod root_wake;
