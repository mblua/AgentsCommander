//! Telegram poll loop: fetches bot updates, skips old ones, delivers new
//! ones and tracks network errors for logging and retry. It defines the runtime port.

use crate::config::settings::TelegramNetworkPollErrorLogging;
use crate::network::NetworkBackoff;
use crate::network::OutboundNetwork;
use crate::pty::manager::PtyManager;
use crate::telegram::api;
use crate::telegram::output::{BridgeLogger, TelegramErrKind, TelegramEvents};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(crate) trait TelegramRuntime: Send + Sync {
    fn poll_error_policy<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = TelegramNetworkPollErrorLogging> + Send + 'a>>;
    fn voice_settings<'a>(&'a self) -> Pin<Box<dyn Future<Output = (String, String)> + Send + 'a>>;
    fn inject_text<'a>(
        &'a self,
        id: Uuid,
        text: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
    fn note_user_message<'a>(&'a self, id: Uuid) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn set_last_prompt<'a>(
        &'a self,
        session_id_str: &'a str,
        prompt: &'a str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn transcribe_audio<'a>(
        &'a self,
        network: &'a OutboundNetwork,
        audio: &'a [u8],
        key: &'a str,
        model: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PollNetworkLogAction {
    Failure {
        level: log::Level,
        suppressed_since_last_emit: u32,
        sustained: bool,
    },
    Suppressed {
        level: log::Level,
    },
    Recovery {
        level: log::Level,
        outage_seconds: u64,
        suppressed_total: u32,
        sustained: bool,
    },
    None,
}

pub(crate) struct PollNetworkErrorState {
    first_failure_at: Option<Instant>,
    last_emit_at: Option<Instant>,
    suppressed_since_last_emit: u32,
    suppressed_total: u32,
    emitted_any_failure: bool,
    emitted_sustained: bool,
}

impl PollNetworkErrorState {
    pub(crate) fn new() -> Self {
        Self {
            first_failure_at: None,
            last_emit_at: None,
            suppressed_since_last_emit: 0,
            suppressed_total: 0,
            emitted_any_failure: false,
            emitted_sustained: false,
        }
    }

    pub(crate) fn record_network_failure(
        &mut self,
        policy: &TelegramNetworkPollErrorLogging,
    ) -> PollNetworkLogAction {
        let now = Instant::now();

        let Some(first) = self.first_failure_at else {
            self.first_failure_at = Some(now);
            self.last_emit_at = Some(now);
            self.emitted_any_failure = true;

            let sustained = policy.sustained_after_seconds == 0;
            if sustained {
                self.emitted_sustained = true;
            }

            return PollNetworkLogAction::Failure {
                level: if sustained {
                    policy.sustained_level.as_log_level()
                } else {
                    policy.first_failure_level.as_log_level()
                },
                suppressed_since_last_emit: 0,
                sustained,
            };
        };

        let sustained = now.saturating_duration_since(first)
            >= Duration::from_secs(policy.sustained_after_seconds);
        let repeat_ready = self.last_emit_at.is_none_or(|last| {
            now.saturating_duration_since(last)
                >= Duration::from_secs(policy.sustained_repeat_seconds)
        });

        if sustained && repeat_ready {
            let suppressed = self.suppressed_since_last_emit;
            self.suppressed_since_last_emit = 0;
            self.last_emit_at = Some(now);
            self.emitted_any_failure = true;
            self.emitted_sustained = true;
            PollNetworkLogAction::Failure {
                level: policy.sustained_level.as_log_level(),
                suppressed_since_last_emit: suppressed,
                sustained: true,
            }
        } else {
            self.suppressed_since_last_emit = self.suppressed_since_last_emit.saturating_add(1);
            self.suppressed_total = self.suppressed_total.saturating_add(1);
            PollNetworkLogAction::Suppressed {
                level: policy.transient_repeat_level.as_log_level(),
            }
        }
    }

    pub(crate) fn record_success(
        &mut self,
        policy: &TelegramNetworkPollErrorLogging,
    ) -> PollNetworkLogAction {
        let Some(first) = self.first_failure_at else {
            return PollNetworkLogAction::None;
        };

        let outage_seconds = Instant::now().saturating_duration_since(first).as_secs();
        let should_log_recovery = self.emitted_any_failure;
        let suppressed_total = self.suppressed_total;
        let sustained = self.emitted_sustained;
        *self = Self::new();

        if should_log_recovery {
            PollNetworkLogAction::Recovery {
                level: policy.recovery_level.as_log_level(),
                outage_seconds,
                suppressed_total,
                sustained,
            }
        } else {
            PollNetworkLogAction::None
        }
    }

    pub(crate) fn reset_without_recovery(&mut self) {
        *self = Self::new();
    }
}

// ── Poll task (Telegram -> PTY) ──────────────────────────────

#[allow(
    clippy::too_many_arguments,
    reason = "poll task owns token, chat, session ids, network and both ports"
)]
pub(crate) async fn poll_task(
    token: String,
    chat_id: i64,
    session_id: Uuid,
    session_id_str: String,
    _pty_mgr: Arc<Mutex<PtyManager>>,
    network: OutboundNetwork,
    cancel: CancellationToken,
    event_port: Arc<dyn TelegramEvents>,
    runtime: Arc<dyn TelegramRuntime>,
) {
    let mut logger = BridgeLogger::new(&session_id_str);
    let mut offset: i64 = 0;
    let network_error_policy: TelegramNetworkPollErrorLogging = runtime.poll_error_policy().await;
    let mut network_error_state = PollNetworkErrorState::new();
    let mut poll_backoff = new_poll_backoff(&session_id_str);

    let session = PollSession {
        runtime: runtime.as_ref(),
        event_port: event_port.as_ref(),
        session_id,
        session_id_str: &session_id_str,
        network: &network,
        token: &token,
        chat_id,
        cancel: &cancel,
    };
    if !skip_old_messages(
        &session,
        &mut offset,
        &mut poll_backoff,
        &mut logger,
        &network_error_policy,
        &mut network_error_state,
    )
    .await
    {
        return;
    }

    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            result = api::get_updates(&network, &token, offset, 5) => {
                match result {
                    Ok(updates) => {
                        poll_backoff.reset();
                        log_poll_recovery(
                            network_error_state.record_success(&network_error_policy),
                            &mut logger,
                            &session_id_str,
                        );
                        deliver_updates(&session, updates, &mut offset, &mut logger).await;
                    }
                    Err(e) => {
                        let msg = crate::telegram::redact::redact(&e.to_string());
                        let kind = TelegramErrKind::classify(&msg);
                        let pid = std::process::id();
                        let token_prefix = token.split(':').next().unwrap_or("?");

                        if !matches!(kind, TelegramErrKind::Network) {
                            network_error_state.reset_without_recovery();
                            logger.log("POLL_ERR", &session_id_str, &msg);
                            log::error!(
                                "[bridge] Telegram poll error kind={} session_id={} pid={} \
                                bot_id={} err={}",
                                kind.as_str(),
                                session_id_str,
                                pid,
                                token_prefix,
                                msg
                            );
                            if !sleep_backoff_or_cancel(
                                &cancel,
                                &mut poll_backoff,
                                &mut logger,
                                &session_id_str,
                            )
                            .await
                            {
                                break;
                            }
                            continue;
                        }

                        log_poll_network_failure(
                            network_error_state.record_network_failure(&network_error_policy),
                            &mut logger,
                            &session_id_str,
                            kind,
                            &msg,
                            pid,
                            token_prefix,
                        );
                        if !sleep_backoff_or_cancel(
                            &cancel,
                            &mut poll_backoff,
                            &mut logger,
                            &session_id_str,
                        )
                        .await
                        {
                            break;
                        }
                    }
                }
            }
        }
    }
}

