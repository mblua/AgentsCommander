//! The Tauri `.setup` hook of `run()`: everything that needs the live `App`.

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::Manager;

use crate::app_state::{AppOwners, RestoreInProgress};
use crate::commands::ac_discovery::DiscoveryBranchWatcher;
use crate::config::settings::SettingsState;
use crate::pty::git_watcher::{GitState, GitWatcher};
use crate::pty::{
    idle_detector::IdleDetector, manager::PtyManager, remote_watcher::RemoteActivityState,
};
use crate::pty_wiring as pw;
use crate::session::manager::SessionManager;
use crate::shutdown::ShutdownSignal;
use crate::web::{auth::WebAccessToken, broadcast::WsBroadcaster};
use crate::web_server::{
    ApiServerHandle, ApiServerTask, WebServerHandle, WEB_SERVER_START_CANCELLED,
};
use crate::{agent_update, api, commands, config, loops, resource_monitor};

use super::host::SetupHost;

mod geometry;

/// The single owner of the live Tauri `App` that the setup helpers borrow.
pub(super) struct SetupApp<'a, A = tauri::App>(&'a A);

impl<A> Clone for SetupApp<'_, A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for SetupApp<'_, A> {}

impl<A> std::ops::Deref for SetupApp<'_, A> {
    type Target = A;

    fn deref(&self) -> &A {
        self.0
    }
}

