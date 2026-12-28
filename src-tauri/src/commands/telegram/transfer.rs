//! Tauri-edge Telegram bridge transfer and detach engine.
//!
//! Coordinates fail-closed prechecks, 409-safe `BridgeShutdown::wait_until_stopped`
//! drain barriers, `draining_bots` reservation under `G2`, strict
//! `G1 -> G2 -> P -> Inner` lock ordering, two-step 409-safe rollback on attach
//! or persistence failure, `ReaderConsumer::Room` preservation, live Sidebar
//! events, and token-needle redaction for best-effort chat/agent notifications.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "P01 contract/engine consumed in P02")
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use crate::config::sessions_persistence::persist_current_state_result;
use crate::config::settings::SettingsState;
use crate::network::OutboundNetwork;
use crate::pty::manager::PtyManager;
use crate::session::manager::SessionManager;
use crate::session::profile::CodingAgentKind;
use crate::session::session::{Session, SessionStatus};
use crate::telegram::bridge::ReaderDest;
use crate::telegram::manager::{
    BridgeShutdown, ReaderConsumer, TelegramBridgeManager, TelegramBridgeState,
};
use crate::telegram::transfer_contract::{
    format_agent_notice, format_chat_notice, AgentNoticeStatus, BridgeSummary, ChatNoticeStatus,
    ConfiguredBotSummary, DetachSpec, TransferNotifications, TransferOutcome, TransferSpec,
    TransferStatus, TELEGRAM_DETACH_ACTION, TELEGRAM_TRANSFER_ACTION,
};
use crate::telegram::types::{BridgeInfo, TelegramBotConfig};

const CHAT_NOTICE_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(test)]
pub(crate) type TestChatNoticeFn = Arc<
    dyn Fn(&str, i64, &str) -> futures::future::BoxFuture<'static, Result<(), String>>
        + Send
        + Sync,
>;

#[cfg(test)]
pub(crate) struct TestChatNoticeSender(pub(crate) TestChatNoticeFn);

#[cfg(test)]
pub(crate) struct TestPersistDir(pub(crate) std::path::PathBuf);

struct TransferAppStates {
    session_mgr: Arc<tokio::sync::RwLock<SessionManager>>,
    pty_mgr: Arc<Mutex<PtyManager>>,
    tg_mgr: TelegramBridgeState,
    settings: SettingsState,
    network: OutboundNetwork,
}

#[derive(Clone, Copy)]
struct TargetAttachMeta {
    reader_mode: bool,
    agent_kind: Option<CodingAgentKind>,
}

enum PostLockFailure {
    BeforeAttach(String),
    AfterAttachPersistFailed {
        persist_err: String,
        target_rb_shutdown: Option<BridgeShutdown>,
    },
}

/// RAII reservation guard keeping `bot_id` in `TelegramBridgeManager::draining_bots`
/// across drain barriers until explicitly released under `G2` or dropped.
struct BotDrainGuard {
    tg_mgr: TelegramBridgeState,
    bot_id: Option<String>,
}

impl BotDrainGuard {
    fn new(tg_mgr: TelegramBridgeState, bot_id: String) -> Self {
        Self {
            tg_mgr,
            bot_id: Some(bot_id),
        }
    }

    fn release_under_lock(&mut self, tg: &mut TelegramBridgeManager) {
        if let Some(bot_id) = self.bot_id.take() {
            tg.release_draining_bot(&bot_id);
        }
    }

    async fn release(&mut self) {
        if let Some(bot_id) = self.bot_id.take() {
            self.tg_mgr.lock().await.release_draining_bot(&bot_id);
        }
    }

    fn release_opt_under_lock(guard: &mut Option<Self>, tg: &mut TelegramBridgeManager) {
        if let Some(inner) = guard.as_mut() {
            inner.release_under_lock(tg);
        }
    }

    async fn release_opt(guard: &mut Option<Self>) {
        if let Some(inner) = guard.as_mut() {
            inner.release().await;
        }
    }
}

impl Drop for BotDrainGuard {
    fn drop(&mut self) {
        let Some(bot_id) = self.bot_id.take() else {
            return;
        };
        if let Ok(mut tg) = self.tg_mgr.try_lock() {
            tg.release_draining_bot(&bot_id);
            return;
        }
        let tg_mgr = Arc::clone(&self.tg_mgr);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut tg = tg_mgr.lock().await;
                tg.release_draining_bot(&bot_id);
            });
        }
    }
}

