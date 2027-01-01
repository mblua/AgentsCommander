//! Crate root of `agentscommander_lib`: declares the top-level modules and
//! re-exports the app owners, and holds the Tauri glue that `main.rs` calls.
//!
//! It owns the GUI entry point `run` (delegating preparation and managed-state
//! registration to `app_run`), the `invoke_handler` command table and the
//! shared state aliases (`UpdateCheckState`, `SpecBoardState`). It also
//! implements the subsystems' host traits and the production remote alert
//! ports. It does not parse the command line (`cli` does) and does not own
//! startup preparation or the app state types (`app_run`, `app_state`).

pub mod agent_update;
pub mod agent_version;
pub mod api;
pub mod capture;
pub(crate) mod cleanup_diagnostics;
pub mod cli;
pub mod cli_stdout;
pub mod commands;
pub mod config;
pub(crate) mod context_history;
pub(crate) mod debug_logs;
pub(crate) mod errors;
pub(crate) mod events;
pub(crate) mod filesystem;
pub mod logging;
pub(crate) mod loops;
pub mod network;
pub(crate) mod path_identity;
pub(crate) mod path_utils;
pub mod phone;
pub(crate) mod process;
pub mod pty;
pub(crate) mod pty_input;
pub(crate) mod question_board;
pub(crate) mod repos;
pub mod resource_monitor;
pub mod screenshot;
pub(crate) mod screenshot_hotkey;
pub mod session;
pub mod shutdown;
pub(crate) mod spec_board;
pub mod telegram;
pub mod test_support;
pub mod testability;
pub mod update_check;
pub mod voice;
pub mod web;

mod app_run;
type AppBuilder = tauri::Builder<tauri::Wry>;
mod app_state;
mod co_managed;
mod history_runtime;
mod pty_wiring;
mod quit_gate;
mod reader_demand;
mod restore;
mod startup;
pub(crate) mod token_comparison;
mod web_server;
mod window;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use config::settings::SettingsState;
use pty::idle_detector::IdleDetector;
use pty::manager::PtyManager;
use session::manager::SessionManager;
use shutdown::ShutdownSignal;
#[cfg(test)]
use web::auth::WebAccessToken;

use crate::pty::ArchivePty;

impl<'a, R: tauri::Runtime> tauri::ipc::CommandArg<'a, R> for ArchivePty<'a> {
    fn from_command(
        command: tauri::ipc::CommandItem<'a, R>,
    ) -> Result<Self, tauri::ipc::InvokeError> {
        let state: tauri::State<'a, Arc<Mutex<PtyManager>>> =
            tauri::ipc::CommandArg::from_command(command)?;
        Ok(Self(state.inner()))
    }
}

pub use app_state::{
    AppOwners, ConfigSeedLockState, DetachedSessionsState, MasterToken, RestoreInProgress,
};
#[cfg(test)]
pub(crate) use co_managed::CoManagedTestHooks;
#[cfg(test)]
pub(crate) use co_managed::{
    abstain_reason_label, co_managed_state_reason, co_managed_user_message, route_co_managed_wake,
    CoManagedRoute, CoManagedTrigger,
};
pub(crate) use co_managed::{emit_session_idle_edge, CoManagedSupervisorHandle};
pub(crate) use commands::quit_gate::{
    append_quit_diagnostic, quit_application, quit_gate_progress, quit_gate_register,
    quit_gate_resolve, quit_gate_unregister,
};
#[cfg(test)]
pub(crate) use pty_wiring::{
    codex_activity_factory, QuotaSources, ScraperPatterns, ScraperSamples, WatcherDelivery,
    WatcherPatterns, WatcherSink,
};
pub use startup::AppOutbox;

pub use quit_gate::{
    apply_quit_gate_effects, quit_gate_run, quit_gate_window_gone, QuitAbortReason, QuitGate,
    QuitGateClock, QuitGateEffects, QuitGateHost, QuitGateRegistration, QuitOutcome,
    QuitOutcomeKind, TauriQuitHost, TokioQuitClock, QUIT_GATE_MAIN_LABEL, QUIT_GATE_TIMEOUT,
};
#[cfg(test)]
pub(crate) use reader_demand::{reader_demand_pass, recovery_pass, watch_capture_slots};
#[cfg(test)]
pub(crate) use reader_demand::{tick_raise_calls, tick_recheck_calls};
#[cfg(test)]
pub(crate) use restore::{
    load_startup_sessions, normalize_persisted_active_flags, resolve_is_coord_for_restore,
    restore_session_should_become_active, restore_session_should_wake,
    should_auto_create_root_agent_on_first_restore, should_wake_root_agent_on_restore,
    skip_auto_resume_for_restore, spawn_restore_startup, PersistedActiveFlagNormalization,
    RestoreObserverStartBarrier,
};
pub use startup::{log_naming_migration_summary, preflight_config_startup, StartupError};
pub(crate) use web_server::WEB_SERVER_START_CANCELLED;
pub use web_server::{
    ApiServerHandle, ApiServerTask, WebServerHandle, WebServerLifecycle,
    WebServerLifecycleSnapshot, WebServerStartWaiter, WebServerStopWaiter,
};
#[cfg(test)]
pub(crate) use window::{
    apply_main_display_state, centered_default_main_geometry, effective_main_display_state,
    is_visible_on_monitors, physical_to_logical,
};

