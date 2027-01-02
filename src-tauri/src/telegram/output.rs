//! Telegram output events and error kinds reported to the app.
//! It does not poll for updates.

use std::future::Future;
use std::pin::Pin;

use tokio::time::Duration;

use crate::config::instance_artifacts::{
    TELEGRAM_BRIDGE_LOG_FILE_NAME, TELEGRAM_DIAG_RAW_LOG_FILE_NAME,
    TELEGRAM_DIAG_SENT_LOG_FILE_NAME,
};
use crate::filesystem::telegram_logs::{
    ensure_telegram_log_directory, flush_telegram_log, open_telegram_bridge_log,
    open_telegram_diagnostic_log, telegram_log_metadata, write_telegram_log, TelegramLogFile,
};
use crate::network::OutboundNetwork;
use crate::telegram::api;

const MAX_TELEGRAM_CHUNK_UNITS: usize = 4000;

pub(crate) trait TelegramEvents: Send + Sync {
    fn bridge_error(&self, session_id: &str, error: &str, kind: Option<&str>);
    fn incoming(&self, _session_id: &str, _text: &str, _from: &str) {}
    fn last_prompt(&self, _session_id: &str, _text: &str) {}
    fn outbound_prefix<'a>(
        &'a self,
        _session_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
        Box::pin(async { None })
    }
}

fn report_send_error(
    event_port: &dyn TelegramEvents,
    session_id: &str,
    msg: &str,
    kind: TelegramErrKind,
) {
    event_port.bridge_error(session_id, msg, Some(kind.as_str()));
}

// ── Error classification + throttling ───────────────────────

/// Coarse classification of Telegram API failure modes. Used to tag log
/// lines so an operator can grep by kind and to drive the throttle below
/// (`Network` errors burst; the rare kinds emit unthrottled).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TelegramErrKind {
    Network,
    Unauthorized,
    Conflict,
    RateLimited,
    Other,
}

impl TelegramErrKind {
    /// Substring-match classification against `AppError::Telegram` strings
    /// (already redacted by api.rs §1.3 — token shape never affects
    /// classification). Order matters: precise API-side errors must be
    /// tested before the generic transport-error catchall.
    pub(crate) fn classify(msg: &str) -> Self {
        let lc = msg.to_lowercase();
        if lc.contains("unauthorized") {
            Self::Unauthorized
        } else if lc.contains("conflict") {
            Self::Conflict
        } else if lc.contains("too many requests") || lc.contains("429") {
            Self::RateLimited
        } else if lc.contains("error sending request") || lc.contains("timed out") {
            Self::Network
        } else {
            Self::Other
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Unauthorized => "unauthorized",
            Self::Conflict => "conflict",
            Self::RateLimited => "rate_limited",
            Self::Other => "other",
        }
    }
}

// ── File logger ──────────────────────────────────────────────

fn log_dir() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Some(dir) = tests::isolated_log_dir() {
        return Some(dir);
    }
    crate::config::config_dir()
}

pub(crate) struct BridgeLogger {
    file: Option<TelegramLogFile>,
}

impl BridgeLogger {
    pub(crate) fn new(session_id: &str) -> Self {
        let file = log_dir().and_then(|dir| {
            ensure_telegram_log_directory(&dir).ok()?;
            let path = dir.join(TELEGRAM_BRIDGE_LOG_FILE_NAME);
            open_telegram_bridge_log(&path).ok()
        });

        if let Some(ref f) = file {
            let path = telegram_log_metadata(f).ok();
            log::info!(
                "Bridge logger active for session {} ({} bytes)",
                session_id,
                path.map_or(0, |m| m.len())
            );
        }

        Self { file }
    }

    pub(crate) fn log(&mut self, direction: &str, session_id: &str, text: &str) {
        if let Some(ref mut f) = self.file {
            let now = chrono::Utc::now().format("%H:%M:%S%.3f");
            // telegram-bridge.log is outside
            // env_logger's sink scrub. Redact BEFORE truncating so the 500-
            // byte cut cannot land inside a token tail and leak a partial
            // secret (the redactor's 10-char floor would refuse to match
            // the post-truncate stub). Redaction only shrinks the string
            // (replaces secrets with `***`), so truncate-after-redact never
            // grows past 500 bytes.
            let text_redacted = crate::telegram::redact::redact(text);
            let preview = if text_redacted.len() > 500 {
                let mut end = 500;
                while !text_redacted.is_char_boundary(end) {
                    end -= 1;
                }
                format!(
                    "{}...[{}b total]",
                    &text_redacted[..end],
                    text_redacted.len()
                )
            } else {
                text_redacted
            };
            let _ = write_telegram_log(
                f,
                format_args!("[{now}] {direction} sid={session_id} | {preview}\n"),
            );
            let _ = flush_telegram_log(f);
        }
    }
}