fn require_state<R, T>(app: &AppHandle<R>, label: &str) -> Result<T, String>
where
    R: tauri::Runtime,
    T: Clone + Send + Sync + 'static,
{
    app.try_state::<T>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| format!("{label} state is not initialized"))
}

fn acquire_states<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<TransferAppStates, String> {
    Ok(TransferAppStates {
        session_mgr: require_state(app, "Session manager")?,
        pty_mgr: require_state(app, "PTY manager")?,
        tg_mgr: require_state(app, "Telegram bridge")?,
        settings: require_state(app, "Settings")?,
        network: require_state(app, "Outbound network")?,
    })
}

/// Token-free summary of currently attached Telegram bridges.
pub(crate) async fn list_active_bridges<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Vec<BridgeSummary>, String> {
    let tg_state = app
        .try_state::<TelegramBridgeState>()
        .ok_or_else(|| "Telegram bridge state is not initialized".to_string())?;
    let tg = tg_state.lock().await;
    let mut bridges: Vec<BridgeSummary> = tg
        .list_bridges()
        .into_iter()
        .filter_map(|info| {
            Uuid::parse_str(&info.session_id)
                .ok()
                .map(|session_id| BridgeSummary {
                    session_id,
                    bot_id: info.bot_id,
                    bot_label: info.bot_label,
                })
        })
        .collect();
    bridges.sort_by(|a, b| {
        a.bot_id
            .cmp(&b.bot_id)
            .then(a.session_id.cmp(&b.session_id))
    });
    Ok(bridges)
}

/// Token-free summary of configured Telegram bots from `SettingsState`.
pub(crate) async fn configured_bots<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Vec<ConfiguredBotSummary>, String> {
    let settings = app
        .try_state::<SettingsState>()
        .ok_or_else(|| "Settings state is not initialized".to_string())?;
    let cfg = settings
        .current_read()
        .await
        .map_err(|error| error.to_string())?;
    Ok(cfg
        .telegram_bots
        .iter()
        .map(|bot| ConfiguredBotSummary {
            id: bot.id.clone(),
            label: bot.label.clone(),
        })
        .collect())
}

fn emit_bridge_detached<R: tauri::Runtime>(app: &AppHandle<R>, session_id: Uuid) {
    let _ = app.emit(
        "telegram_bridge_detached",
        serde_json::json!({ "sessionId": session_id.to_string() }),
    );
}

fn emit_bridge_error<R: tauri::Runtime>(app: &AppHandle<R>, session_id: Uuid, err_msg: &str) {
    let _ = app.emit(
        "telegram_bridge_error",
        serde_json::json!({
            "sessionId": session_id.to_string(),
            "error": err_msg,
        }),
    );
}

#[cfg(test)]
async fn persist_sessions_for_transfer<R: tauri::Runtime>(
    app: &AppHandle<R>,
    mgr: &SessionManager,
) -> Result<(), String> {
    if let Some(dir) = app.try_state::<TestPersistDir>() {
        return crate::config::sessions_persistence::persist_current_state_to_dir_result(
            mgr, &dir.0,
        )
        .await;
    }
    persist_current_state_result(mgr).await
}

#[cfg(not(test))]
async fn persist_sessions_for_transfer<R: tauri::Runtime>(
    _app: &AppHandle<R>,
    mgr: &SessionManager,
) -> Result<(), String> {
    persist_current_state_result(mgr).await
}

#[cfg(test)]
fn take_persist_seam(is_attach: bool, session_id: Uuid) -> Option<String> {
    let failed = if is_attach {
        super::attach_persistence_seam::take(session_id)
    } else {
        super::detach_persistence_seam::take(session_id)
    };
    failed.then(|| {
        if is_attach {
            "synthetic attach persistence failure".to_string()
        } else {
            "synthetic detach persistence failure".to_string()
        }
    })
}

#[cfg(not(test))]
fn take_persist_seam(_is_attach: bool, _session_id: Uuid) -> Option<String> {
    None
}

async fn persist_with_seam<R: tauri::Runtime>(
    app: &AppHandle<R>,
    mgr: &SessionManager,
    is_attach: bool,
    session_id: Uuid,
) -> Result<(), String> {
    if let Some(err) = take_persist_seam(is_attach, session_id) {
        return Err(err);
    }
    persist_sessions_for_transfer(app, mgr).await
}