// Test-only names the `tests` tree reaches through `super::*`.
#[cfg(test)]
pub(crate) use co_managed::route::{
    co_managed_cycle, commit_co_managed_effect, handle_co_managed_trigger,
    resolve_co_managed_route, CoManagedOutcome,
};
#[cfg(test)]
pub(crate) use co_managed::{
    co_managed_candidate_label, utf8_safe_excerpt, CO_MANAGED_EXCERPT_BYTES,
};
#[cfg(test)]
pub(crate) use config::settings::INSTANCE_FAMILIES_RENAMES;
#[cfg(test)]
use pty::agent_quota::source::SourceSpec;
#[cfg(test)]
use pty::agent_quota::{AgentQuotaSource, QuotaSourceProvider};
#[cfg(test)]
use pty::context_scrape::{ContextPatternSource, ContextSample, ContextSampleSink};
#[cfg(test)]
use pty::watchers::{WatcherEventSink, WatcherPatternSource};
#[cfg(test)]
pub(crate) use reader_demand::{
    release_room_reader_demands_when_globally_off, reraise_room_reader_demands,
};
#[cfg(test)]
pub(crate) use restore::{should_wake_on_restore, should_wake_working_agent_on_restore};
#[cfg(test)]
pub(crate) use startup::{
    preflight_config_startup_for, preflight_config_startup_in, prepare_app_outbox,
    take_naming_migration_summary, StartupErrorKind,
};

/// Snapshot scanner terminality is deliberately not an input here.
///
/// A retained scanner task publishes a response file; its only `SessionManager`
/// access is a read-lock clone, so it cannot leave session state inconsistent
/// and cannot make a session snapshot wrong. Gating persistence on it was not a
/// rare edge either: `SNAPSHOT_SERVER_TIMEOUT` is twice
/// `SHUTDOWN_CLEANUP_BUDGET_SECS`, and the drain correctly refuses to abort
/// owned or finalizer tasks, so any snapshot admitted inside the shutdown window
/// and running near its own legitimate deadline suppressed persistence and cost
/// the user their session list. Retained scanner work is still reported in the
/// shutdown diagnostics.
pub(crate) fn shutdown_persistence_allowed(
    selection_persistence_safe: bool,
    container_cleanup_terminal: bool,
) -> bool {
    selection_persistence_safe && container_cleanup_terminal
}

#[cfg(test)]
pub(crate) fn combined_shutdown_retained_diagnostics(
    selection_retained: Vec<String>,
    container_retained: Vec<String>,
) -> Vec<String> {
    combined_shutdown_retained_diagnostics_with_scanner(
        Vec::new(),
        selection_retained,
        container_retained,
    )
}

pub(crate) fn combined_shutdown_retained_diagnostics_with_scanner(
    scanner_retained: Vec<String>,
    selection_retained: Vec<String>,
    container_retained: Vec<String>,
) -> Vec<String> {
    let scanner = scanner_retained.into_iter().map(|context| {
        crate::pty::container_runtime::normalize_retained_owner_diagnostic(
            "terminalSnapshotScanner",
            context,
        )
    });
    let selection = selection_retained.into_iter().map(|context| {
        crate::pty::container_runtime::normalize_retained_owner_diagnostic("selection", context)
    });
    let container = container_retained.into_iter().map(|context| {
        crate::pty::container_runtime::normalize_retained_owner_diagnostic(
            "containerShutdown",
            context,
        )
    });
    crate::pty::container_runtime::cap_retained_owner_diagnostics(
        scanner.chain(selection).chain(container),
    )
}

// Issue #609 - cached "npm update available" result. Set ONCE by the startup
// check task; read by `get_update_status` so a late-mounting sidebar still
// sees a pending update.
pub use update_check::UpdateCheckState;

/// Floating Spec Board document state.
pub use commands::spec_board::SpecBoardState;

/// #632 - hard ceiling on the shutdown reaper cleanup. For jobbed sessions the Job
/// Object kill already prevented orphans, so exceeding this just stops the
/// best-effort accounting reaper. For a job-less session (assign failed) this bound
/// CAN abandon a still-dying tree, so the Exit handler warns when that is possible
/// (MED-2).
const SHUTDOWN_CLEANUP_BUDGET_SECS: u64 = 5;

pub use session::maintenance::PendingSelfClear;