pub(crate) struct SetupCtx {
    pub(super) owners: AppOwners,
    pub(super) test_window_placement:
        Option<crate::testability::window_placement::TestWindowPlacement>,
    pub(super) app_handle_lock: Arc<OnceLock<tauri::AppHandle>>,
    pub(super) co_managed_supervisor_for_setup: crate::co_managed::CoManagedSupervisorHandle,
    pub(super) co_managed_triggers:
        tokio::sync::mpsc::UnboundedReceiver<crate::co_managed::CoManagedTrigger>,
    pub(super) response_close_for_setup: crate::pty::manager::ResponseCloseState,
    pub(super) session_mgr_for_git: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) session_mgr_for_git_sweeper: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) session_mgr_for_discovery: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) session_mgr_for_web: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) session_mgr_for_api: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) session_mgr_for_scraper: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) output_senders_for_pty: crate::telegram::manager::OutputSenderMap,
    pub(super) idle_detector_for_pty: Arc<IdleDetector>,
    pub(super) idle_detector_for_setup: Arc<IdleDetector>,
    pub(super) broadcaster_for_pty: WsBroadcaster,
    pub(super) broadcaster_for_web: WsBroadcaster,
    pub(super) web_access_token: Arc<WebAccessToken>,
    pub(super) web_token_for_server: Arc<WebAccessToken>,
    pub(super) settings_for_web: SettingsState,
    pub(super) loop_scheduler_for_setup: Arc<loops::scheduler::LoopScheduler>,
    pub(super) non_stop_state_for_setup: crate::loops::non_stop_watchdog::NonStopWatchdogState,
    pub(super) ipc_observer_for_setup: Arc<crate::loops::ipc_observer::IpcObserver>,
    pub(super) update_check_state_for_setup: crate::update_check::UpdateCheckState,
    pub(super) agent_update_gate_for_setup: Arc<agent_update::AgentUpdateGate>,
    pub(super) shutdown_for_setup: ShutdownSignal,
    pub(super) selection_coordinator_for_setup: crate::session::selection::SelectionCoordinator,
    pub(super) resource_monitor_for_setup: Arc<resource_monitor::ResourceMonitorState>,
    pub(super) ui_automation_state_for_setup: crate::testability::ui_automation::UiAutomationState,
    pub(super) quit_gate_for_setup: Arc<crate::quit_gate::QuitGate>,
}
pub(crate) fn setup(
    app: &tauri::App,
    ctx: SetupCtx,
    host: &impl SetupHost,
) -> Result<(), Box<dyn std::error::Error>> {
    let app = SetupApp(app);
    let messages = ctx.owners.messages;
    // Make AppHandle available to idle detector callbacks
    let _ = ctx.app_handle_lock.set(app.handle().clone());

    // Phase 7: start the Co-managed supervisor once the app
    // handle exists. It owns the slot watchers, the idle-edge handling
    // and the effect, all inside existing SCC members.
    crate::co_managed::route::spawn_co_managed_supervisor(
        app.handle().clone(),
        ctx.co_managed_supervisor_for_setup.clone(),
        ctx.co_managed_triggers,
        ctx.shutdown_for_setup.token().clone(),
    );

    start_startup_housekeeping(app, &ctx.shutdown_for_setup);
    #[cfg(unix)]
    spawn_signal_exit(ctx.quit_gate_for_setup, host);
    let (git_watcher, discovery_branch_watcher) = start_git_and_remote_watchers(
        app,
        [
            ctx.session_mgr_for_git,
            ctx.session_mgr_for_discovery,
            ctx.session_mgr_for_git_sweeper,
        ],
        (ctx.owners.git, ctx.owners.remote),
        &ctx.shutdown_for_setup,
        &messages,
        host,
    );
    let pty_mgr = Arc::new(Mutex::new(PtyManager::with_owners(
        ctx.output_senders_for_pty,
        ctx.idle_detector_for_pty,
        Arc::clone(&git_watcher),
        Some(ctx.broadcaster_for_pty),
        Some(
            ctx.selection_coordinator_for_setup
                .container_lifecycle_sender(),
        ),
        #[cfg(windows)]
        ctx.owners.git_guard.clone(),
        ctx.owners.spawn,
    )));
    prepare_startup_pty(&pty_mgr, &ctx.response_close_for_setup);
    app.manage(pty_mgr.clone());
    spawn_startup_agent_updates(app, &ctx.agent_update_gate_for_setup);
    let admitted = admit_restore_first(app, &ctx.selection_coordinator_for_setup)?;
    start_session_observers(
        app,
        &pty_mgr,
        ctx.session_mgr_for_scraper,
        &ctx.idle_detector_for_setup,
        &ctx.shutdown_for_setup,
        &messages,
        host,
    );
    start_menu_guard_and_ipc_observer(
        app,
        &ctx.response_close_for_setup,
        &pty_mgr,
        &ctx.idle_detector_for_setup,
        &ctx.ipc_observer_for_setup,
        &ctx.shutdown_for_setup,
    );
    start_web_server(
        app,
        WebServerStart {
            settings: ctx.settings_for_web,
            web_token: ctx.web_token_for_server,
            session_mgr: ctx.session_mgr_for_web,
            broadcaster: ctx.broadcaster_for_web,
        },
        &pty_mgr,
        &ctx.shutdown_for_setup,
        &ctx.web_access_token,
    )?;

    start_api_server(
        app,
        &ctx.session_mgr_for_api,
        &pty_mgr,
        &ctx.shutdown_for_setup,
    );

    start_detached_startup_downloads(app, &ctx.update_check_state_for_setup);

    provision_startup_messages(messages.as_ref());

    // §224 A.2.5 / G-IMPL-1 — Set restore_in_progress=TRUE BEFORE the
    // mailbox poller starts. The restore task now also owns the root-agent
    // first-start path, so it must run even with no persisted sessions.
    //
    // SEQUENCE-CRITICAL: `MailboxPoller::start()` spawns a tokio worker
    // task that runs its first poll WITHOUT delay (mailbox.rs:200-204)
    // in parallel with the rest of setup() on the main thread. If a
    // close-session message is queued in any outbox at startup, that
    // first poll picks it up. With the flag stuck false, the race-
    // guard wait loop in handle_close_session (§A.2.5,
    // mailbox.rs:1201-1242) is bypassed → status="no_match" instead
    // of "restore_in_progress", AND the A.7 cleanup (mailbox.rs:1293-
    // 1311) drops the failed-recoverable ghosts the restore loop was
    // about to retry. This recreates the exact silent-success bug
    // an earlier issue was filed to fix.
    //
    // Hoisting the flag set above mailbox_poller.start() closes the
    // race window. The restore task spawned below (§A.2.5 RAII guard)
    // is still responsible for clearing the flag when restore
    // completes (or panics).
    //
    // The matching `load_sessions()` call at the original site is
    // removed; `persisted` is reused by the restore task below.
    let startup_sessions = mark_restore_in_progress(app);

    crate::commands::window::main_window_diagnostics::register_listener(&*app);
    geometry::create_main_window(app, ctx.test_window_placement.as_ref())?;

    // Restore sessions from last run
    //
    // §224 G-IMPL-1 — `persisted` and `restore_flag` are hoisted above
    // mailbox_poller.start() (see comment block there). `persisted` is
    // reused here; the flag is already TRUE when we enter this block.
    // The restore now runs as a spawned runtime task
    // (spawn_restore_startup), never inside a main-thread block_on; the
    // main thread returns to the event loop so the webview can load
    // while the update gate is pending.
    start_restore(
        app,
        RestoreStart {
            admitted,
            startup_sessions,
            idle_detector: ctx.idle_detector_for_setup,
            git_watcher,
            discovery_branch_watcher,
            resource_monitor: ctx.resource_monitor_for_setup,
            selection_coordinator: ctx.selection_coordinator_for_setup,
            loop_scheduler: ctx.loop_scheduler_for_setup,
            non_stop_state: ctx.non_stop_state_for_setup,
            ui_automation_state: ctx.ui_automation_state_for_setup,
            shutdown: ctx.shutdown_for_setup,
            messages,
        },
    );

    Ok(())
}

/// The owned values the startup restore task consumes.
struct RestoreStart {
    admitted: AdmittedRestore,
    startup_sessions: StartupSessions,
    idle_detector: Arc<IdleDetector>,
    git_watcher: Arc<GitWatcher>,
    discovery_branch_watcher: Arc<DiscoveryBranchWatcher>,
    resource_monitor: Arc<resource_monitor::ResourceMonitorState>,
    selection_coordinator: crate::session::selection::SelectionCoordinator,
    loop_scheduler: Arc<loops::scheduler::LoopScheduler>,
    non_stop_state: crate::loops::non_stop_watchdog::NonStopWatchdogState,
    ui_automation_state: crate::testability::ui_automation::UiAutomationState,
    shutdown: ShutdownSignal,
    messages: Arc<crate::config::injected_messages::MessageWarnings>,
}