struct PollSession<'a> {
    runtime: &'a dyn TelegramRuntime,
    event_port: &'a dyn TelegramEvents,
    session_id: Uuid,
    session_id_str: &'a str,
    network: &'a OutboundNetwork,
    token: &'a str,
    chat_id: i64,
    cancel: &'a CancellationToken,
}

async fn skip_old_messages(
    session: &PollSession<'_>,
    offset: &mut i64,
    poll_backoff: &mut NetworkBackoff,
    logger: &mut BridgeLogger,
    network_error_policy: &TelegramNetworkPollErrorLogging,
    network_error_state: &mut PollNetworkErrorState,
) -> bool {
    match api::get_updates(session.network, session.token, 0, 0).await {
        Ok(updates) => {
            poll_backoff.reset();
            if let Some(last) = updates.last() {
                *offset = last.update_id + 1;
                logger.log(
                    "POLL_INIT",
                    session.session_id_str,
                    &format!("skipped {} old messages, offset={}", updates.len(), *offset),
                );
            }
        }
        Err(e) => {
            let msg = crate::telegram::redact::redact(&e.to_string());
            let kind = TelegramErrKind::classify(&msg);

            if matches!(kind, TelegramErrKind::Network) {
                match network_error_state.record_network_failure(network_error_policy) {
                    PollNetworkLogAction::Failure {
                        level,
                        suppressed_since_last_emit,
                        sustained,
                    } => {
                        logger.log("POLL_ERR", session.session_id_str, &msg);
                        let suffix = if suppressed_since_last_emit == 0 {
                            String::new()
                        } else {
                            format!(" suppressed_repeats={suppressed_since_last_emit}")
                        };
                        log::log!(
                            level,
                            "[bridge] Initial getUpdates network error kind={} session_id={} \
                            sustained={} err={}{}",
                            kind.as_str(),
                            session.session_id_str,
                            sustained,
                            msg,
                            suffix
                        );
                    }
                    PollNetworkLogAction::Suppressed { level } => {
                        logger.log(
                            "POLL_ERR_SUPPRESSED",
                            session.session_id_str,
                            &format!("kind={} phase=initial", kind.as_str()),
                        );
                        log::log!(
                            level,
                            "[bridge] Initial getUpdates network error suppressed kind={} \
                            session_id={}",
                            kind.as_str(),
                            session.session_id_str
                        );
                    }
                    PollNetworkLogAction::Recovery { .. } | PollNetworkLogAction::None => {
                        unreachable!("record_network_failure only returns Failure or Suppressed")
                    }
                }
            } else {
                logger.log("POLL_ERR", session.session_id_str, &msg);
                log::error!(
                    "[bridge] Initial getUpdates failed kind={} session_id={} err={}",
                    kind.as_str(),
                    session.session_id_str,
                    msg
                );
            }
            if !sleep_backoff_or_cancel(
                session.cancel,
                poll_backoff,
                logger,
                session.session_id_str,
            )
            .await
            {
                return false;
            }
        }
    }
    true
}