impl crate::loops::ipc_observer::IpcObserver {
    /// (#1652) Pins the type of the closure `generate_handler!` produces. The
    /// macro's closure parameter is UNANNOTATED and rustc type-checks the body at
    /// the binding that receives it. A bare binding is therefore
    /// `error[E0282]: type annotations needed`, and annotating the OUTER closure's
    /// parameter does not reach it. This method's bound supplies the expected
    /// type on the argument itself. Preferred over
    /// `let generated: Box<dyn Fn(..) -> bool + Send + Sync> = ...` because
    /// `pty_write` is the highest-frequency command and boxing adds an indirection
    /// to every invoke.
    /// #3516 - also stamps every invoke for the observer, so `invoke_handler`
    /// keeps its Length-gate ceiling.
    fn observe_invokes<F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static>(
        self: Arc<Self>,
        generated: F,
    ) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
        // #3832 - one more route would push `invoke_handler` past its ceiling.
        let list_targets: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
            tauri::generate_handler![commands::session::list_preflight_test_targets];
        move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
            self.note_invoke(invoke.message.command());
            if invoke.message.command() == "list_preflight_test_targets" {
                list_targets(invoke)
            } else {
                commands::temp_rooms::dispatch(invoke, &|invoke| {
                    commands::audio_sink::dispatch(invoke, &|invoke| {
                        commands::config::dispatch_web_remote(invoke, &|invoke| {
                            commands::session::dispatch_reset_clean_close(invoke, &|invoke| {
                                commands::context_history::dispatch(invoke, &generated)
                            })
                        })
                    })
                })
            }
        }
    }
}

impl app_run::AppBuilderPort for AppBuilder {
    fn manage_state<T: Send + Sync + 'static>(self, state: T) -> Self {
        self.manage(state)
    }
}

struct TauriSetupHost<'a> {
    app: &'a tauri::App,
}

impl app_run::host::SetupHost for TauriSetupHost<'_> {
    #[cfg(unix)]
    type SignalExit = tauri::AppHandle;

    fn remote_sweeper_seams(&self) -> pty::remote_watcher::RemoteSweeperSeams {
        remote_sweeper_seams()
    }

    fn start_remote_alerts(
        &self,
        transitions: tokio::sync::mpsc::Receiver<pty::remote_watcher::RemoteTransition>,
        shutdown: tokio_util::sync::CancellationToken,
        messages: Arc<config::injected_messages::MessageWarnings>,
    ) {
        drop(start_remote_alerts(
            self.app.handle().clone(),
            transitions,
            shutdown,
            messages,
        ));
    }

    fn start_context_history_runtime(
        &self,
        scopes: Arc<history_runtime::HistoryScopeState>,
        shutdown: tokio_util::sync::CancellationToken,
    ) -> history_runtime::HistoryIngress {
        start_context_history_runtime(scopes, shutdown)
    }

    fn register_context_history_state(
        &self,
        ingress: history_runtime::HistoryIngress,
        scopes: Arc<history_runtime::HistoryScopeState>,
    ) -> Result<(), String> {
        register_context_history_state(self.app, ingress, scopes)
    }

    #[cfg(unix)]
    fn signal_exit_host(&self) -> tauri::AppHandle {
        self.app.handle().clone()
    }
}

#[cfg(unix)]
impl app_run::host::SignalExitHost for tauri::AppHandle {
    fn exit_closing_detached(self) {
        quit_gate::exit_closing_detached(&TauriQuitHost::new(self));
    }
}

/// Shared plugins plus the platform-gated ones, in the original order.
fn plugin_builder(
    #[cfg(target_os = "linux")] display_env: crate::screenshot::DisplayEnvSnapshot,
) -> AppBuilder {
    // Clipboard + global-shortcut plugins are referenced ONLY
    // on Windows, Linux and macOS; every other target never links them. The
    // rest of the builder chain is shared. This predicate must match
    // `Cargo.toml` and `screenshot/mod.rs`.
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());

    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    let builder = builder
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        crate::screenshot::begin_capture_from_hotkey(app.clone());
                    }
                })
                .build(),
        );

    #[cfg(target_os = "linux")]
    let builder = builder.manage(display_env);

    commands::session::selection_executor::install(builder)
}

#[expect(clippy::exit, reason = "Tauri generated thread failure exits")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(
    test_window_placement: Option<crate::testability::window_placement::TestWindowPlacement>,
    ui_automation_enabled: bool,
    owners: AppOwners,
) -> Result<(), StartupError> {
    // FIRST STATEMENT OF run(): capture WAYLAND_SOCKET before Tao/GTK init
    // can unset it via wl_display_connect() (#2809).
    #[cfg(target_os = "linux")]
    let display_env = crate::screenshot::display_env_snapshot();

    let (launch, exit_ctx) =
        app_run::prepare_launch(&owners, test_window_placement, ui_automation_enabled)?;
    let builder = plugin_builder(
        #[cfg(target_os = "linux")]
        display_env,
    );
    let (builder, setup_ctx, ipc_observer) = app_run::manage_launch(builder, &owners, launch);
    builder
        .setup(move |app| app_run::setup::setup(app, setup_ctx, &TauriSetupHost { app }))
        .invoke_handler(invoke_handler(ipc_observer))
        .build(tauri::generate_context!())
        .expect("error while building application")
        .run(exit_callback(
            exit_ctx,
            commands::spec_board::spec_board_close_all,
        ));
    Ok(())
}

/// #2374 - the remote sweeper's production seams. The snapshot destination is
/// the instance config directory, resolved here and never inferred from
/// settings or another artifact.
pub(crate) fn remote_sweeper_seams() -> crate::pty::remote_watcher::RemoteSweeperSeams {
    crate::pty::remote_watcher::RemoteSweeper::production_seams(crate::config::config_dir())
}