/// The restore admission taken before the observers start.
struct AdmittedRestore {
    restore_barrier: crate::session::selection::RestoreBarrierGuard,
    restore_observer_barrier: crate::restore::RestoreObserverStartBarrier,
}

/// The settings snapshot and persisted sessions the restore task reuses.
struct StartupSessions {
    settings_snapshot: config::settings::AppSettings,
    persisted: Result<Vec<crate::config::sessions_persistence::PersistedSession>, String>,
}

fn mark_restore_in_progress(app: SetupApp<'_>) -> StartupSessions {
    let restore_settings_snapshot = config::settings::load_settings();
    // Before the load below, which may rewrite the snapshot and change its time.
    let store = config::room_stops::store_path();
    config::room_stops::RoomStopsHandle::start_for_app(app.handle(), store);
    let persisted = load_normalized_startup_sessions(&restore_settings_snapshot);
    let restore_flag = app.state::<Arc<RestoreInProgress>>().inner().clone();
    restore_flag
        .0
        .store(true, std::sync::atomic::Ordering::SeqCst);
    StartupSessions {
        settings_snapshot: restore_settings_snapshot,
        persisted,
    }
}

fn start_startup_housekeeping(app: SetupApp<'_>, shutdown: &ShutdownSignal) {
    spawn_screenshot_hotkey_registration(app);

    // Spawn the background task that emits `error_log_event`
    // pings to the UI when ERROR entries are captured. The task runs
    // OUTSIDE the env_logger format closure (see §3.7 / B1). Entries
    // logged before this point stay buffered; the frontend's first
    // `drain_error_logs` call collects them.
    // Owner: app shutdown.
    let emit_shutdown = shutdown.token().child_token();
    tauri::async_runtime::spawn(crate::logging::spawn_error_emit_task(
        app.handle().clone(),
        emit_shutdown,
    ));

    // Seed `<config_dir>/agent-templates/` + README on startup.
    crate::commands::role_templates::ensure_default_templates_dir_at_config();
    // GC the context-cache: unlink generated *-context-*.md files
    // older than the retention window. Cleans orphans from removed
    // workgroups AND caps the unbounded-growth secondary finding. Robust +
    // self-healing: live agents re-write their cache every launch.
    crate::config::session_context::sweep_context_cache_at_startup();
}

/// #5275: logs SIGTERM, SIGHUP and SIGINT and sends the first one through the
/// single orderly exit, bounded by the watchdog. Not tied to `ShutdownSignal`,
/// so repeats are still logged during shutdown. Runs on its own thread
/// (`signal_exit::spawn_listener`).
#[cfg(unix)]
fn spawn_signal_exit(gate: Arc<crate::quit_gate::QuitGate>, host: &impl SetupHost) {
    use super::host::SignalExitHost;
    use super::signal_exit::{self, SignalExit, SIGNAL_EXIT_DEADLINE};
    let exit = host.signal_exit_host();
    let first = move |s: &SignalExit| {
        let name = s.name;
        signal_exit::spawn_watchdog(s.signo, SIGNAL_EXIT_DEADLINE, move || {
            let secs = SIGNAL_EXIT_DEADLINE.as_secs();
            log::error!("[signal] shutdown exceeded {secs}s after {name}; forcing exit");
            log::logger().flush();
        });
        if gate.claim_signal_exit() {
            exit.exit_closing_detached();
        } else {
            log::warn!("[signal] exit already claimed by quit gate; waiting");
        }
    };
    let _ready = signal_exit::spawn_listener(first);
}

fn start_restore(app: SetupApp<'_>, start: RestoreStart) {
    let RestoreStart {
        admitted,
        startup_sessions,
        ..
    } = start;
    let session_mgr_clone = app
        .state::<Arc<tokio::sync::RwLock<SessionManager>>>()
        .inner()
        .clone();
    let pty_mgr_clone = app.state::<Arc<Mutex<PtyManager>>>().inner().clone();
    let settings_state_clone = app.state::<SettingsState>().inner().clone();
    let app_handle = app.handle().clone();

    // Read the new setting and always discover teams (the coord check
    // is run for every persisted session, regardless of the setting's value).
    let settings_snapshot = startup_sessions.settings_snapshot.clone();
    let setting_on = settings_snapshot.restore_coordinator_wake_state;
    let teams = crate::config::teams::discover_teams();

    log_restore_inventory(
        teams.len(),
        settings_snapshot.project_paths.len(),
        setting_on,
        startup_sessions.persisted.as_ref().map_or(0, Vec::len),
    );

    // §224 A.2.5 — RAII guard inside the closure clears the flag
    // on normal exit AND on panic unwind so the daemon can't get
    // stuck advertising "still restoring" forever.
    //
    // §224 G-IMPL-1 — the upper hoisted block already set the flag
    // TRUE before mailbox_poller.start(); we only need to grab a
    // fresh Arc clone here for the RAII guard inside the spawned task.
    let restore_flag_for_task = app.state::<Arc<RestoreInProgress>>().inner().clone();
    let restore_transaction_for_task = admitted.restore_barrier.transaction(app.handle().clone());

    crate::restore::native::start_native_restore_startup(
        app_handle,
        admitted.restore_barrier,
        Arc::new(admitted.restore_observer_barrier),
        restore_transaction_for_task,
        restore_flag_for_task,
        session_mgr_clone,
        pty_mgr_clone,
        settings_state_clone,
        settings_snapshot,
        startup_sessions.persisted,
        teams,
        setting_on,
        start.idle_detector,
        start.git_watcher,
        start.discovery_branch_watcher,
        start.resource_monitor,
        start.selection_coordinator,
        start.loop_scheduler,
        start.non_stop_state,
        start.ui_automation_state,
        start.shutdown,
        start.messages,
    );
}