fn log_poll_recovery(
    action: PollNetworkLogAction,
    logger: &mut BridgeLogger,
    session_id_str: &str,
) {
    match action {
        PollNetworkLogAction::Recovery {
            level,
            outage_seconds,
            suppressed_total,
            sustained,
        } => {
            logger.log(
                "POLL_RECOVERY",
                session_id_str,
                &format!(
                    "outage_seconds={outage_seconds} \
                     suppressed_total={suppressed_total} sustained={sustained}"
                ),
            );
            log::log!(
                level,
                "[bridge] Telegram poll recovered session_id={session_id_str} \
                outage_seconds={outage_seconds} suppressed_total={suppressed_total} \
                sustained={sustained}"
            );
        }
        PollNetworkLogAction::None => {}
        PollNetworkLogAction::Failure { .. } | PollNetworkLogAction::Suppressed { .. } => {
            unreachable!("record_success only returns Recovery or None")
        }
    }
}

fn log_poll_network_failure(
    action: PollNetworkLogAction,
    logger: &mut BridgeLogger,
    session_id_str: &str,
    kind: TelegramErrKind,
    msg: &str,
    pid: u32,
    token_prefix: &str,
) {
    match action {
        PollNetworkLogAction::Failure {
            level,
            suppressed_since_last_emit,
            sustained,
        } => {
            logger.log("POLL_ERR", session_id_str, msg);
            let suffix = if suppressed_since_last_emit == 0 {
                String::new()
            } else {
                format!(" suppressed_repeats={suppressed_since_last_emit}")
            };
            log::log!(
                level,
                "[bridge] Telegram poll network error kind={} session_id={} \
                pid={} bot_id={} sustained={} err={}{}",
                kind.as_str(),
                session_id_str,
                pid,
                token_prefix,
                sustained,
                msg,
                suffix
            );
        }
        PollNetworkLogAction::Suppressed { level } => {
            logger.log(
                "POLL_ERR_SUPPRESSED",
                session_id_str,
                &format!("kind={} phase=poll", kind.as_str()),
            );
            log::log!(
                level,
                "[bridge] Telegram poll network error suppressed kind={} \
                session_id={}",
                kind.as_str(),
                session_id_str
            );
        }
        PollNetworkLogAction::Recovery { .. } | PollNetworkLogAction::None => {
            unreachable!(
                "record_network_failure only returns Failure or \
            Suppressed"
            )
        }
    }
}

async fn deliver_updates(
    session: &PollSession<'_>,
    updates: Vec<api::TelegramUpdate>,
    offset: &mut i64,
    logger: &mut BridgeLogger,
) {
    for update in updates {
        *offset = update.update_id + 1;

        if update.chat_id != session.chat_id {
            logger.log(
                "POLL_SKIP",
                session.session_id_str,
                &format!("wrong chat_id={}", update.chat_id),
            );
            continue;
        }

        let inject_text = match update.content {
            api::TelegramContent::Text(text) => {
                logger.log(
                    "RECV_TG",
                    session.session_id_str,
                    &format!("from={} text={}", update.from_name, text),
                );
                text
            }
            api::TelegramContent::Voice { file_id } => {
                match transcribe_voice_update(
                    session.runtime,
                    session.network,
                    session.token,
                    session.chat_id,
                    session.session_id_str,
                    logger,
                    &update.from_name,
                    &file_id,
                )
                .await
                {
                    Some(text) => text,
                    None => continue,
                }
            }
        };

        deliver_text(
            session.runtime,
            session.event_port,
            session.session_id,
            session.session_id_str,
            &inject_text,
            &update.from_name,
            logger,
        )
        .await;
    }
}