// ── Diagnostic logger (full capture, no truncation) ─────────

pub(crate) struct DiagLogger {
    raw_file: Option<TelegramLogFile>,
    sent_file: Option<TelegramLogFile>,
}

impl DiagLogger {
    pub(crate) fn new() -> Self {
        let dir = log_dir();

        let open = |name: &str| -> Option<TelegramLogFile> {
            let dir = dir.as_ref()?;
            ensure_telegram_log_directory(dir).ok()?;
            let path = dir.join(name);
            open_telegram_diagnostic_log(&path).ok()
        };

        let raw_file = open(TELEGRAM_DIAG_RAW_LOG_FILE_NAME);
        let sent_file = open(TELEGRAM_DIAG_SENT_LOG_FILE_NAME);

        if raw_file.is_some() && sent_file.is_some() {
            log::info!("Diagnostic logger active: diag-raw.log + diag-sent.log");
        }

        Self {
            raw_file,
            sent_file,
        }
    }

    /// Log stabilized rows (post-stabilization, pre-agent-filter)
    pub(crate) fn log_raw(&mut self, text: &str) {
        if let Some(ref mut f) = self.raw_file {
            let now = chrono::Utc::now().format("%H:%M:%S%.3f");
            // diag-raw.log lives outside env_logger's sink
            // scrub. Scrub here so secret-bearing content (agent output
            // containing a Telegram URL, or any future call site that
            // bypassed api.rs) cannot land in the diag log.
            let text = crate::telegram::redact::redact(text);
            let _ = write_telegram_log(f, format_args!("--- [{now}] ---\n"));
            let _ = write_telegram_log(f, format_args!("{text}\n"));
            let _ = flush_telegram_log(f);
        }
    }

    /// Log what actually gets sent to Telegram
    pub(crate) fn log_sent(&mut self, text: &str) {
        if let Some(ref mut f) = self.sent_file {
            let now = chrono::Utc::now().format("%H:%M:%S%.3f");
            // Same scrub as log_raw; diag-sent.log bypasses
            // env_logger.
            let text = crate::telegram::redact::redact(text);
            let _ = write_telegram_log(f, format_args!("--- [{now}] ---\n"));
            let _ = write_telegram_log(f, format_args!("{text}\n"));
            let _ = flush_telegram_log(f);
        }
    }
}

// ── Flush to Telegram ────────────────────────────────────────

struct FlushContext<'a> {
    token: &'a str,
    session_id: &'a str,
    event_port: &'a dyn TelegramEvents,
    logger: &'a mut BridgeLogger,
    diag: &'a mut DiagLogger,
    skip_dedup: bool,
    rate_limit: Duration,
}

fn prepare_outbound_text(raw: &str, skip_dedup: bool) -> String {
    // Deduplicate consecutive identical lines (PTY mode only — screen redraws cause duplicates).
    // JSONL mode skips dedup because content is clean and legitimate repeated lines are valid.
    if skip_dedup {
        return raw.trim().to_owned();
    }
    let mut lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if lines.last().copied().map(str::trim) != Some(trimmed) {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_owned()
}

fn handle_send_error(ctx: &mut FlushContext<'_>, raw_err: &str) {
    // Defense-in-depth scrub before `msg` reaches the
    // `telegram_bridge_error` Tauri event payload (which bypasses
    // the env_logger format closure that protects stderr/app.log).
    // The reqwest error sites inside api.rs already wrap with
    // `redact`, but body.description / future call sites could
    // construct an `AppError::Telegram` carrying an unscrubbed
    // URL. Idempotent on already-redacted strings; near-zero cost
    // when no secret marker is present.
    let msg = crate::telegram::redact::redact(raw_err);
    let kind = TelegramErrKind::classify(&msg);
    let pid = std::process::id();
    // `token_prefix` is the numeric bot user id (e.g. "8336197840"),
    // not the secret. Telegram bot user ids are public via
    // @BotInfoBot — they're identifiers, useful for correlating
    // multi-bot deployments. The secret is the `:AAGB…` tail.
    let token_prefix = ctx.token.split(':').next().unwrap_or("?");
    ctx.logger.log("SEND_ERR", ctx.session_id, &msg);
    log::error!(
        "[bridge] Telegram send failed — kind={} session_id={} pid={} bot_id={} err={}",
        kind.as_str(),
        ctx.session_id,
        pid,
        token_prefix,
        msg
    );
    report_send_error(ctx.event_port, ctx.session_id, &msg, kind);
}

async fn flush_buffer_with_sender<F, Fut>(
    buffer: &mut String,
    mut ctx: FlushContext<'_>,
    mut send_chunk: F,
) where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let raw = std::mem::take(buffer);
    let prepared = prepare_outbound_text(&raw, ctx.skip_dedup);
    if prepared.is_empty() {
        return;
    }

    let prefix = ctx.event_port.outbound_prefix(ctx.session_id).await;
    let chunks = format_prefixed_chunks(prefix.as_deref(), &prepared, MAX_TELEGRAM_CHUNK_UNITS);

    for chunk in chunks {
        ctx.logger.log("SEND_TG", ctx.session_id, &chunk);
        ctx.diag.log_sent(&chunk);

        if let Err(raw_err) = send_chunk(chunk).await {
            handle_send_error(&mut ctx, &raw_err);
        }
        if !ctx.rate_limit.is_zero() {
            // Rate limit: 35ms between sends in production.
            tokio::time::sleep(ctx.rate_limit).await;
        }
    }
}