// (#1652) Every invoke that reaches the app handler is stamped here,
// before dispatch: the only place in the process that sees the
// frontend -> backend direction as a stream, which is what lets
// `[ipc-observer] SILENCE` speak about the CHANNEL and not one command.
// Entry only - `generate_handler!` returns as soon as the command is
// dispatched, so there is no exit to hook. The exit side is the
// renderer's `settled` accounting (phase 2); the pair separates "never
// arrived" from "never came back".
//
// UNSTABLE API: `tauri::ipc::Invoke`'s own doc comment says it "is used
// internally by macros and is explicitly **NOT** stable"
// (tauri-2.10.3/src/ipc/mod.rs:209). `Cargo.lock` pins 2.10.3 and this
// wrapper is the ONLY place in the app depending on an explicitly
// unstable tauri type. The next tauri bump must re-check three things:
// `Invoke::message` public, `InvokeMessage::command()` public, and
// `generate_handler!` still expanding to a bindable closure expression.
//
// Blind spot, stated: Tauri routes plugin commands (`plugin:window|*`,
// `plugin:event|emit`, `plugin:dialog|open`) through `manager.extend_api`
// in a branch that never reaches `run_invoke_handler`
// (tauri-2.10.3/src/webview/mod.rs:1840-1890), so they never reach this
// closure - and the renderer's registry does not see them either, because
// `@tauri-apps/api`'s window/event/dialog helpers call
// `__TAURI_INTERNALS__.invoke` directly, not `TauriTransport.invoke`. The
// two sides therefore stay symmetric and no false "sent but never
// entered" signal is produced. The `[ipc-blackbox] coverage:` line repeats
// this in every record block.
//
// rustfmt::skip preserves the compact command list for the Length gate.
#[rustfmt::skip]
fn invoke_handler(
    observer: Arc<crate::loops::ipc_observer::IpcObserver>,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    use crate::commands as c;
    observer.observe_invokes(tauri::generate_handler![
        c::session::create_session, c::session::destroy_session, c::session::close_coordinator,
        c::session::restart_session, c::unleashed_replicas::set_replica_unleashed,
        c::session::resolve_blocking_menu, c::session::switch_session, c::session::rename_session,
        c::session::set_last_prompt, c::session::list_sessions, c::session::get_active_session,
        c::session::get_last_agent_message, c::session_warnings::drain_session_warnings,
        quit_gate_register, quit_gate_unregister, quit_gate_resolve, quit_gate_progress,
        append_quit_diagnostic,
        quit_application, c::session::create_root_agent_session, c::task::task_get_title,
        c::task::task_set_title, c::task::task_clean, c::task::task_clean_at,
        c::task::task_set_title_at, c::pty::pty_write, c::pty::get_typing_hold,
        c::pty::toggle_typing_hold, c::pty::pty_resize, c::pty::get_screen_snapshot,
        c::pty::activate_terminal_output, c::pty::detach_terminal_output,
        c::pty::get_session_context, c::pty::get_agent_quota_readings, c::pty::get_watcher_activity,
        c::pty::preview_watcher_pattern, c::pty::preview_watcher_reach, c::config::get_settings,
        c::config::list_agent_file_sources, c::config::read_agent_file_source,
        c::config::save_agent_file_source, c::config::remember_agent_file_source,
        c::config::get_agent_help, c::config::get_coding_agent_catalog,
        c::config::get_coding_agent_welcome_status, c::config::install_coding_agent,
        c::config::get_coding_agent_catalog_report, c::config::list_reseedable_agent_commands,
        c::config::reseed_coding_agent_default, c::config::update_settings,
        c::resource_monitor::get_resource_snapshot, c::resource_monitor::kill_resource_group,
        c::web_browser::web_browser_show, c::web_browser::web_browser_hide,
        c::web_browser::web_browser_navigate, c::web_browser::web_browser_go,
        c::web_browser::web_browser_reload, c::web_browser::web_browser_snapshot,
        c::config::save_settings_draft, c::config::set_terminal_snapshots_enabled,
        c::config::update_coding_agent_profiles, c::config::update_coding_agent_env_settings,
        c::config::set_agent_default_profile, c::config::set_instance_profile_override,
        c::config::resolve_coding_agent_profile, c::config::preview_coding_agent_profile_selection,
        c::config::apply_coding_agent_profile_selection, c::config::preview_selection_lock_removal,
        c::config::apply_selection_lock_removal, c::config::get_replica_selection_default,
        c::config::set_replica_selection_default, c::config::set_sounds_enabled,
        c::config::set_theme_light, c::config::set_main_resource_monitor_attached,
        c::config::set_rail_collapse, c::config::move_coding_agent, c::config::reorder_coding_agent,
        c::config::set_log_level, c::config::get_update_status, c::config::get_agent_update_status,
        c::config::agent_update_answer, c::config::agent_update_cancel,
        c::session::describe_preflight_target, c::session::start_preflight_test,
        c::session::get_preflight_test, c::session::cancel_preflight_test,
        c::config::agent_updates_cancel_all, c::config::get_agent_update_overview,
        c::co_managed::co_managed_get, c::co_managed::co_managed_set_enabled,
        c::co_managed::co_managed_effective_state, c::repos::search_repos, c::repos::git_remote_url,
        c::telegram::telegram_attach, c::telegram::telegram_detach,
        c::telegram::telegram_list_bridges, c::telegram::telegram_get_bridge,
        c::telegram::telegram_send_test, c::telegram::telegram_send_image,
        c::testability::ui_automation_enabled, c::testability::ui_automation_frontend_ready,
        c::testability::ui_automation_complete, c::window::detach_terminal,
        c::window::attach_terminal, c::window::list_detached_sessions,
        c::window::set_detached_geometry, c::window::set_watchers_geometry,
        c::window::set_main_window_placement, c::window::open_in_explorer,
        c::window::open_spec_board_window, c::window::open_resource_monitor_window,
        c::window::dock_resource_monitor_window, c::window::open_watchers_window,
        c::window::get_watchers_scope, c::window::open_external_url, c::window::focus_main_window,
        c::spec_board::spec_board_new, c::spec_board::spec_board_pick_open,
        c::spec_board::spec_board_open, c::spec_board::spec_board_save,
        c::spec_board::spec_board_pick_save, c::spec_board::spec_board_update_content,
        c::spec_board::spec_board_list_snapshots, c::spec_board::spec_board_checkout_snapshot,
        c::spec_board::spec_board_apply_external, c::spec_board::spec_board_keep_mine,
        c::spec_board::spec_board_close, c::coding_agents_transfer::coding_agents_export_pick_save,
        c::coding_agents_transfer::coding_agents_import_pick_open, c::voice::voice_transcribe,
        c::voice::voice_mark_recording, c::voice::voice_had_typing, c::config::save_debug_logs,
        c::config::append_rail_diagnostic, c::config::drain_error_logs,
        c::config::get_error_popup_mutes, c::config::set_error_popup_muted,
        c::config::open_web_remote, c::question_board::question_board_status,
        c::question_board::question_board_open, c::room_stops::room_stops_list,
        c::room_stops::room_stops_mark, c::room_stops::room_stops_settle,
        c::config::start_api_server, c::config::stop_api_server,
        c::config::api_server_status, c::config::mint_api_client, c::config::start_web_server,
        c::config::stop_web_server, c::config::get_web_server_status,
        c::config::get_web_server_owned_status, c::config::list_web_server_interfaces,
        c::config::get_instance_label, c::config::fetch_home_markdown,
        c::agent_creator::pick_folder, c::agent_creator::create_agent_folder,
        c::ac_discovery::task_get_snapshot, c::ac_discovery::task_get_snapshot_at,
        c::ac_discovery::discover_ac_agents, c::ac_discovery::check_project_path,
        c::ac_discovery::create_ac_project, c::ac_discovery::open_project,
        c::ac_discovery::new_project, c::ac_discovery::remove_project,
        c::ac_discovery::archive_project, c::ac_discovery::unarchive_project,
        c::ac_discovery::list_archived_projects, c::ac_discovery::discover_project,
        c::ac_discovery::get_project_file_difference, c::project_settings::get_project_groups,
        c::project_settings::get_project_color_palette,
        c::project_settings::edit_project_color_palette,
        c::project_settings::get_project_color, c::project_settings::set_project_color,
        c::project_settings::update_project_groups, c::non_stop::non_stop_report,
        c::ipc_blackbox::ipc_blackbox_enabled, c::ipc_blackbox::ipc_blackbox_report,
        c::ac_discovery::keep_custom_context_template,
        c::ac_discovery::overwrite_context_template_with_default,
        c::ac_discovery::get_replica_context_files, c::ac_discovery::set_replica_context_files,
        c::loops::create_loop, c::loops::update_loop, c::loops::delete_loop, c::loops::toggle_loop,
        c::loops::run_loop_now, c::loops::get_loop_config, c::loops::list_unresolved_loop_targets,
        c::loops::preview_loop_cron, c::entity_creation::create_agent_matrix,
        c::entity_creation::delete_agent_matrix, c::entity_creation::list_all_agents,
        c::entity_creation::create_team, c::entity_creation::delete_team,
        c::entity_creation::update_team, c::entity_creation::get_team_config,
        c::entity_creation::create_workgroup, c::entity_creation::delete_workgroup,
        c::role_templates::list_role_templates, c::role_templates::get_agency_templates_status,
        c::role_templates::update_agency_templates, c::screenshot::screenshot_get_overlay_state,
        c::screenshot::screenshot_confirm_selection, c::screenshot::screenshot_cancel_capture,
        c::screenshot::screenshot_start_capture, c::screenshot::screenshot_get_hotkey_status,
        c::screenshot::screenshot_reload_hotkey,
    ])
}