async fn send_real_chat_notice(
    network: &OutboundNetwork,
    bot: &TelegramBotConfig,
    text: &str,
) -> Result<(), String> {
    let fut = crate::telegram::api::send_message(network, &bot.token, bot.chat_id, text);
    match tokio::time::timeout(CHAT_NOTICE_TIMEOUT, fut).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_elapsed) => Err("Telegram chat notice timed out after 10s".to_string()),
    }
}

#[cfg(test)]
async fn dispatch_chat_notice<R: tauri::Runtime>(
    app: &AppHandle<R>,
    network: &OutboundNetwork,
    bot: &TelegramBotConfig,
    text: &str,
) -> Result<(), String> {
    if let Some(sender) = app.try_state::<TestChatNoticeSender>() {
        let fut = (sender.0)(&bot.token, bot.chat_id, text);
        return match tokio::time::timeout(CHAT_NOTICE_TIMEOUT, fut).await {
            Ok(result) => result,
            Err(_elapsed) => Err("Telegram chat notice timed out after 10s".to_string()),
        };
    }
    send_real_chat_notice(network, bot, text).await
}

#[cfg(not(test))]
async fn dispatch_chat_notice<R: tauri::Runtime>(
    _app: &AppHandle<R>,
    network: &OutboundNetwork,
    bot: &TelegramBotConfig,
    text: &str,
) -> Result<(), String> {
    send_real_chat_notice(network, bot, text).await
}

async fn send_chat_notice_for_app<R: tauri::Runtime>(
    app: &AppHandle<R>,
    network: &OutboundNetwork,
    bot: &TelegramBotConfig,
    text: &str,
) -> ChatNoticeStatus {
    match dispatch_chat_notice(app, network, bot, text).await {
        Ok(()) => ChatNoticeStatus {
            sent: true,
            error: None,
        },
        Err(raw_err) => {
            let redacted = crate::telegram::redact::redact_with_needles(
                &raw_err,
                std::slice::from_ref(&bot.token),
            );
            log::warn!(
                "[telegram-transfer] Chat notice failed for bot {}: {redacted}",
                bot.id
            );
            ChatNoticeStatus {
                sent: false,
                error: Some(redacted),
            }
        }
    }
}

async fn send_agent_notice<R: tauri::Runtime>(
    app: &AppHandle<R>,
    notify_session_id: Option<Uuid>,
    text: &str,
) -> AgentNoticeStatus {
    let Some(session_id) = notify_session_id else {
        return AgentNoticeStatus {
            sent: false,
            skipped: true,
            error: None,
        };
    };
    match crate::pty::inject::inject_text_into_session(app, session_id, text).await {
        Ok(()) => AgentNoticeStatus {
            sent: true,
            skipped: false,
            error: None,
        },
        Err(err) => {
            log::warn!("[telegram-transfer] Agent notice failed for session {session_id}: {err}");
            AgentNoticeStatus {
                sent: false,
                skipped: false,
                error: Some(err),
            }
        }
    }
}

async fn ensure_session_awake(
    session_mgr: &tokio::sync::RwLock<SessionManager>,
    pty_mgr: &Mutex<PtyManager>,
    session_id: Uuid,
) -> Result<(), String> {
    {
        let mgr = session_mgr.read().await;
        let session = mgr
            .get_session(session_id)
            .await
            .ok_or_else(|| format!("Target session {session_id} not found"))?;
        if matches!(session.status, SessionStatus::Exited(_)) {
            return Err(format!("Target session {session_id} is not awake (exited)"));
        }
    }
    let has_pty = pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .has_session(session_id);
    if !has_pty {
        return Err(format!(
            "Target session {session_id} has no live PTY process"
        ));
    }
    Ok(())
}

async fn validate_target_reader(
    session_mgr: &tokio::sync::RwLock<SessionManager>,
    target_id: Uuid,
) -> Result<TargetAttachMeta, String> {
    let attach = super::resolve_telegram_attach_reader(session_mgr, target_id).await?;
    let reader = attach.reader?;
    Ok(TargetAttachMeta {
        reader_mode: reader.is_some(),
        agent_kind: attach.agent_kind,
    })
}

async fn check_target_ready(
    states: &TransferAppStates,
    target_id: Uuid,
) -> Result<TargetAttachMeta, String> {
    ensure_session_awake(&states.session_mgr, &states.pty_mgr, target_id).await?;
    validate_target_reader(&states.session_mgr, target_id).await
}

