//! Antigravity (`agy`) JSONL session-file watcher.
//!
//! Polls `<data_dir>/history.jsonl` for workspace conversations and tails each
//! bound `<data_dir>/brain/<conversation_id>/.system_generated/logs/transcript_full.jsonl`
//! for `PLANNER_RESPONSE` records (`source == "MODEL"`, `status == "DONE"`) with
//! non-empty user-facing `content`, forwarding them to Telegram via
//! `telegram::output::flush_buffer`.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::network::OutboundNetwork;
use crate::telegram::jsonl_kernel::{
    self, read_new_lines_with_starts, read_preamble_for_race, PINNED_ATTACH_WAIT_SECS,
    POLL_INTERVAL_MS, PREAMBLE_MAX_BYTES, RACE_GRACE_SECS, ROTATION_STALE_SECS,
};
use crate::telegram::output::{flush_buffer, BridgeLogger, DiagLogger, TelegramEvents};

const FLUSH_DELAY_MS: u64 = 500;
const FLUSH_BYTES: usize = 2000;
const MAX_SEEN_FILES: usize = 64;

/// Telegram bot destination owned by the Antigravity watcher.
///
/// Declared independently from the Claude and Codex watchers so watchers never
/// reference each other.
#[derive(Clone, PartialEq, Eq)]
pub struct BotTarget {
    pub token: String,
    pub chat_id: i64,
}

impl std::fmt::Debug for BotTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BotTarget")
            .field("token", &"[REDACTED]")
            .field("chat_id", &self.chat_id)
            .finish()
    }
}

/// Spawn the background Antigravity JSONL watcher task for one session.
#[allow(
    clippy::too_many_arguments,
    reason = "watch task owns data dir, cwd, pin, attach time, network, dest, cancel and events"
)]
pub fn spawn_watch_task(
    data_dir: PathBuf,
    expected_cwd: String,
    pinned_conversation_id: Option<String>,
    attach_time: DateTime<Utc>,
    network: OutboundNetwork,
    dest: tokio::sync::watch::Receiver<Option<BotTarget>>,
    session_id: String,
    cancel: CancellationToken,
    event_port: Arc<dyn TelegramEvents>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        watch_loop(
            data_dir,
            expected_cwd,
            pinned_conversation_id,
            attach_time,
            network,
            dest,
            session_id.clone(),
            cancel,
            event_port,
        )
        .await;
        log::info!("[AGY_EXIT] Watcher task ended for session {session_id}");
    })
}

/// Extract user-facing assistant prose from one `transcript_full.jsonl` line.
///
/// Fails closed to `None` unless `type == "PLANNER_RESPONSE"`,
/// `source == "MODEL"`, `status == "DONE"`, and `content` is a non-blank string.
/// `thinking` is never read; `tool_calls` alongside non-empty `content` is kept.
fn extract_assistant_content(line: &str) -> Option<String> {
    if !line.contains("\"PLANNER_RESPONSE\"") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v.get("type")?.as_str()? != "PLANNER_RESPONSE" {
        return None;
    }
    if v.get("source")?.as_str()? != "MODEL" {
        return None;
    }
    if v.get("status")?.as_str()? != "DONE" {
        return None;
    }
    let content = v.get("content")?.as_str()?.trim();
    if content.is_empty() {
        return None;
    }
    Some(content.to_string())
}

/// Parse the RFC3339 `created_at` field of an Antigravity JSONL record as UTC.
fn parse_record_created_at(line: &str) -> Option<DateTime<Utc>> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let ts_str = v.get("created_at")?.as_str()?;
    DateTime::parse_from_rfc3339(ts_str)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

/// Preamble extractor pairing assistant `content` with `created_at` (`id = None`).
fn antigravity_preamble_extractor(line: &str) -> Option<(DateTime<Utc>, Option<String>, String)> {
    let body = extract_assistant_content(line)?;
    let ts = parse_record_created_at(line)?;
    Some((ts, None, body))
}