impl loops::scheduler::SchedulerHost for tauri::AppHandle {
    fn spawn_background(
        &self,
        future: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>,
    ) {
        drop(tauri::async_runtime::spawn(future));
    }
}

impl<R: tauri::Runtime> loops::ipc_observer::IpcObserverHost for tauri::AppHandle<R> {
    fn spawn_background(
        &self,
        future: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>,
    ) {
        drop(tauri::async_runtime::spawn(future));
    }
}

impl<R: tauri::Runtime> loops::non_stop_watchdog::WatchdogHost for tauri::AppHandle<R> {
    fn settings_owner(&self) -> &SettingsState {
        use tauri::Manager;
        self.state::<SettingsState>().inner()
    }

    fn outbound_network(&self) -> &network::OutboundNetwork {
        use tauri::Manager;
        self.state::<network::OutboundNetwork>().inner()
    }

    fn spawn_background(
        &self,
        future: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>,
    ) {
        drop(tauri::async_runtime::spawn(future));
    }
}

impl web_server::ServerTask {
    pub(crate) fn from_native(join: tauri::async_runtime::JoinHandle<()>) -> Self {
        let abort = join.inner().abort_handle();
        Self::new(
            Box::pin(async move { join.await.map_err(|e| e.to_string()) }),
            abort,
        )
    }
}