async fn precheck_transfer(
    states: &TransferAppStates,
    spec: &TransferSpec,
    bot: &TelegramBotConfig,
) -> Result<(), String> {
    if spec.source_session_id == Some(spec.target_session_id) {
        return Err("Source and target sessions must differ".to_string());
    }
    let _ = check_target_ready(states, spec.target_session_id).await?;

    let tg = states.tg_mgr.lock().await;
    if tg.has_bridge(spec.target_session_id) {
        return Err(format!(
            "Target session {} already has a Telegram bridge attached",
            spec.target_session_id
        ));
    }
    if let Some(src_id) = spec.source_session_id {
        let src_holds_bot = tg.get_bridge(src_id).is_some_and(|b| b.bot_id == bot.id);
        if !src_holds_bot {
            return Err(format!(
                "Source session {src_id} does not currently hold bot '{}'",
                bot.label
            ));
        }
        if tg.is_bot_draining(&bot.id) {
            return Err(format!(
                "Bot '{}' is currently transferring or detaching; retry shortly",
                bot.label
            ));
        }
    } else if tg.is_bot_busy(&bot.id) {
        return Err(format!(
            "Bot '{}' is already attached or draining; cannot assign as free bot",
            bot.label
        ));
    }
    Ok(())
}

async fn detach_source_and_drain(
    tg_mgr: &TelegramBridgeState,
    src_id: Uuid,
    bot_id: &str,
) -> Result<BotDrainGuard, String> {
    let (bridge_shutdown, reader_shutdown, drain_guard) = {
        let mut tg = tg_mgr.lock().await;
        let bridge_shutdown = tg
            .detach_and_reserve_bot(src_id, bot_id)
            .map_err(|err| err.to_string())?;
        let drain_guard = BotDrainGuard::new(Arc::clone(tg_mgr), bot_id.to_string());
        let reader_shutdown = tg.reader_demand_release(src_id, ReaderConsumer::Bot);
        (bridge_shutdown, reader_shutdown, drain_guard)
    };
    tokio::join!(bridge_shutdown.wait_until_stopped(), async {
        if let Some(rs) = reader_shutdown {
            let _ = rs.wait_until_stopped().await;
        }
    });
    Ok(drain_guard)
}

fn attach_bridge_under_lock<R: tauri::Runtime>(
    app: &AppHandle<R>,
    states: &TransferAppStates,
    tg: &mut TelegramBridgeManager,
    session_id: Uuid,
    bot: &TelegramBotConfig,
    meta: TargetAttachMeta,
) -> Result<BridgeInfo, crate::errors::AppError> {
    tg.attach(
        session_id,
        bot,
        Arc::clone(&states.pty_mgr),
        states.network.clone(),
        Arc::new(app.clone()),
        Arc::new(app.clone()),
        meta.reader_mode,
        meta.agent_kind,
    )
}

async fn attach_target_and_persist<R: tauri::Runtime>(
    app: &AppHandle<R>,
    states: &TransferAppStates,
    spec: &TransferSpec,
    bot: &TelegramBotConfig,
    meta: TargetAttachMeta,
    drain_guard: &mut Option<BotDrainGuard>,
) -> Result<BridgeInfo, PostLockFailure> {
    let mgr = states.session_mgr.read().await;
    let mut tg = states.tg_mgr.lock().await;

    if tg.has_bridge(spec.target_session_id) {
        return Err(PostLockFailure::BeforeAttach(format!(
            "Target session {} already has a Telegram bridge attached",
            spec.target_session_id
        )));
    }
    if tg.session_for_bot(&bot.id).is_some()
        || (drain_guard.is_none() && tg.is_bot_draining(&bot.id))
    {
        return Err(PostLockFailure::BeforeAttach(format!(
            "Bot '{}' became busy while transferring",
            bot.label
        )));
    }

    BotDrainGuard::release_opt_under_lock(drain_guard, &mut tg);

    let info =
        match attach_bridge_under_lock(app, states, &mut tg, spec.target_session_id, bot, meta) {
            Ok(info) => info,
            Err(attach_err) => {
                if spec.source_session_id.is_some() {
                    tg.reserve_draining_bot(&bot.id);
                    *drain_guard = Some(BotDrainGuard::new(
                        Arc::clone(&states.tg_mgr),
                        bot.id.clone(),
                    ));
                }
                return Err(PostLockFailure::BeforeAttach(attach_err.to_string()));
            }
        };

    if let Some(src_id) = spec.source_session_id {
        mgr.set_telegram_bot_id(src_id, None).await;
    }
    mgr.set_telegram_bot_id(spec.target_session_id, Some(bot.id.clone()))
        .await;

    match persist_with_seam(app, &mgr, true, spec.target_session_id).await {
        Ok(()) => Ok(info),
        Err(persist_err) => {
            let target_rb_shutdown = tg
                .detach_and_reserve_bot(spec.target_session_id, &bot.id)
                .ok();
            if target_rb_shutdown.is_some() {
                *drain_guard = Some(BotDrainGuard::new(
                    Arc::clone(&states.tg_mgr),
                    bot.id.clone(),
                ));
            }
            mgr.set_telegram_bot_id(spec.target_session_id, None).await;
            Err(PostLockFailure::AfterAttachPersistFailed {
                persist_err,
                target_rb_shutdown,
            })
        }
    }
}