// Registered here, at the top of setup, and NOT in the
// post-restore tail where a308271c parked it by adjacency: the
// registration depends only on the global-shortcut plugin plus the
// `SettingsState` and `ScreenshotHotkeyState` managed above, so
// waiting for the restore left the hotkey dead for the whole
// restore window, which grows with the number of sessions. Its own
// short task keeps the async settings read off the main thread; a
// `block_on` here would reintroduce the WebView2 starvation.
fn spawn_screenshot_hotkey_registration(app: SetupApp<'_>) {
    let app_for_hotkey = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let (configured, hyprland_bind) = {
            let state = app_for_hotkey.state::<SettingsState>();
            let settings = state.read().await;
            (
                settings.screenshot_capture_hotkey.clone(),
                settings.screenshot_hyprland_bind,
            )
        };
        match crate::screenshot::register_configured_hotkey(
            &app_for_hotkey,
            &configured,
            hyprland_bind,
        ) {
            Ok(()) => log::info!("[screenshot] global hotkey registered '{configured}'"),
            Err(error) => {
                log::warn!("[screenshot] global hotkey registration failed: {error}");
            }
        }
    });
}

/// Starts the git branch watchers, then remote activity, sharing one settings clone.
fn start_git_and_remote_watchers(
    app: SetupApp<'_>,
    [git_rows, rows, sweep_rows]: [Arc<tokio::sync::RwLock<SessionManager>>; 3],
    (git, remote): (Arc<GitState>, Arc<RemoteActivityState>),
    shutdown_for_setup: &ShutdownSignal,
    messages: &Arc<crate::config::injected_messages::MessageWarnings>,
    host: &impl SetupHost,
) -> (Arc<GitWatcher>, Arc<DiscoveryBranchWatcher>) {
    let settings = app.state::<SettingsState>().inner().clone();
    let watchers = start_git_watchers(
        app,
        settings.clone(),
        git_rows.clone(),
        rows,
        sweep_rows,
        &git,
        shutdown_for_setup,
    );
    start_remote_activity(
        app,
        settings,
        git_rows,
        (git, remote),
        shutdown_for_setup,
        messages,
        host,
    );
    watchers
}

fn start_git_watchers(
    app: SetupApp<'_>,
    settings: SettingsState,
    git_rows: Arc<tokio::sync::RwLock<SessionManager>>,
    rows: Arc<tokio::sync::RwLock<SessionManager>>,
    sweep_rows: Arc<tokio::sync::RwLock<SessionManager>>,
    git: &Arc<GitState>,
    shutdown_for_setup: &ShutdownSignal,
) -> (Arc<GitWatcher>, Arc<DiscoveryBranchWatcher>) {
    use crate::pty::git_watcher::GitSweeper;
    // Git branch watcher: polls git branch for each session every 5s
    let ui = app.handle().clone();
    let git_watcher = GitWatcher::with_state(git_rows, ui.clone(), git.clone());
    // Register for Tauri commands that take `State<'_, Arc<GitWatcher>>` (e.g. `update_team`). Must
    // happen BEFORE the `PtyManager::new(..., git_watcher, ...)` move below.
    app.manage(Arc::clone(&git_watcher));
    // Discovery branch watcher: polls git branch for discovered replicas every 15s
    let discovery_branch_watcher = DiscoveryBranchWatcher::with_state(ui, rows, git.clone());
    app.manage(Arc::clone(&discovery_branch_watcher));
    // The single global POLLING producer of per-repo git state. Both watchers read its
    // published snapshot instead of spawning `git` themselves.
    //
    // Started HERE and not inside `restore_observer_barrier` for exactly one reason: that barrier
    // gates observers which mutate session metadata or persistence, and this one mutates neither,
    // it only publishes into process-local maps. The construction point buys no head start by
    // itself, because at this point there is nothing to sweep (sessions are restored below,
    // discovery is frontend-driven). Cold start is governed by the empty-round floor instead (plan
    // D3). Do not move this under the barrier, and do not "restore" a head-start rationale that was
    // never true.
    let git_sweeper = GitSweeper::with_state(sweep_rows, settings, git.clone());
    git_sweeper.start(shutdown_for_setup.clone());
    (git_watcher, discovery_branch_watcher)
}