async fn sleep_backoff_or_cancel(
    cancel: &CancellationToken,
    backoff: &mut NetworkBackoff,
    logger: &mut BridgeLogger,
    session_id: &str,
) -> bool {
    let delay = backoff.next_delay();
    let sleep_ms = delay.as_millis();
    logger.log("POLL_BACKOFF", session_id, &format!("sleep_ms={sleep_ms}"));
    log::debug!("[bridge] POLL_BACKOFF session_id={session_id} sleep_ms={sleep_ms}");
    tokio::select! {
        () = cancel.cancelled() => false,
        () = tokio::time::sleep(delay) => true,
    }
}

pub(crate) fn new_poll_backoff(session_id: &str) -> NetworkBackoff {
    NetworkBackoff::new(
        Duration::from_secs(3),
        Duration::from_secs(60),
        NetworkBackoff::salt_from_str(session_id),
    )
}

async fn deliver_text(
    runtime: &dyn TelegramRuntime,
    event_port: &dyn TelegramEvents,
    session_id: Uuid,
    session_id_str: &str,
    text: &str,
    from: &str,
    logger: &mut BridgeLogger,
) {
    if let Err(error) = crate::pty::inject::validate_pty_input_text(text) {
        logger.log("PTY_REJECT", session_id_str, &error.to_string());
        log::warn!("Telegram input rejected before PTY write: {error}");
        return;
    }

    if let Err(e) = runtime.inject_text(session_id, text).await {
        logger.log("PTY_ERR", session_id_str, &e.clone());
        log::error!("Failed to write Telegram input to PTY: {e}");
    }

    // Text and transcribed voice both reset the real-user badge clock.
    runtime.note_user_message(session_id).await;
    event_port.incoming(session_id_str, text, from);
    let tg_prompt = format!("[TG] {text}");
    runtime.set_last_prompt(session_id_str, &tg_prompt).await;
    event_port.last_prompt(session_id_str, &tg_prompt);
}

/// Transcribes one inbound Telegram voice message. Returns `None` when the
/// update must be skipped (no API key, download or transcription failure).
#[allow(
    clippy::too_many_arguments,
    reason = "voice transcription needs runtime, network, chat, logger and file id"
)]
async fn transcribe_voice_update(
    runtime: &dyn TelegramRuntime,
    network: &OutboundNetwork,
    token: &str,
    chat_id: i64,
    session_id_str: &str,
    logger: &mut BridgeLogger,
    from_name: &str,
    file_id: &str,
) -> Option<String> {
    logger.log(
        "RECV_TG_VOICE",
        session_id_str,
        &format!("from={from_name} file_id={file_id}"),
    );

    let (api_key, model_raw) = runtime.voice_settings().await;

    let model = if model_raw.is_empty() {
        "gemini-2.5-flash".to_string()
    } else {
        model_raw
    };

    if api_key.is_empty() {
        log::warn!("[bridge] Voice message received but no Gemini API key configured");
        let _ = api::send_message(
            network,
            token,
            chat_id,
            "Cannot transcribe voice: Gemini API key not configured",
        )
        .await;
        return None;
    }

    let file_path = match api::get_file(network, token, file_id).await {
        Ok(fp) => fp,
        Err(e) => {
            logger.log(
                "VOICE_ERR",
                session_id_str,
                &format!("get_file failed: {e}"),
            );
            let _ = api::send_message(
                network,
                token,
                chat_id,
                &format!("Failed to get voice file: {e}"),
            )
            .await;
            return None;
        }
    };

    let audio_bytes = match api::download_file(network, token, &file_path).await {
        Ok(bytes) => bytes,
        Err(e) => {
            logger.log(
                "VOICE_ERR",
                session_id_str,
                &format!("download failed: {e}"),
            );
            let _ = api::send_message(
                network,
                token,
                chat_id,
                &format!("Failed to download voice: {e}"),
            )
            .await;
            return None;
        }
    };

    match runtime
        .transcribe_audio(network, &audio_bytes, &api_key, &model)
        .await
    {
        Ok(text) => {
            logger.log(
                "VOICE_OK",
                session_id_str,
                &format!("transcribed {} chars", text.len()),
            );
            let _ =
                api::send_message(network, token, chat_id, &format!("Transcribed: {text}")).await;
            Some(text)
        }
        Err(e) => {
            logger.log(
                "VOICE_ERR",
                session_id_str,
                &format!("transcription failed: {e}"),
            );
            let _ = api::send_message(
                network,
                token,
                chat_id,
                &format!("Transcription failed: {e}"),
            )
            .await;
            None
        }
    }
}

#[cfg(test)]
mod tests;