fn evaluate_source_restorability(
    src_session: Option<&Session>,
    tg: &TelegramBridgeManager,
    src_id: Uuid,
    bot_id: &str,
    src_has_pty: bool,
) -> Result<TargetAttachMeta, String> {
    if !src_has_pty {
        return Err("source session PTY is no longer live".to_string());
    }
    let Some(session) = src_session else {
        return Err("source session no longer exists".to_string());
    };
    if matches!(session.status, SessionStatus::Exited(_)) {
        return Err("source session has exited".to_string());
    }
    let reader = super::derive_reader(
        &session.shell,
        &session.shell_args,
        session
            .effective_shell_args
            .as_deref()
            .unwrap_or(&session.shell_args),
        &session.working_directory,
        session.backend_kind,
        session.agent_kind,
        session.resolved_claude_projects_dir.clone(),
        session.effective_codex_home.as_deref(),
    )?;
    if tg.has_bridge(src_id) {
        return Err("source session already has another bridge attached".to_string());
    }
    if tg.session_for_bot(bot_id).is_some() {
        return Err("bot was assigned to another session".to_string());
    }
    Ok(TargetAttachMeta {
        reader_mode: reader.is_some(),
        agent_kind: session.agent_kind,
    })
}

async fn raise_bot_reader_demand<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    bot: &TelegramBotConfig,
) {
    super::raise_reader_demand(
        app,
        session_id,
        ReaderConsumer::Bot,
        Some(ReaderDest {
            token: bot.token.clone(),
            chat_id: bot.chat_id,
        }),
    )
    .await;
}

struct NoticeRequest<'a> {
    status: TransferStatus,
    from_label: Option<&'a str>,
    to_label: Option<&'a str>,
    root_revoked: bool,
    notify_session_id: Option<Uuid>,
    note: Option<&'a str>,
}

async fn deliver_notices<R: tauri::Runtime>(
    app: &AppHandle<R>,
    network: &OutboundNetwork,
    bot: &TelegramBotConfig,
    req: NoticeRequest<'_>,
) -> TransferNotifications {
    let chat_text = format_chat_notice(
        req.status,
        &bot.label,
        req.from_label,
        req.to_label,
        req.root_revoked,
        req.note,
    );
    let telegram_chat = send_chat_notice_for_app(app, network, bot, &chat_text).await;
    let agent_notice = if req.notify_session_id.is_some() {
        let agent_text =
            format_agent_notice(req.status, &bot.label, &bot.id, req.from_label, req.note);
        send_agent_notice(app, req.notify_session_id, &agent_text).await
    } else {
        AgentNoticeStatus {
            sent: false,
            skipped: true,
            error: None,
        }
    };
    TransferNotifications {
        telegram_chat,
        agent_notice,
    }
}

async fn cleanup_irrecoverable_source<R: tauri::Runtime>(
    app: &AppHandle<R>,
    mgr: &SessionManager,
    src_id: Uuid,
    bot_id: &str,
    persist_already_failed: bool,
) -> Option<String> {
    let still_recorded = mgr
        .get_session(src_id)
        .await
        .and_then(|s| s.telegram_bot_id)
        .as_deref()
        == Some(bot_id);
    if !still_recorded {
        return None;
    }
    mgr.set_telegram_bot_id(src_id, None).await;
    if persist_already_failed {
        return None;
    }
    persist_sessions_for_transfer(app, mgr).await.err()
}