fn start_remote_activity(
    app: SetupApp<'_>,
    settings: SettingsState,
    git_rows: Arc<tokio::sync::RwLock<SessionManager>>,
    (git, remote): (Arc<GitState>, Arc<RemoteActivityState>),
    shutdown_for_setup: &ShutdownSignal,
    messages: &Arc<crate::config::injected_messages::MessageWarnings>,
    host: &impl SetupHost,
) {
    use crate::pty::remote_watcher::RemoteSweeper;
    // The remote activity producer: asks GitHub, through `gh`, whether CI runs on each room
    // repo's exact HEAD and whether the default branch is ahead. Beside `GitSweeper` for the same
    // reason it sits there: it mutates no session metadata, it only publishes into process-local
    // maps. Phase B consumes the transition stream: the notifier started below is its only
    // consumer.
    let (remote_sweeper, remote_transitions) = RemoteSweeper::with_state(
        git_rows,
        settings,
        crate::events::pty::remote_activity_emitter(app.handle().clone()),
        host.remote_sweeper_seams(),
        git,
        remote,
    );
    let _ = remote_sweeper.start(shutdown_for_setup.clone());
    // Phase B - the transition stream's consumer. Started beside the sweeper that produces
    // it, in this same setup closure, and handed a child of the same shutdown token, so the
    // notifier stops when the app does. It injects only into a room orchestrator, and only when
    // both its feature dial and its notify dial are on. The JoinHandle is dropped on purpose: the
    // monitor's lifecycle is its shutdown token and the sweeper's channel, not a join at exit.
    host.start_remote_alerts(
        remote_transitions,
        shutdown_for_setup.token().child_token(),
        messages.clone(),
    );
}

// Startup coding-agent update flow. Spawned BEFORE the
// restore task is submitted so every session open (restore, GUI,
// web, phone) blocks inside `create_session_inner_impl` until the
// updates finish or time out.
fn spawn_startup_agent_updates(
    app: SetupApp<'_>,
    agent_update_gate_for_setup: &Arc<agent_update::AgentUpdateGate>,
) {
    let app_for_agent_updates = app.handle().clone();
    let gate_for_setup = Arc::clone(agent_update_gate_for_setup);
    tauri::async_runtime::spawn(async move {
        crate::agent_update::run_startup_updates(app_for_agent_updates, gate_for_setup).await;
    });
}

fn admit_restore_first(
    app: SetupApp<'_>,
    selection_coordinator_for_setup: &crate::session::selection::SelectionCoordinator,
) -> Result<AdmittedRestore, Box<dyn std::error::Error>> {
    selection_coordinator_for_setup
        .start(app.handle().clone())
        .map_err(|error| error.to_string())?;
    let restore_observer_barrier = crate::restore::RestoreObserverStartBarrier::default();
    let restore_barrier =
        tauri::async_runtime::block_on(selection_coordinator_for_setup.submit_restore_first())?;
    restore_observer_barrier.mark_restore_admitted()?;
    app.state::<Arc<RestoreInProgress>>()
        .0
        .store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(AdmittedRestore {
        restore_barrier,
        restore_observer_barrier,
    })
}

fn start_session_observers(
    app: SetupApp<'_>,
    pty_mgr: &Arc<Mutex<PtyManager>>,
    session_mgr_for_scraper: Arc<tokio::sync::RwLock<SessionManager>>,
    idle_detector_for_setup: &Arc<IdleDetector>,
    shutdown_for_setup: &ShutdownSignal,
    messages: &Arc<crate::config::injected_messages::MessageWarnings>,
    host: &impl SetupHost,
) {
    // Context-alert actor. Start it before the scraper so the bounded sender
    // exists before the first sample; manage it for final joined shutdown.
    let context_alert_monitor = crate::session::context_alerts::ContextAlertMonitor::start(
        app.handle().clone(),
        shutdown_for_setup.token().child_token(),
        messages.clone(),
    );
    app.manage(Arc::clone(&context_alert_monitor));
    // Context history. Its ingress is an independent fanout of the same
    // bounded sample bridge; shutdown cancels the actor, which flushes for at most
    // `SHUTDOWN_FLUSH` and never blocks quit.
    let settings = app.state::<SettingsState>().inner().clone();
    let history_scopes = Arc::new(crate::history_runtime::HistoryScopeState::new(
        Arc::new(pw::HistorySessions {
            session_mgr: Arc::clone(&session_mgr_for_scraper),
        }),
        Arc::new(
            crate::app_run::history_environment::DiskProjectEnvironment::new(settings.clone()),
        ),
    ));
    let history_ingress = host.start_context_history_runtime(
        Arc::clone(&history_scopes),
        shutdown_for_setup.token().child_token(),
    );
    let registered = host.register_context_history_state(history_ingress.clone(), history_scopes);
    if let Err(error) = registered {
        log::error!("[context-history] {error}; keeping the first registration");
    }
    // Context scrape. Must be after `.manage(settings)` above, since the
    // pattern adapter reads settings back out of managed state. Mirrors GitWatcher.
    let context_scraper = crate::pty::context_scrape::ContextScraper::new(
        Arc::new(pw::ScraperRows {
            pty_mgr: pty_mgr.clone(),
            poison_logged: AtomicBool::new(false),
        }),
        Arc::new(pw::ScraperPatterns { settings }),
        Arc::new(pw::ScraperSink {
            app_handle: app.handle().clone(),
        }),
        Arc::new(pw::ScraperSamples {
            sender: context_alert_monitor.sender(),
            closed_logged: AtomicBool::new(false),
            saturated: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
            history: Some(history_ingress),
        }),
        Arc::new(pw::ScraperPersist {
            session_mgr: session_mgr_for_scraper,
        }),
    );
    context_scraper.start(shutdown_for_setup.clone());
    app.manage(Arc::clone(&context_scraper));
    // Agent quota engine. A sibling of the scraper, same construction shape, and
    // like it must come after `.manage(settings)`.
    let agent_quota_engine = crate::pty::agent_quota::AgentQuotaEngine::new(
        Arc::new(pw::QuotaRows {
            pty_mgr: pty_mgr.clone(),
            poison_logged: AtomicBool::new(false),
        }),
        Arc::new(pw::QuotaSources {
            settings: app.state::<SettingsState>().inner().clone(),
        }),
        Arc::new(pw::QuotaSink {
            app_handle: app.handle().clone(),
        }),
    );
    agent_quota_engine.start(shutdown_for_setup.clone());
    app.manage(Arc::clone(&agent_quota_engine));
    start_watcher_engine(app, pty_mgr, idle_detector_for_setup, shutdown_for_setup);
}