// Threads through the full bridge state on each flush; collapsing into a
// struct would only move the fields, not reduce them.
#[allow(
    clippy::too_many_arguments,
    reason = "flush needs buffer, chat target, event port, both loggers and dedup"
)]
pub(crate) async fn flush_buffer(
    buffer: &mut String,
    network: &OutboundNetwork,
    token: &str,
    chat_id: i64,
    session_id: &str,
    event_port: &dyn TelegramEvents,
    logger: &mut BridgeLogger,
    diag: &mut DiagLogger,
    skip_dedup: bool,
) {
    let ctx = FlushContext {
        token,
        session_id,
        event_port,
        logger,
        diag,
        skip_dedup,
        rate_limit: Duration::from_millis(35),
    };
    flush_buffer_with_sender(buffer, ctx, |chunk| async move {
        api::send_message(network, token, chat_id, &chunk)
            .await
            .map_err(|err| err.to_string())
    })
    .await;
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn take_utf16_prefix(s: &str, max_units: usize) -> &str {
    let mut units = 0;
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            break;
        }
        units += ch_units;
        end = idx + ch.len_utf8();
    }
    &s[..end]
}

fn slice_end_for_utf16(s: &str, max_units: usize) -> usize {
    let mut units = 0;
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            if end == 0 {
                return idx + ch.len_utf8();
            }
            break;
        }
        units += ch_units;
        end = idx + ch.len_utf8();
    }
    end
}

fn clamp_prefix_for_chunk(prefix: &str, max_units: usize) -> String {
    let max_prefix = max_units / 2;
    if utf16_len(prefix) <= max_prefix {
        return prefix.to_owned();
    }
    if let Some(ctx_pos) = prefix.rfind(" - CTX ") {
        let tail = &prefix[ctx_pos..];
        let tail_units = utf16_len(tail);
        if tail_units + 3 < max_prefix {
            let head_budget = max_prefix - tail_units - 3;
            let head = take_utf16_prefix(&prefix[..ctx_pos], head_budget);
            return format!("{head}...{tail}");
        }
    }
    take_utf16_prefix(prefix, max_prefix).to_owned()
}

fn format_prefixed_chunks(prefix: Option<&str>, text: &str, max_len: usize) -> Vec<String> {
    let Some(raw_prefix) = prefix.filter(|p| !p.is_empty()) else {
        return chunk_text(text, max_len);
    };
    let effective = clamp_prefix_for_chunk(raw_prefix, max_len);
    let body_budget = max_len.saturating_sub(utf16_len(&effective));
    chunk_text(text, body_budget)
        .into_iter()
        .map(|body| format!("{effective}{body}"))
        .collect()
}

fn chunk_text(text: &str, max_len: usize) -> Vec<String> {
    if utf16_len(text) <= max_len {
        return vec![text.to_owned()];
    }

    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rem = &text[start..];
        let span = slice_end_for_utf16(rem, max_len);
        let end = start + span;
        let actual_end = if end < text.len() {
            text[start..end].rfind('\n').map_or(end, |i| start + i + 1)
        } else {
            end
        };
        chunks.push(text[start..actual_end].to_owned());
        start = actual_end;
    }
    chunks
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct RecordingEvents(
    pub(crate) std::sync::Mutex<Vec<(String, String, Option<String>)>>,
);

#[cfg(test)]
impl TelegramEvents for RecordingEvents {
    fn bridge_error(&self, session_id: &str, error: &str, kind: Option<&str>) {
        self.0.lock().unwrap().push((
            session_id.to_owned(),
            error.to_owned(),
            kind.map(str::to_owned),
        ));
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::IsolatedLogs;