impl ApiServerTask {
    pub fn new(
        join: tauri::async_runtime::JoinHandle<()>,
        shutdown: tokio_util::sync::CancellationToken,
        bound_addr: std::net::SocketAddr,
    ) -> Self {
        Self::from_task(
            web_server::ServerTask::from_native(join),
            shutdown,
            bound_addr,
        )
    }
}

#[cfg(test)]
mod tests;

impl testability::ui_automation::UiAutomationHost for tauri::AppHandle {
    fn available_windows(&self) -> Vec<String> {
        let mut labels: Vec<String> = self.webview_windows().keys().cloned().collect();
        let server = tauri::Manager::try_state::<crate::web_server::WebServerHandle>(self)
            .map(|server| server.snapshot());
        let endpoint = server
            .as_ref()
            .filter(|s| s.lifecycle == crate::web_server::WebServerLifecycle::Running)
            .and_then(|s| s.endpoint.as_ref())
            .map(|(bind, port)| (bind.as_str(), *port));
        if tauri::Manager::try_state::<crate::web::automation_page::AutomationPage>(self)
            .is_some_and(|page| page.is_live(endpoint))
        {
            labels.push(crate::testability::ui_automation::QUESTIONS_AUTOMATION_WINDOW.to_string());
        }
        labels.sort();
        labels
    }
    fn spawn_background(&self, future: futures::future::BoxFuture<'static, ()>) {
        tauri::async_runtime::spawn(future);
    }
    fn backend_request<'a>(
        &'a self,
        request: &'a testability::ui_automation::UiAutomationRequest,
    ) -> futures::future::BoxFuture<'a, testability::ui_automation::UiAutomationResponse> {
        Box::pin(
            testability::ui_automation::backend_watchdog::handle_backend_request(self, request),
        )
    }
}

impl<R: tauri::Runtime> testability::ui_automation::backend_watchdog::BackendWatchdogHost
    for tauri::AppHandle<R>
{
    fn resource_monitor(&self) -> Option<Arc<resource_monitor::ResourceMonitorState>> {
        use tauri::Manager;
        self.try_state::<Arc<resource_monitor::ResourceMonitorState>>()
            .map(|state| Arc::clone(state.inner()))
    }
    fn selection_coordinator(&self) -> Option<session::selection::SelectionCoordinator> {
        use tauri::Manager;
        self.try_state::<session::selection::SelectionCoordinator>()
            .map(|state| state.inner().clone())
    }
}

impl<R: tauri::Runtime> update_check::UpdateCheckHost for tauri::AppHandle<R> {
    fn update_settings(&self) -> config::settings::SettingsState {
        Clone::clone(tauri::Manager::state::<SettingsState>(self).inner())
    }
    fn outbound_network(&self) -> network::OutboundNetwork {
        Clone::clone(tauri::Manager::state::<network::OutboundNetwork>(self).inner())
    }
}

// ---------------------------------------------------------------------------
// Production ports
// ---------------------------------------------------------------------------

struct ProductionRemoteAlertPorts {
    messages: Arc<crate::config::injected_messages::MessageWarnings>,
    app: tauri::AppHandle,
    shutdown: tokio_util::sync::CancellationToken,
    warned: Arc<Mutex<std::collections::HashSet<String>>>,
}

impl ProductionRemoteAlertPorts {
    fn new(
        app: tauri::AppHandle,
        shutdown: tokio_util::sync::CancellationToken,
        messages: Arc<crate::config::injected_messages::MessageWarnings>,
    ) -> Self {
        Self {
            messages,
            app,
            shutdown,
            warned: Arc::new(Mutex::new(std::collections::HashSet::new())),
        }
    }
}

impl session::remote_alerts::RemoteAlertPorts for ProductionRemoteAlertPorts {
    fn resolve_orchestrator(
        &self,
        room_dir: String,
    ) -> futures::future::BoxFuture<'static, Option<phone::mailbox::InternalSystemTarget>> {
        use std::path::Path;

