//! Typing-hold glue: records qualifying keystrokes and answers whether a peer wake
//! must wait because the user is typing.
//! Reads the hold window from settings on each check and tracks held wake message IDs, also
//! publishing hold changes to the response close-hold publisher.
//! The hold state itself is `crate::pty::input_activity::TypingHoldState`.

use std::time::Duration;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

pub(crate) fn response_close_hold_publisher<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Option<crate::pty::manager::ResponseCloseState> {
    app.try_state::<crate::pty::manager::ResponseCloseState>()
        .map(|state| state.inner().clone())
}

/// Record a desktop keystroke for the typing hold. ONLY `pty_write`
/// calls this: web writes and every injection path must not arm the natural
/// window. Called while the per-session writer permit is still held, so a peer
/// injection that acquires the permit next observes the key.
///
/// The web write paths (`web/commands.rs` dispatch `pty_write`, and the
/// binary-frame handler in `web/mod.rs`) call `mark_successful_pty_write_busy`
/// and `note_user_message_to_session(UserInputSource::Web(..))` but never this
/// recorder, so web input cannot arm or refresh the natural hold. Accepted
/// evidence for that property, per the review fallback: this source review plus
/// `typing_hold_user_message_sources_do_not_arm_hold` in the parent’s tests. Driving
/// the real web dispatcher needs a Wry `WsState` fixture and web-module
/// internals, outside this phase's approved file inventory.
pub(super) fn record_typing_hold_keystroke<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    data: &[u8],
) {
    if !crate::pty::input_activity::chunk_qualifies_typing_hold(data) {
        return;
    }
    let window = app
        .try_state::<crate::config::settings::SettingsState>()
        .and_then(|settings| {
            settings
                .try_current_read()
                .inspect_err(|error| {
                    log::debug!("[typing-hold] typing window unavailable: {error}");
                })
                .ok()
                .map(|settings| {
                    Duration::from_secs(u64::from(settings.typing_hold_seconds.clamp(
                        crate::config::settings::TYPING_HOLD_SECONDS_MIN,
                        crate::config::settings::TYPING_HOLD_SECONDS_MAX,
                    )))
                })
        });
    if let Some(state) = app.try_state::<crate::pty::input_activity::TypingHoldState>() {
        let mut hold = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hold.note_qualifying_key(session_id);
        if let Some(publisher) = response_close_hold_publisher(app) {
            publisher.publish_typing_key(session_id, window, std::time::Instant::now());
        }
    }
}

/// The live natural-hold window. Read from settings on every evaluation
/// so an edit takes effect without a restart; clamped because the Settings API
/// rejects out-of-range values but a hand-edited settings.json still loads.
pub(super) async fn typing_hold_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Duration, String> {
    let settings = app
        .try_state::<crate::config::settings::SettingsState>()
        .ok_or_else(|| "settings owner unavailable (missing state)".to_string())?;
    let seconds = settings
        .current_read()
        .await
        .map_err(|error| error.to_string())?
        .typing_hold_seconds
        .clamp(
            crate::config::settings::TYPING_HOLD_SECONDS_MIN,
            crate::config::settings::TYPING_HOLD_SECONDS_MAX,
        );
    Ok(Duration::from_secs(u64::from(seconds)))
}

/// Pure in-memory padlock snapshot for one session. An absent state or
/// session reads as open with no held ids; no lock is held across an await.
pub(super) fn typing_hold_snapshot<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    window: Duration,
) -> crate::pty::input_activity::TypingHoldSnapshot {
    match app.try_state::<crate::pty::input_activity::TypingHoldState>() {
        Some(state) => {
            let hold = state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let snapshot = hold.snapshot(session_id, window);
            if let Some(publisher) = response_close_hold_publisher(app) {
                publisher.refresh_hold_snapshot(
                    session_id,
                    window,
                    snapshot.closed,
                    std::time::Instant::now(),
                );
            }
            snapshot
        }
        None => crate::pty::input_activity::TypingHoldSnapshot {
            closed: false,
            held_count: 0,
        },
    }
}

/// Evaluated inside `pty::inject` at the serialized write boundary of a
/// peer wake. Read-only, so evaluating it never consumes the hold.
pub(crate) async fn typing_hold_defers_injection<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
) -> bool {
    let window = match typing_hold_window(app).await {
        Ok(window) => window,
        Err(error) => {
            log::debug!("[typing-hold] deferring injection: {error}");
            return true;
        }
    };
    typing_hold_snapshot(app, session_id, window).closed
}

/// Count a peer wake message ID as deferred, once (the set dedupes, so
/// a retried poll of the same message never increases the count).
pub(crate) fn note_held_wake<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    message_id: &str,
) {
    if let Some(state) = app.try_state::<crate::pty::input_activity::TypingHoldState>() {
        let mut hold = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hold.record_held_message(session_id, message_id);
        if let Some(publisher) = response_close_hold_publisher(app) {
            publisher.publish_held_key(session_id, message_id, true, std::time::Instant::now());
        }
    }
}

/// Drop a held message ID after an observed delivery.
pub(crate) fn clear_held_wake<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Uuid,
    message_id: &str,
) {
    if let Some(state) = app.try_state::<crate::pty::input_activity::TypingHoldState>() {
        let mut hold = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hold.clear_held_message(session_id, message_id);
        if let Some(publisher) = response_close_hold_publisher(app) {
            publisher.publish_held_key(session_id, message_id, false, std::time::Instant::now());
        }
    }
}