/// Shared rollback helper used after `src_id` has drained. Restores `src_id`
/// under `G1 -> G2` when possible (re-raising Bot reader demand post-lock), or
/// cleans up split-brain session and persisted state when irrecoverable.
async fn rollback_source_after_drain<R: tauri::Runtime>(
    app: &AppHandle<R>,
    states: &TransferAppStates,
    src_id: Uuid,
    bot: &TelegramBotConfig,
    drain_guard: &mut Option<BotDrainGuard>,
    primary_err: &str,
    persist_already_failed: bool,
) -> String {
    let src_has_pty = states
        .pty_mgr
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .has_session(src_id);

    let (restored_meta, irrecoverable_reason, secondary_persist_err) = {
        let mgr = states.session_mgr.read().await;
        let mut tg = states.tg_mgr.lock().await;
        let src_session = mgr.get_session(src_id).await;

        let attempt =
            evaluate_source_restorability(src_session.as_ref(), &tg, src_id, &bot.id, src_has_pty)
                .and_then(|meta| {
                    BotDrainGuard::release_opt_under_lock(drain_guard, &mut tg);
                    attach_bridge_under_lock(app, states, &mut tg, src_id, bot, meta)
                        .map(|_| meta)
                        .map_err(|attach_err| format!("re-attach failed: {attach_err}"))
                });

        match attempt {
            Ok(meta) => {
                mgr.set_telegram_bot_id(src_id, Some(bot.id.clone())).await;
                (Some(meta), None, None)
            }
            Err(reason) => {
                BotDrainGuard::release_opt_under_lock(drain_guard, &mut tg);
                drop(tg);
                let secondary = cleanup_irrecoverable_source(
                    app,
                    &mgr,
                    src_id,
                    &bot.id,
                    persist_already_failed,
                )
                .await;
                (None, Some(reason), secondary)
            }
        }
    };

    if let Some(meta) = restored_meta {
        if meta.reader_mode {
            raise_bot_reader_demand(app, src_id, bot).await;
        }
        let err_msg = format!(
            "Telegram operation failed ({primary_err}); rolled back and restored bridge on \
             source session {src_id}"
        );
        log::error!("{err_msg}");
        emit_bridge_error(app, src_id, &err_msg);
        return err_msg;
    }

    let reason = irrecoverable_reason.unwrap_or_else(|| "unknown reason".to_string());
    let mut err_msg = format!(
        "Telegram operation failed ({primary_err}); source session {src_id} could not be \
         restored ({reason}) and was detached"
    );
    if let Some(persist_err) = secondary_persist_err {
        err_msg.push_str(&format!("; cleanup persist also failed: {persist_err}"));
    }
    log::error!("{err_msg}");
    emit_bridge_detached(app, src_id);
    emit_bridge_error(app, src_id, &err_msg);
    err_msg
}

async fn handle_post_lock_failure<R: tauri::Runtime>(
    app: &AppHandle<R>,
    states: &TransferAppStates,
    spec: &TransferSpec,
    bot: &TelegramBotConfig,
    drain_guard: &mut Option<BotDrainGuard>,
    failure: PostLockFailure,
) -> String {
    match failure {
        PostLockFailure::BeforeAttach(err) => match spec.source_session_id {
            Some(src_id) => {
                rollback_source_after_drain(app, states, src_id, bot, drain_guard, &err, false)
                    .await
            }
            None => {
                BotDrainGuard::release_opt(drain_guard).await;
                err
            }
        },
        PostLockFailure::AfterAttachPersistFailed {
            persist_err,
            target_rb_shutdown,
        } => {
            if let Some(sh) = target_rb_shutdown {
                let _ = sh.wait_until_stopped().await;
            }
            if let Some(src_id) = spec.source_session_id {
                return rollback_source_after_drain(
                    app,
                    states,
                    src_id,
                    bot,
                    drain_guard,
                    &persist_err,
                    true,
                )
                .await;
            }
            BotDrainGuard::release_opt(drain_guard).await;
            let err_msg = format!(
                "Telegram bridge attached to {} but sessions.json could not be persisted; \
                 rolled back: {persist_err}",
                spec.target_session_id
            );
            log::error!("{err_msg}");
            emit_bridge_error(app, spec.target_session_id, &err_msg);
            err_msg
        }
    }
}