        let warned = Arc::clone(&self.warned);
        Box::pin(async move {
            // Resolution does synchronous `read_dir` and `read_to_string`, so it
            // belongs on the blocking pool.
            tauri::async_runtime::spawn_blocking(move || {
                session::remote_alerts::resolve_orchestrator_blocking(Path::new(&room_dir), &warned)
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn deliver(
        &self,
        target: phone::mailbox::InternalSystemTarget,
        notice: phone::mailbox::InternalSystemNotice,
    ) -> futures::future::BoxFuture<'static, Result<(), String>> {
        use phone::mailbox::{InternalNoticeGuard, MailboxPoller};

        let app = self.app.clone();
        let messages = Arc::clone(&self.messages);
        let cancellation = self.shutdown.child_token();
        Box::pin(async move {
            // The PERMISSIVE guard, built here rather than copied from the
            // context-alert actor: a remote notice has no alert state to
            // re-check, and a purge in progress is already deferred inside the
            // mailbox, so a second check would be a second source of one fact.
            let guard: InternalNoticeGuard = Arc::new(|| Ok(()));
            MailboxPoller::new(messages)
                .deliver_internal_system_notice(&app, target, notice, cancellation, guard)
                .await
        })
    }

    fn notify_dials(
        &self,
    ) -> futures::future::BoxFuture<'static, session::remote_alerts::RemoteNotifyDials> {
        use session::remote_alerts::RemoteNotifyDials;
        use tauri::Manager;

        let app = self.app.clone();
        Box::pin(async move {
            // An axis that cannot be read is not an axis that is on: delivering
            // an injection the operator switched off is the one irreversible
            // mistake here.
            let Some(state) = app.try_state::<SettingsState>() else {
                return RemoteNotifyDials {
                    ci: false,
                    staleness: false,
                };
            };
            let settings = match state.current_read().await {
                Ok(settings) => settings,
                Err(_) => {
                    log::debug!("[RemoteAlerts] settings unavailable; denying notifications");
                    return RemoteNotifyDials {
                        ci: false,
                        staleness: false,
                    };
                }
            };
            RemoteNotifyDials {
                ci: settings.ci_activity_enabled && settings.ci_activity_notify_orchestrator,
                staleness: settings.branch_staleness_enabled
                    && settings.branch_staleness_notify_orchestrator,
            }
        })
    }
}

/// One owner retains the active notice through terminal mailbox completion.
fn start_remote_alerts(
    app: tauri::AppHandle,
    transitions: tokio::sync::mpsc::Receiver<pty::remote_watcher::RemoteTransition>,
    shutdown: tokio_util::sync::CancellationToken,
    messages: Arc<crate::config::injected_messages::MessageWarnings>,
) -> tauri::async_runtime::JoinHandle<()> {
    let ports = Arc::new(ProductionRemoteAlertPorts::new(
        app,
        shutdown.clone(),
        messages,
    ));
    tauri::async_runtime::spawn(session::remote_alerts::run(ports, transitions, shutdown))
}

/// #3532: start the one context-history actor on the Tauri runtime and return
/// its ingress. `history_runtime` stays free of Tauri; cancelling `shutdown`
/// flushes the actor for at most its bounded window.
fn start_context_history_runtime(
    scopes: Arc<history_runtime::HistoryScopeState>,
    shutdown: tokio_util::sync::CancellationToken,
) -> history_runtime::HistoryIngress {
    let (ingress, actor) = history_runtime::HistoryRuntime::start(scopes, shutdown);
    tauri::async_runtime::spawn(actor);
    ingress
}

/// #3532: manage the history ingress (restart) and the shared scope state
/// (history IPC) together. Refuses, registering neither, when either is
/// already managed, so the first registration always stays intact.
pub(crate) fn register_context_history_state<R: tauri::Runtime, M: tauri::Manager<R>>(
    app: &M,
    ingress: history_runtime::HistoryIngress,
    scopes: Arc<history_runtime::HistoryScopeState>,
) -> Result<(), String> {
    let ingress_managed = app.try_state::<history_runtime::HistoryIngress>().is_some();
    let scopes_managed = app
        .try_state::<Arc<history_runtime::HistoryScopeState>>()
        .is_some();
    if ingress_managed || scopes_managed {
        return Err("context-history state is already registered".to_string());
    }
    app.manage(ingress);
    app.manage(scopes);
    Ok(())
}

impl pty::container_backend::ContainerBackgroundTasks
    for pty::container_backend::ContainerTransportBackend
{
    fn spawn_background(future: futures::future::BoxFuture<'static, ()>) {
        drop(tauri::async_runtime::spawn(future));
    }
}

impl restore::RestoreStartupTask for tauri::async_runtime::JoinHandle<()> {
    type Error = tauri::Error;
    fn spawn_owned(future: futures::future::BoxFuture<'static, ()>) -> Self {
        tauri::async_runtime::spawn(future)
    }
}

impl resource_monitor::watchdog::ResourceWatchdogTaskScope for ShutdownSignal {
    fn token(&self) -> &tokio_util::sync::CancellationToken {
        ShutdownSignal::token(self)
    }
    fn spawn_owned(&self, future: futures::future::BoxFuture<'static, ()>) {
        tauri::async_runtime::spawn(future);
    }
}

impl pty::terminal_snapshot::TerminalSnapshotArtifactCleanupTaskScope for ShutdownSignal {
    fn spawn_owned(&self, future: futures::future::BoxFuture<'static, ()>) {
        tauri::async_runtime::spawn(future);
    }
}

impl TauriQuitHost {
    pub fn new(app: tauri::AppHandle) -> Self {
        use tauri::Manager;
        let emit_app = app.clone();
        let windows = app.clone();
        Self::from_callbacks(
            Box::new(move |label, event, payload| {
                events::quit_gate::emit_to(&emit_app, label, event, payload)
            }),
            Box::new(move || {
                // Never touches `was_detached`: restore reads the session flag, not
                // the live window set, so detached sessions restore detached.
                let mut closed = Vec::new();
                for (label, window) in windows.webview_windows() {
                    if !label.starts_with("terminal-") {
                        continue;
                    }
                    if let Err(e) = window.destroy() {
                        log::warn!("[shutdown] detached window destroy failed: {label}: {e}");
                    }
                    closed.push(label);
                }
                closed
            }),
            Box::new(move |code| {
                // SINGLE production exit site, called at most once per process. Two
                // callers claim it first: quit_gate_run (QuitGate::try_claim_exit) and
                // the Unix signal route (QuitGate::claim_signal_exit, app_run::signal_exit).
                log_native_close(&app, "app-exit", format_args!("code={code}"));
                app.exit(code);
            }),
        )
    }
}

use tauri::Manager;

impl app_run::exit::ExitHost for tauri::AppHandle {
    fn quit_window_gone(&self, label: &str) {
        if let Some(gate) = self.try_state::<Arc<QuitGate>>() {
            let gate = Arc::clone(gate.inner());
            quit_gate_window_gone(&gate, &TauriQuitHost::new(self.clone()), label);
        }
    }
    fn optional_pty(&self) -> Option<Arc<Mutex<PtyManager>>> {
        self.try_state::<Arc<Mutex<PtyManager>>>()
            .map(|state| Arc::clone(state.inner()))
    }
    fn required_pty(&self) -> Arc<Mutex<PtyManager>> {
        Arc::clone(self.state::<Arc<Mutex<PtyManager>>>().inner())
    }
    fn context_alert_monitor(&self) -> Option<Arc<session::context_alerts::ContextAlertMonitor>> {
        self.try_state::<Arc<session::context_alerts::ContextAlertMonitor>>()
            .map(|monitor| Arc::clone(monitor.inner()))
    }
    fn destroy_main_dependents(&self) {
        if let Some(rm) = self.get_webview_window("resource-monitor") {
            if let Err(e) = rm.destroy() {
                log::warn!("[shutdown] RM window destroy failed: {e}");
            }
        }
        let destroyed = TauriQuitHost::new(self.clone())
            .close_detached_terminals()
            .len();
        if destroyed > 0 {
            log::info!(
                "[shutdown] main destroyed: destroyed {destroyed} detached terminal window(s)"
            );
        }
    }
    fn overlay_destroyed(&self, label: String) {
        let app = self.clone();
        tauri::async_runtime::spawn(async move {
            screenshot::handle_overlay_window_destroyed(app, label).await;
        });
    }
    fn spawn_background<F: std::future::Future<Output = ()> + Send + 'static>(&self, future: F) {
        tauri::async_runtime::spawn(future);
    }
    fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        tauri::async_runtime::block_on(future)
    }
}