fn start_watcher_engine(
    app: SetupApp<'_>,
    pty_mgr: &Arc<Mutex<PtyManager>>,
    idle_detector_for_setup: &Arc<IdleDetector>,
    shutdown_for_setup: &ShutdownSignal,
) {
    // Watcher engine. A SIBLING of the scraper above, not an extension of it:
    // different interval, different modes, its own history. Same construction shape,
    // and for the same reason it must come after `.manage(settings)`.
    let watcher_history: crate::pty::watchers::history::WatcherHistoryState =
        Arc::new(crate::pty::watchers::history::WatcherHistory::default());
    // Plus the internal Codex activity factory over the idle detector.
    let watcher_engine = crate::pty::watchers::WatcherEngine::new_with_activity_factory(
        Arc::new(pw::WatcherBackends {
            pty_mgr: pty_mgr.clone(),
            poison_logged: AtomicBool::new(false),
        }),
        Arc::new(pw::WatcherPatterns {
            settings: app.state::<SettingsState>().inner().clone(),
            log: Default::default(),
        }),
        Arc::new(pw::WatcherSink {
            history: Arc::clone(&watcher_history),
            delivery: pw::WatcherDelivery::to_watchers_window(app.handle().clone()),
        }),
        Arc::clone(&watcher_history),
        Some(pw::codex_activity_factory(idle_detector_for_setup)),
    );
    watcher_engine.start(shutdown_for_setup.clone());
    app.manage(Arc::clone(&watcher_engine));
    app.manage(watcher_history);
}

fn start_menu_guard_and_ipc_observer(
    app: SetupApp<'_>,
    response_close_for_setup: &crate::pty::manager::ResponseCloseState,
    pty_mgr: &Arc<Mutex<PtyManager>>,
    idle_detector_for_setup: &Arc<IdleDetector>,
    ipc_observer_for_setup: &Arc<crate::loops::ipc_observer::IpcObserver>,
    shutdown_for_setup: &ShutdownSignal,
) {
    // / proactive detection of terminal blocking menus
    let menu_guard = Arc::new(crate::pty::menu_guard::MenuGuard::with_response_close(
        config::settings::BlockingMenusStore::load_from_config_dir(),
        response_close_for_setup.clone(),
    ));
    if app
        .try_state::<crate::pty::input_activity::TypingHoldState>()
        .is_some()
        && app
            .try_state::<crate::pty::manager::ResponseCloseState>()
            .is_some_and(|bound| bound.same_state(response_close_for_setup))
    {
        response_close_for_setup.bind_publisher(crate::pty::manager::ResponseClosePublisher::Hold);
    }
    let manager = tauri::async_runtime::block_on(async {
        let managed = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
        let guard = managed.read().await;
        guard.clone()
    });
    enable_response_close_readiness(
        response_close_for_setup,
        &manager,
        pty_mgr,
        idle_detector_for_setup,
        &menu_guard,
    );
    crate::config::settings::refresh_shipped_agent_help_from_config_dir();
    menu_guard.start(app.handle().clone(), shutdown_for_setup.clone());
    // Started at the top of setup and NOT in the post-restore
    // tail: a freeze detector that waits for the restore is blind for
    // exactly the window that grows with the session count. It depends
    // only on the app handle and the shutdown signal, both available
    // here. Same reasoning as the hotkey registration above.
    crate::loops::ipc_observer::start(
        app.handle().clone(),
        std::sync::Arc::clone(ipc_observer_for_setup),
        shutdown_for_setup.clone(),
    );
    app.manage(Arc::clone(&menu_guard));
}