/// Read the live-attach preamble window as `(raw_byte_start, body)` pairs.
fn read_preamble_with_starts(
    path: &Path,
    switch_time: DateTime<Utc>,
) -> std::io::Result<Vec<(u64, String)>> {
    let (buf, window_start) = jsonl_kernel::read_live_preamble_window(path, PREAMBLE_MAX_BYTES)?;

    let (bytes, base): (&[u8], u64) = if window_start == 0 {
        (&buf, 0)
    } else {
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (&buf[i + 1..], window_start + i as u64 + 1),
            None => return Ok(Vec::new()),
        }
    };

    let cutoff = switch_time - chrono::Duration::seconds(RACE_GRACE_SECS);
    let mut out = Vec::new();
    let mut cursor: usize = 0;
    for raw in bytes.split_inclusive(|&b| b == b'\n') {
        let line_start = base + cursor as u64;
        cursor += raw.len();
        let decoded = String::from_utf8_lossy(raw);
        let line = decoded.trim_end_matches('\n').trim_end_matches('\r');
        if let Some((ts, _id, body)) = antigravity_preamble_extractor(line) {
            if ts >= cutoff {
                out.push((line_start, body));
            }
        }
    }
    Ok(out)
}

fn transcript_full_path(data_dir: &Path, conversation_id: &str) -> PathBuf {
    data_dir
        .join("brain")
        .join(conversation_id)
        .join(".system_generated")
        .join("logs")
        .join("transcript_full.jsonl")
}

fn parse_history_entry(line: &str) -> Option<(String, String, i64)> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let workspace = v.get("workspace")?.as_str()?.to_string();
    let cid_raw = v.get("conversationId")?.as_str()?;
    let cid = uuid::Uuid::parse_str(cid_raw).ok()?.to_string();
    let ts = v.get("timestamp")?.as_i64()?;
    Some((workspace, cid, ts))
}

#[cfg(any(windows, test))]
fn normalize_windows_cwd(raw: &str) -> String {
    let replaced = raw.replace('/', "\\");
    let trimmed = replaced.trim_end_matches('\\');
    if trimmed.is_empty() {
        return if replaced.starts_with('\\') {
            "\\".to_string()
        } else {
            String::new()
        };
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && replaced.len() > 2
    {
        return format!("{trimmed}\\").to_lowercase();
    }
    trimmed.to_lowercase()
}

#[cfg(any(not(windows), test))]
fn normalize_unix_cwd(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() && raw.starts_with('/') {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn canonicalize_cwd_for_antigravity(cwd: &str) -> String {
    #[cfg(windows)]
    {
        let normalized = crate::path_utils::normalize_windows_verbatim_path(cwd);
        normalize_windows_cwd(&normalized)
    }
    #[cfg(not(windows))]
    {
        normalize_unix_cwd(cwd)
    }
}

fn leaf_matches(entry_leaf: Option<&OsStr>, expected_leaf: Option<&OsStr>) -> bool {
    let (Some(a), Some(b)) = (entry_leaf, expected_leaf) else {
        return false;
    };
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

macro_rules! bridge_log {
    ($state:ident, $tag:expr, $msg:expr) => {
        if let Some(bridge_logger) = $state.logger.as_mut() {
            bridge_logger.log($tag, &$state.session_id, $msg);
        }
    };
}

enum PinPhase {
    FirstPoll,
    Waiting(Instant),
    Done,
}

struct AntigravityWatchState {
    data_dir: PathBuf,
    expected_cwd: String,
    expected_raw_norm: String,
    expected_canon_norm: String,
    expected_leaf: Option<OsString>,
    pinned_conversation_id: Option<String>,
    pin_phase: PinPhase,
    pin_rotate_floor: Option<(SystemTime, i64)>,
    attach_time: DateTime<Utc>,
    network: OutboundNetwork,
    session_id: String,
    event_port: Arc<dyn TelegramEvents>,
    bot_target: Option<BotTarget>,
    logger: Option<BridgeLogger>,
    diag: Option<DiagLogger>,
    buffer: String,
    last_buffer_add: Instant,
    history_offset: u64,
    history_remainder: String,
    known_workspace_cids: HashMap<String, i64>,
    current_file: Option<PathBuf>,
    current_cid: Option<String>,
    current_file_mtime: Option<SystemTime>,
    last_mtime_advance: Instant,
    file_offset: u64,
    line_remainder: String,
    seen_file_offsets: HashMap<PathBuf, (u64, u64)>,
    seen_touch_seq: u64,
    search_warned: bool,
}

#[allow(
    clippy::too_many_arguments,
    reason = "loop receives every input spawn_watch_task moves into it"
)]
async fn watch_loop(
    data_dir: PathBuf,
    expected_cwd: String,
    pinned_conversation_id: Option<String>,
    attach_time: DateTime<Utc>,
    network: OutboundNetwork,
    dest: tokio::sync::watch::Receiver<Option<BotTarget>>,
    session_id: String,
    cancel: CancellationToken,
    event_port: Arc<dyn TelegramEvents>,
) {
    let mut dest_rx = dest;
    let bot_target = dest_rx.borrow_and_update().clone();
    let mut state = AntigravityWatchState::new(
        data_dir,
        expected_cwd,
        pinned_conversation_id,
        attach_time,
        network,
        bot_target,
        session_id,
        event_port,
    );
    bridge_log!(
        state,
        "AGY_INIT",
        &format!(
            "data_dir={} expected_cwd={} pinned={:?}",
            state.data_dir.display(),
            state.expected_cwd,
            state.pinned_conversation_id
        )
    );
    let flush_delay = Duration::from_millis(FLUSH_DELAY_MS);
    let mut poll_interval = tokio::time::interval(Duration::from_millis(POLL_INTERVAL_MS));
    poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            changed = dest_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let new_target = dest_rx.borrow_and_update().clone();
                state.destination_changed(new_target);
            }
            _ = poll_interval.tick() => {
                state.rescan();
                state.read_current();
                state.flush_due(flush_delay).await;
            }
        }
    }
    state.finish().await;
}