fn log_native_close(host: &tauri::AppHandle, stage: &str, details: std::fmt::Arguments<'_>) {
    let claim = host
        .try_state::<Arc<QuitGate>>()
        .map(|gate| gate.exit_snapshot())
        .unwrap_or_else(|| "unknown".into());
    log::info!(
        "[main-close] pid={} source=native stage={stage} claim={claim} {details}",
        std::process::id()
    );
}

pub(crate) fn exit_callback<S, F, FF>(
    ctx: app_run::exit::ExitCtx<S>,
    close_spec: F,
) -> impl FnMut(&tauri::AppHandle, tauri::RunEvent)
where
    S: Clone + Send + 'static,
    F: Fn(S) -> FF + Clone + Send + 'static,
    FF: std::future::Future<Output = ()> + Send + 'static,
{
    let policy = app_run::exit::ExitPolicy {
        cleanup_budget_secs: SHUTDOWN_CLEANUP_BUDGET_SECS,
        persistence_allowed: shutdown_persistence_allowed,
        retained_diagnostics: combined_shutdown_retained_diagnostics_with_scanner,
    };
    move |host, event| {
        #[cfg(not(target_os = "linux"))]
        commands::window::main_window_diagnostics::native_event(host, &event);
        let event = match event {
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Destroyed,
                ..
            } => {
                if label == "main" {
                    let mut others: Vec<_> = host
                        .webview_windows()
                        .into_keys()
                        .filter(|key| key != "main")
                        .collect();
                    others.sort();
                    log_native_close(host, "Destroyed", format_args!("windows={others:?}"));
                }
                app_run::exit::RunExitEvent::WindowDestroyed(label)
            }
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { .. },
                ..
            } if label == "main" => {
                log_native_close(host, "CloseRequested", format_args!("label=main"));
                return;
            }
            tauri::RunEvent::ExitRequested { code, .. } => {
                log_native_close(host, "ExitRequested", format_args!("code={code:?}"));
                return;
            }
            tauri::RunEvent::Exit => {
                log_native_close(host, "Exit", format_args!(""));
                app_run::exit::RunExitEvent::Exit
            }
            _ => return,
        };
        app_run::exit::on_run_event(host, event, &ctx, &policy, &close_spec);
    }
}