fn provision_startup_messages(messages: &crate::config::injected_messages::MessageWarnings) {
    use crate::config::injected_messages as injected;
    if let Err(e) = crate::config::root_agent::startup::ensure_root_agent_dir() {
        log::error!("[root-agent] Failed to provision root agent directory: {e}");
    }

    // Seed and reconcile the operator-editable injected-message templates. Best effort,
    // never fatal, matching the block above.
    //
    // The ordering is NOT load-bearing: `render` resolves from the registry or the embedded default
    // and never fails, so an alert firing before this point still renders correctly. The cost is
    // bounded and small (one read plus at most three small atomic writes on the setup thread), not
    // "non-blocking"; moving it to tokio::spawn would buy nothing and would race the registry load.
    if let Some(dir) = crate::config::config_dir() {
        if let Err(e) = injected::ensure_injected_messages(&dir, messages) {
            log::warn!("[injected-messages] provisioning failed: {e}");
        }
    }
    // Force the registry once, so the first alert - whose line() runs
    // on a tokio worker - never performs a blocking read there.
    let _ = injected::registry(messages);
}

fn load_normalized_startup_sessions(
    restore_settings_snapshot: &config::settings::AppSettings,
) -> Result<Vec<crate::config::sessions_persistence::PersistedSession>, String> {
    // The orphan purge now takes the async `sessions_save_lock()`
    // across its load+filter+save so it cannot clobber a concurrently
    // persisted raise-hand. This sync `setup` body runs on the main
    // thread (outside any runtime worker), so `block_on` is safe here,
    // matching the existing `tauri::async_runtime::block_on` uses in the
    // run-event handler. The lock is uncontended at this point (the
    // mailbox poller and other writers start below), so it returns
    // immediately.
    let mut persisted = crate::restore::load_startup_sessions(restore_settings_snapshot, |paths| {
        tauri::async_runtime::block_on(
            crate::config::sessions_persistence::load_sessions_purging_outside_project_paths(
                paths,
                restore_settings_snapshot,
            ),
        )
    });
    if let Err(error) = &persisted {
        log::error!("[restore] Project state unavailable; session load/purge skipped: {error}");
    }
    if let Ok(persisted) = &mut persisted {
        match crate::restore::normalize_persisted_active_flags(persisted) {
            crate::restore::PersistedActiveFlagNormalization::Zero => {
                log::debug!("[restore] persisted selection flags normalized: zero");
            }
            crate::restore::PersistedActiveFlagNormalization::One { index } => {
                log::debug!(
                    "[restore] persisted selection flags normalized: exactly one \
                        rowIndex={index}"
                );
            }
            crate::restore::PersistedActiveFlagNormalization::Multiple { identities } => {
                log::warn!(
                    "[restore] inconsistent was_active flags count={} rows=[{}]; exact \
                        target cleared for eligible-live fallback",
                    identities.len(),
                    identities.join(", ")
                );
            }
        }
    }
    persisted
}

fn prepare_startup_pty(
    pty_mgr: &Arc<Mutex<PtyManager>>,
    response_close_for_setup: &crate::pty::manager::ResponseCloseState,
) {
    pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .bind_response_close(response_close_for_setup.clone());
    PtyManager::install_container_route_remover(pty_mgr);
    pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .cleanup_container_orphans_on_startup();
}

fn log_restore_inventory(
    team_count: usize,
    project_path_count: usize,
    setting_on: bool,
    persisted_count: usize,
) {
    // Grinch Z10 — diagnostic: empty `teams` after a project-path rename
    // is a real failure mode; without this line the user sees coords stay
    // dormant with no log clue. Emits exactly once per launch.
    log::info!(
        "[restore] {team_count} teams discovered across {project_path_count} project paths; \
        setting_on={setting_on}; \
            evaluating {persisted_count} persisted sessions"
    );
}

fn enable_response_close_readiness(
    response_close_for_setup: &crate::pty::manager::ResponseCloseState,
    manager: &SessionManager,
    pty_mgr: &Mutex<PtyManager>,
    idle_detector_for_setup: &IdleDetector,
    menu_guard: &crate::pty::menu_guard::MenuGuard,
) {
    let response_close_wired = {
        let pty = pty_mgr
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::window::response_close_wiring_matches(
            response_close_for_setup,
            manager,
            &pty,
            idle_detector_for_setup,
            menu_guard,
        )
    };
    if !response_close_wired || response_close_for_setup.try_enable_readiness().is_err() {
        response_close_for_setup.fail_closed();
        log::warn!(
            "[response-close] safety publisher wiring unavailable; readiness remains disabled"
        );
    }
}