/// Transfer a live Telegram bridge from `spec.source_session_id` to
/// `spec.target_session_id`, or assign a free bot when `source_session_id` is
/// `None`.
pub(crate) async fn execute_transfer<R: tauri::Runtime>(
    app: &AppHandle<R>,
    spec: TransferSpec,
) -> Result<TransferOutcome, String> {
    let states = acquire_states(app)?;
    let bot = super::configured_telegram_attach_bot(&states.settings, &spec.bot_id).await?;
    precheck_transfer(&states, &spec, &bot).await?;

    let mut drain_guard = match spec.source_session_id {
        Some(src_id) => Some(detach_source_and_drain(&states.tg_mgr, src_id, &bot.id).await?),
        None => None,
    };

    let target_meta = match check_target_ready(&states, spec.target_session_id).await {
        Ok(meta) => meta,
        Err(err) => {
            let failure = PostLockFailure::BeforeAttach(err);
            return Err(handle_post_lock_failure(
                app,
                &states,
                &spec,
                &bot,
                &mut drain_guard,
                failure,
            )
            .await);
        }
    };

    let info =
        match attach_target_and_persist(app, &states, &spec, &bot, target_meta, &mut drain_guard)
            .await
        {
            Ok(info) => info,
            Err(failure) => {
                return Err(handle_post_lock_failure(
                    app,
                    &states,
                    &spec,
                    &bot,
                    &mut drain_guard,
                    failure,
                )
                .await);
            }
        };

    if target_meta.reader_mode {
        raise_bot_reader_demand(app, spec.target_session_id, &bot).await;
    }
    if let Some(src_id) = spec.source_session_id {
        emit_bridge_detached(app, src_id);
    }
    let _ = app.emit("telegram_bridge_attached", info);

    let status = if spec.source_session_id.is_some() {
        TransferStatus::Transferred
    } else {
        TransferStatus::Assigned
    };
    let notifications = deliver_notices(
        app,
        &states.network,
        &bot,
        NoticeRequest {
            status,
            from_label: spec.source_label.as_deref(),
            to_label: Some(&spec.target_label),
            root_revoked: false,
            notify_session_id: spec.notify_session_id,
            note: spec.note.as_deref(),
        },
    )
    .await;

    Ok(TransferOutcome {
        action: TELEGRAM_TRANSFER_ACTION.to_string(),
        status,
        bot_id: bot.id,
        bot_label: bot.label,
        from: spec.source_label,
        from_session_id: spec.source_session_id.map(|id| id.to_string()),
        to: Some(spec.target_label),
        to_session_id: Some(spec.target_session_id.to_string()),
        notifications,
    })
}

/// Detach or root-revoke a live Telegram bridge with 409-safe drain and
/// persistence rollback.
pub(crate) async fn execute_detach<R: tauri::Runtime>(
    app: &AppHandle<R>,
    spec: DetachSpec,
) -> Result<TransferOutcome, String> {
    let states = acquire_states(app)?;
    let bot = super::configured_telegram_attach_bot(&states.settings, &spec.bot_id).await?;
    let mut drain_guard =
        Some(detach_source_and_drain(&states.tg_mgr, spec.source_session_id, &bot.id).await?);

    let persist_result = {
        let mgr = states.session_mgr.read().await;
        mgr.set_telegram_bot_id(spec.source_session_id, None).await;
        persist_with_seam(app, &mgr, false, spec.source_session_id).await
    };

    if let Err(persist_err) = persist_result {
        return Err(rollback_source_after_drain(
            app,
            &states,
            spec.source_session_id,
            &bot,
            &mut drain_guard,
            &persist_err,
            true,
        )
        .await);
    }

    BotDrainGuard::release_opt(&mut drain_guard).await;
    emit_bridge_detached(app, spec.source_session_id);

    let root_revoked = spec.actor_is_root && spec.notify_session_id.is_some();
    let notifications = deliver_notices(
        app,
        &states.network,
        &bot,
        NoticeRequest {
            status: TransferStatus::Detached,
            from_label: Some(&spec.source_label),
            to_label: None,
            root_revoked,
            notify_session_id: spec.notify_session_id,
            note: spec.note.as_deref(),
        },
    )
    .await;

    Ok(TransferOutcome {
        action: TELEGRAM_DETACH_ACTION.to_string(),
        status: TransferStatus::Detached,
        bot_id: bot.id,
        bot_label: bot.label,
        from: Some(spec.source_label),
        from_session_id: Some(spec.source_session_id.to_string()),
        to: None,
        to_session_id: None,
        notifications,
    })
}

#[cfg(test)]
mod tests;