impl AntigravityWatchState {
    #[allow(
        clippy::too_many_arguments,
        reason = "watcher state owns all inputs passed from watch_loop"
    )]
    fn new(
        data_dir: PathBuf,
        expected_cwd: String,
        pinned_conversation_id: Option<String>,
        attach_time: DateTime<Utc>,
        network: OutboundNetwork,
        bot_target: Option<BotTarget>,
        session_id: String,
        event_port: Arc<dyn TelegramEvents>,
    ) -> Self {
        let expected_raw_norm = canonicalize_cwd_for_antigravity(&expected_cwd);
        let expected_canon_path = jsonl_kernel::canonical_transcript_path(Path::new(&expected_cwd));
        let expected_canon_norm =
            canonicalize_cwd_for_antigravity(&expected_canon_path.to_string_lossy());
        let expected_leaf = expected_canon_path.file_name().map(OsStr::to_os_string);
        let normalized_pin = pinned_conversation_id
            .as_deref()
            .and_then(|s| uuid::Uuid::parse_str(s.trim()).ok())
            .map(|u| u.to_string());
        let pin_phase = if normalized_pin.is_some() {
            PinPhase::FirstPoll
        } else {
            PinPhase::Done
        };
        let logger = bot_target.as_ref().map(|_| BridgeLogger::new(&session_id));
        let diag = bot_target.as_ref().map(|_| DiagLogger::new());
        let now = Instant::now();
        Self {
            data_dir,
            expected_cwd,
            expected_raw_norm,
            expected_canon_norm,
            expected_leaf,
            pinned_conversation_id: normalized_pin,
            pin_phase,
            pin_rotate_floor: None,
            attach_time,
            network,
            session_id,
            event_port,
            bot_target,
            logger,
            diag,
            buffer: String::new(),
            last_buffer_add: now,
            history_offset: 0,
            history_remainder: String::new(),
            known_workspace_cids: HashMap::new(),
            current_file: None,
            current_cid: None,
            current_file_mtime: None,
            last_mtime_advance: now,
            file_offset: 0,
            line_remainder: String::new(),
            seen_file_offsets: HashMap::new(),
            seen_touch_seq: 0,
            search_warned: false,
        }
    }

    fn workspace_matches(&self, entry_ws: &str) -> bool {
        let entry_norm = canonicalize_cwd_for_antigravity(entry_ws);
        if entry_norm == self.expected_raw_norm || entry_norm == self.expected_canon_norm {
            return true;
        }
        let entry_leaf = Path::new(entry_ws).file_name();
        if !leaf_matches(entry_leaf, self.expected_leaf.as_deref()) {
            return false;
        }
        let entry_canon = jsonl_kernel::canonical_transcript_path(Path::new(entry_ws));
        let entry_canon_norm = canonicalize_cwd_for_antigravity(&entry_canon.to_string_lossy());
        entry_canon_norm == self.expected_canon_norm
    }

    fn read_history_lines(&mut self, history_path: &Path) -> Option<Vec<(u64, String)>> {
        match read_new_lines_with_starts(
            history_path,
            &mut self.history_offset,
            &mut self.history_remainder,
        ) {
            Ok(lines) => Some(lines),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                bridge_log!(self, "AGY_ERR", &format!("history read failed: {e}"));
                log::warn!(
                    "[AGY_ERR] history.jsonl read error for session {}: {}",
                    self.session_id,
                    e
                );
                None
            }
        }
    }

    fn refresh_history_index(&mut self) {
        let history_path = self.data_dir.join("history.jsonl");
        let meta = match jsonl_kernel::transcript_metadata(&history_path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                bridge_log!(self, "AGY_ERR", &format!("history metadata failed: {e}"));
                log::warn!(
                    "[AGY_ERR] history.jsonl metadata error for session {}: {}",
                    self.session_id,
                    e
                );
                return;
            }
        };

        if meta.len() < self.history_offset {
            self.history_offset = 0;
            self.history_remainder.clear();
            self.known_workspace_cids.clear();
        }

        let prev_offset = self.history_offset;
        let Some(mut lines) = self.read_history_lines(&history_path) else {
            return;
        };
        if self.history_offset < prev_offset {
            self.history_offset = 0;
            self.history_remainder.clear();
            self.known_workspace_cids.clear();
            let Some(rebuilt) = self.read_history_lines(&history_path) else {
                return;
            };
            lines = rebuilt;
        }

        for (_start, line) in lines {
            let Some((ws, cid, ts)) = parse_history_entry(&line) else {
                continue;
            };
            if self.workspace_matches(&ws) {
                self.known_workspace_cids
                    .entry(cid)
                    .and_modify(|cur| *cur = (*cur).max(ts))
                    .or_insert(ts);
            }
        }
    }

    fn candidate_entries(&self) -> Vec<(String, i64)> {
        let mut entries: Vec<(String, i64)> = self
            .known_workspace_cids
            .iter()
            .map(|(cid, &ts)| (cid.clone(), ts))
            .collect();
        if let Some(ref pin_id) = self.pinned_conversation_id {
            if !self.known_workspace_cids.contains_key(pin_id) {
                entries.push((pin_id.clone(), i64::MIN));
            }
        }
        entries
    }

    fn find_initial_candidate(&self) -> Option<(PathBuf, String)> {
        let mut best: Option<(SystemTime, i64, String, PathBuf)> = None;
        for (cid, history_ts) in self.candidate_entries() {
            let path = transcript_full_path(&self.data_dir, &cid);
            let Ok(meta) = jsonl_kernel::transcript_metadata(&path) else {
                continue;
            };
            let Ok(mtime) = meta.modified() else {
                continue;
            };
            let is_better = match &best {
                None => true,
                Some((bm, bts, bcid, _)) => {
                    (mtime, history_ts, cid.as_str()) > (*bm, *bts, bcid.as_str())
                }
            };
            if is_better {
                best = Some((mtime, history_ts, cid, path));
            }
        }
        best.map(|(_, _, cid, path)| (path, cid))
    }

    fn find_rotation_candidate(&self) -> Option<(PathBuf, String)> {
        let cur = self.current_file.as_deref()?;
        let (floor_sys, floor_ms) = self.pin_rotate_floor.unwrap_or((
            SystemTime::from(self.attach_time),
            self.attach_time.timestamp_millis(),
        ));
        let cur_history_ts = self
            .current_cid
            .as_deref()
            .and_then(|cid| self.known_workspace_cids.get(cid).copied())
            .unwrap_or(i64::MIN);

        let mut best: Option<(SystemTime, i64, String, PathBuf)> = None;
        for (cid, other_history_ts) in self.candidate_entries() {
            let other = transcript_full_path(&self.data_dir, &cid);
            if other == cur {
                continue;
            }
            let Ok(meta) = jsonl_kernel::transcript_metadata(&other) else {
                continue;
            };
            let Ok(other_mtime) = meta.modified() else {
                continue;
            };
            if !(other_mtime > floor_sys || other_history_ts > floor_ms) {
                continue;
            }
            let newer = self.current_file_mtime.is_none_or(|cur_mtime| {
                other_mtime > cur_mtime
                    || (other_mtime == cur_mtime && other_history_ts > cur_history_ts)
            });
            if !newer {
                continue;
            }
            let is_better = match &best {
                None => true,
                Some((bm, bts, bcid, _)) => {
                    (other_mtime, other_history_ts, cid.as_str()) > (*bm, *bts, bcid.as_str())
                }
            };
            if is_better {
                best = Some((other_mtime, other_history_ts, cid, other));
            }
        }
        best.map(|(_, _, cid, path)| (path, cid))
    }

    fn try_pinned_attach(&mut self) -> bool {
        if matches!(self.pin_phase, PinPhase::Done) || self.current_file.is_some() {
            return false;
        }
        let Some(pin_id) = self.pinned_conversation_id.clone() else {
            self.pin_phase = PinPhase::Done;
            return false;
        };
        let pin_path = transcript_full_path(&self.data_dir, &pin_id);
        if jsonl_kernel::transcript_exists(&pin_path) {
            self.refresh_history_index();
            self.bind_file(&pin_path, pin_id);
            let floor_ms = Utc::now()
                .timestamp_millis()
                .max(self.attach_time.timestamp_millis());
            self.pin_rotate_floor = Some((SystemTime::now(), floor_ms));
            self.pin_phase = PinPhase::Done;
            self.search_warned = false;
            return true;
        }
        match self.pin_phase {
            PinPhase::FirstPoll => {
                self.pin_phase = PinPhase::Waiting(Instant::now());
                if !self.search_warned {
                    bridge_log!(
                        self,
                        "AGY_WAIT",
                        &format!("waiting for pinned conversation {pin_id}")
                    );
                    self.search_warned = true;
                }
                true
            }
            PinPhase::Waiting(started) if started.elapsed().as_secs() < PINNED_ATTACH_WAIT_SECS => {
                true
            }
            PinPhase::Waiting(_) => {
                log::warn!(
                    "[AGY_ATTACH] session {} pinned conversation {} absent after {}s; \
                     falling back to workspace discovery",
                    self.session_id,
                    pin_id,
                    PINNED_ATTACH_WAIT_SECS
                );
                self.pin_phase = PinPhase::Done;
                false
            }
            PinPhase::Done => false,
        }
    }

    fn rescan(&mut self) {
        if self.try_pinned_attach() {
            return;
        }
        let current_exists = self
            .current_file
            .as_deref()
            .is_some_and(jsonl_kernel::transcript_exists);
        if current_exists {
            if self.last_mtime_advance.elapsed().as_secs() < ROTATION_STALE_SECS {
                return;
            }
            if let Some(ref cur) = self.current_file {
                let fresh_mtime = jsonl_kernel::transcript_metadata(cur)
                    .ok()
                    .and_then(|m| m.modified().ok());
                if fresh_mtime != self.current_file_mtime {
                    self.current_file_mtime = fresh_mtime;
                    self.last_mtime_advance = Instant::now();
                    return;
                }
            }
        }

        self.refresh_history_index();

        let candidate = if current_exists {
            self.find_rotation_candidate()
        } else {
            self.find_initial_candidate()
        };

        if let Some((found_path, found_cid)) = candidate {
            let was_bound = self.current_file.is_some();
            if self.current_file.as_ref() != Some(&found_path) {
                self.bind_file(&found_path, found_cid);
                if was_bound {
                    self.pin_rotate_floor = None;
                }
            }
            self.search_warned = false;
        } else if self.current_file.is_none() && !self.search_warned {
            bridge_log!(
                self,
                "AGY_WAIT",
                "no Antigravity transcript matching workspace found yet"
            );
            self.search_warned = true;
        }
    }

    fn record_seen_offset(&mut self, path: PathBuf, committed_offset: u64) {
        self.seen_touch_seq += 1;
        if !self.seen_file_offsets.contains_key(&path)
            && self.seen_file_offsets.len() >= MAX_SEEN_FILES
        {
            if let Some(oldest_key) = self
                .seen_file_offsets
                .iter()
                .min_by_key(|(_, (_, seq))| *seq)
                .map(|(k, _)| k.clone())
            {
                self.seen_file_offsets.remove(&oldest_key);
            }
        }
        self.seen_file_offsets
            .insert(path, (committed_offset, self.seen_touch_seq));
    }

    fn bind_unseen_file(&mut self, found: &Path, first_bind: bool) {
        let tag = if first_bind { "AGY_FILE" } else { "AGY_ROTATE" };
        let (fresh_cutoff, preamble_ref) = if first_bind {
            (
                self.attach_time - chrono::Duration::seconds(RACE_GRACE_SECS),
                self.attach_time,
            )
        } else {
            let now = Utc::now();
            (
                now - chrono::Duration::seconds(ROTATION_STALE_SECS as i64 + RACE_GRACE_SECS),
                now,
            )
        };
        let first_ts = jsonl_kernel::read_transcript_header(found)
            .as_deref()
            .and_then(parse_record_created_at);
        if first_ts.is_some_and(|ts| ts >= fresh_cutoff) {
            self.file_offset = 0;
            bridge_log!(
                self,
                tag,
                &format!("bound fresh {}, offset=0", found.display())
            );
            return;
        }
        match read_preamble_for_race(found, preamble_ref, antigravity_preamble_extractor) {
            Ok((bodies, _ids, file_len)) => {
                for body in bodies {
                    bridge_log!(self, "AGY_PREAMBLE", &body);
                    self.push_buffered_reply(&body);
                }
                self.file_offset = file_len;
                bridge_log!(
                    self,
                    tag,
                    &format!(
                        "bound {}, preamble done, offset={}",
                        found.display(),
                        self.file_offset
                    )
                );
            }
            Err(e) => {
                bridge_log!(self, "AGY_ERR", &format!("preamble scan failed: {e}"));
                self.file_offset = jsonl_kernel::transcript_metadata(found)
                    .ok()
                    .map_or(0, |m| m.len());
            }
        }
    }

    fn bind_file(&mut self, found: &Path, cid: String) {
        let restored_offset = self.seen_file_offsets.get_mut(found).map(|entry| {
            self.seen_touch_seq += 1;
            entry.1 = self.seen_touch_seq;
            entry.0
        });
        let old_file = self.current_file.take();
        let first_bind = old_file.is_none();
        if let Some(old) = old_file {
            let committed_offset = self
                .file_offset
                .saturating_sub(self.line_remainder.len() as u64);
            self.record_seen_offset(old, committed_offset);
        }
        self.line_remainder.clear();

        if let Some(saved_offset) = restored_offset {
            self.file_offset = saved_offset;
            let tag = if first_bind { "AGY_FILE" } else { "AGY_ROTATE" };
            bridge_log!(
                self,
                tag,
                &format!("restored {}, offset={}", found.display(), self.file_offset)
            );
        } else {
            self.bind_unseen_file(found, first_bind);
        }

        self.current_file = Some(found.to_path_buf());
        self.current_cid = Some(cid);
        self.current_file_mtime = jsonl_kernel::transcript_metadata(found)
            .ok()
            .and_then(|m| m.modified().ok());
        self.last_mtime_advance = Instant::now();
    }

    fn push_buffered_reply(&mut self, text: &str) {
        if self.bot_target.is_none() {
            return;
        }
        if !self.buffer.is_empty() {
            self.buffer.push_str("\n\n");
        }
        self.buffer.push_str(text);
        self.last_buffer_add = Instant::now();
    }

    fn read_current(&mut self) {
        let Some(path) = self.current_file.clone() else {
            return;
        };
        match read_new_lines_with_starts(&path, &mut self.file_offset, &mut self.line_remainder) {
            Ok(new_lines) => {
                for (_start, line) in new_lines {
                    if let Some(body) = extract_assistant_content(&line) {
                        bridge_log!(self, "AGY_EXTRACT", &body);
                        self.push_buffered_reply(&body);
                    }
                }
                let new_mtime = jsonl_kernel::transcript_metadata(&path)
                    .ok()
                    .and_then(|m| m.modified().ok());
                if new_mtime != self.current_file_mtime {
                    self.last_mtime_advance = Instant::now();
                }
                self.current_file_mtime = new_mtime;
            }
            Err(e) => {
                bridge_log!(self, "AGY_ERR", &e.to_string());
                log::error!(
                    "[AGY_ERR] Read error for session {}: {}",
                    self.session_id,
                    e
                );
                self.event_port.bridge_error(
                    &self.session_id,
                    &format!("Antigravity JSONL read error: {e}"),
                    None,
                );
            }
        }
    }

    fn destination_changed(&mut self, new_target: Option<BotTarget>) {
        let attaching = new_target.is_some();
        if attaching {
            if self.logger.is_none() {
                self.logger = Some(BridgeLogger::new(&self.session_id));
            }
            if self.diag.is_none() {
                self.diag = Some(DiagLogger::new());
            }
        } else {
            self.logger = None;
            self.diag = None;
        }
        self.buffer.clear();
        self.bot_target = new_target;
        if attaching {
            if let Some(path) = self.current_file.clone() {
                match read_preamble_with_starts(&path, Utc::now()) {
                    Ok(lines) => {
                        for (start, body) in lines {
                            if start < self.file_offset {
                                bridge_log!(self, "AGY_PREAMBLE", &body);
                                self.push_buffered_reply(&body);
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("[AGY_ERR] live-attach preamble read failed: {e}");
                    }
                }
            }
        }
    }

    async fn flush_due(&mut self, flush_delay: Duration) {
        if self.buffer.is_empty() {
            return;
        }
        let elapsed = self.last_buffer_add.elapsed();
        if elapsed >= flush_delay || self.buffer.len() > FLUSH_BYTES {
            self.flush_now().await;
        }
    }

    async fn flush_now(&mut self) {
        if self.buffer.is_empty() {
            return;
        }
        if let (Some(target), Some(bridge_logger), Some(diag_logger)) = (
            self.bot_target.as_ref(),
            self.logger.as_mut(),
            self.diag.as_mut(),
        ) {
            flush_buffer(
                &mut self.buffer,
                &self.network,
                &target.token,
                target.chat_id,
                &self.session_id,
                self.event_port.as_ref(),
                bridge_logger,
                diag_logger,
                true,
            )
            .await;
        } else {
            self.buffer.clear();
        }
    }

    async fn finish(&mut self) {
        if let Some(path) = self.current_file.clone() {
            if let Ok(new_lines) =
                read_new_lines_with_starts(&path, &mut self.file_offset, &mut self.line_remainder)
            {
                for (_start, line) in new_lines {
                    if let Some(body) = extract_assistant_content(&line) {
                        bridge_log!(self, "AGY_EXTRACT", &body);
                        self.push_buffered_reply(&body);
                    }
                }
            }
        }
        self.flush_now().await;
    }
}

#[cfg(test)]
mod tests;