fn start_detached_startup_downloads(
    app: SetupApp<'_>,
    update_check_state_for_setup: &crate::update_check::UpdateCheckState,
) {
    // Detached "npm update available" check. Fully fail-silent;
    // detached so startup is never blocked or delayed (acceptance criterion).
    let app_handle_for_update = app.handle().clone();
    let update_cache = Arc::clone(update_check_state_for_setup);
    tauri::async_runtime::spawn(async move {
        crate::update_check::run_startup_check(app_handle_for_update, update_cache).await;
    });

    // Detached remote blocking-menu patterns download. Fail-silent; applies at the
    // next start.
    let app_handle_for_remote_menus = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        crate::update_check::run_remote_blocking_menus_startup(app_handle_for_remote_menus).await;
    });
    // Detached remote per-agent help download. Fail-silent; applies at the next
    // start.
    let app_handle_for_remote_agent_help = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        crate::update_check::run_remote_agent_help_startup(app_handle_for_remote_agent_help).await;
    });
}

/// The owned values the web server start consumes.
pub(super) struct WebServerStart {
    pub(super) settings: SettingsState,
    pub(super) web_token: Arc<WebAccessToken>,
    pub(super) session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    pub(super) broadcaster: WsBroadcaster,
}

// Start web server if enabled in settings
pub(super) fn start_web_server(
    app: SetupApp<'_>,
    start: WebServerStart,
    pty_mgr: &Arc<Mutex<PtyManager>>,
    shutdown: &ShutdownSignal,
    web_access_token: &WebAccessToken,
) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(crate::question_board::store::QuestionBoardState::initialize());
    crate::commands::web::resume_pending_notices(app.handle().clone());
    // The authoritative scope of the activity window. `open_watchers_window` writes it
    // before every emit and the window pulls it after subscribing, so a re-scope that
    // races the window's own load is recovered instead of dropped in silence.
    app.manage(commands::window::WatchersScopeState::default());
    let dispatcher =
        crate::web::commands::WebCommandsDispatcher::new(crate::web::commands::WsState::new(
            Arc::clone(&start.session_mgr),
            Arc::clone(pty_mgr),
            Arc::clone(&start.settings),
            start.broadcaster.clone(),
            app.handle().clone(),
        ));
    if !app.manage(crate::web::command_port::ManagedWebCommandDispatcher(
        Arc::new(dispatcher),
    )) {
        return Err("Web command dispatcher is already registered".into());
    }
    let web_settings = config::settings::load_settings();
    if web_settings.web_server_enabled {
        let ws_handle = app.state::<WebServerHandle>().inner().clone();
        let telegram_settings = Arc::clone(&start.settings);
        let telegram_web_token = Arc::clone(&start.web_token);
        let waiter = commands::config::begin_web_server_start(
            ws_handle.clone(),
            start.settings,
            start.web_token,
            start.session_mgr,
            pty_mgr.clone(),
            start.broadcaster,
            app.handle().clone(),
            shutdown.clone(),
            commands::config::WebServerBindRule::Configured,
        );
        match tauri::async_runtime::block_on(waiter.wait()) {
            Ok(true) => {
                if let Some((bind, port)) = ws_handle.snapshot().endpoint {
                    println!(
                        "[web-token] Remote URL: \
                            http://{}:{}/?window=main&remoteToken={}",
                        bind,
                        port,
                        web_access_token.value()
                    );
                }
                if web_settings.web_server_send_url_to_telegram_on_start
                    && !web_settings.telegram_bots.is_empty()
                {
                    commands::config::spawn_startup_web_url_telegram_send(
                        app.handle().clone(),
                        ws_handle,
                        telegram_settings,
                        telegram_web_token,
                        shutdown.token().child_token(),
                    );
                }
            }
            Ok(false) => {}
            Err(error) if error == WEB_SERVER_START_CANCELLED => {
                log::info!("[web-server] autostart cancelled by lifecycle stop");
            }
            Err(error) => {
                log::warn!("[web-server] startup failed: {error}");
            }
        }
    }
    Ok(())
}

// Start the control-plane API server if enabled in settings.
// Opt-in (default false), mirroring the web server block above. The
// managed handle is stored only after bind readiness is confirmed.
pub(super) fn start_api_server(
    app: SetupApp<'_>,
    session_mgr_for_api: &Arc<tokio::sync::RwLock<SessionManager>>,
    pty_mgr: &Arc<Mutex<PtyManager>>,
    shutdown: &ShutdownSignal,
) {
    let api_settings = config::settings::load_settings();
    if api_settings.api_server_enabled {
        let bind = api_settings.api_server_bind.clone();
        let port = api_settings.api_server_port;
        let api_shutdown = shutdown.token().child_token();
        let server_start = api::start_server(
            bind,
            port,
            app.handle().clone(),
            session_mgr_for_api.clone(),
            pty_mgr.clone(),
            api_shutdown.clone(),
        );
        match tauri::async_runtime::block_on(api::wait_for_startup_ready(server_start.readiness)) {
            Ok(bound_addr) => {
                let api_handle = app.state::<ApiServerHandle>();
                if let Err(e) = api_handle.store_if_idle(ApiServerTask::new(
                    server_start.join_handle,
                    api_shutdown,
                    bound_addr,
                )) {
                    log::error!("[api-server] failed to store server handle: {e}");
                }
            }
            Err(err) => {
                api_shutdown.cancel();
                log::warn!("[api-server] startup failed: {err}");
            }
        }
    }
}
