//! Shape and range checks independent of `AppSettings`.
//! Covers hotkeys, the room number mask, socket addresses and config-seed destinations.

use std::net::{IpAddr, SocketAddr};

pub const ROOM_NUMBER_MASK_MAX_WIDTH: usize = 9;

/// Returns the pad width. `Err` blocks the settings save.
pub fn validate_room_number_mask(value: &str) -> Result<usize, String> {
    let reject = |reason: &str| Err(format!("Room number mask: {reason}"));
    if value.is_empty() {
        return reject("must be at least one '#'");
    }
    if !value.chars().all(|c| c == '#') {
        return reject("must contain only '#' characters, e.g. ## or ###");
    }
    if value.len() > ROOM_NUMBER_MASK_MAX_WIDTH {
        return reject(&format!(
            "must be at most {ROOM_NUMBER_MASK_MAX_WIDTH} '#' characters"
        ));
    }
    Ok(value.len())
}

pub(crate) fn parse_api_server_socket_addr(bind: &str, port: u16) -> Result<SocketAddr, String> {
    let bind = bind.trim();
    if bind.is_empty() {
        return Err("apiServerBind must not be empty".to_string());
    }
    if port == 0 {
        return Err("apiServerPort must be between 1 and 65535".to_string());
    }
    let ip: IpAddr = bind.parse().map_err(|e| {
        format!("apiServerBind must be an IP address such as 127.0.0.1, 0.0.0.0, ::1, or :: ({e})")
    })?;
    Ok(SocketAddr::new(ip, port))
}

/// Reject a screenshot hotkey that the native parser cannot accept. Syntax
/// errors block a settings save; OS-level registration conflicts do not (they are
/// surfaced as runtime status by `screenshot::register_configured_hotkey`).
pub fn validate_screenshot_hotkey(value: &str) -> Result<(), String> {
    crate::screenshot_hotkey::parse_screenshot_hotkey(value)
        .map(|_| ())
        .map_err(|e| format!("Screenshot hotkey: {e}"))
}

/// Reject a sidebar compact hotkey that the settings contract cannot
/// accept. Unlike `validate_screenshot_hotkey` this is not an OS registration:
/// it only enforces the shape `Ctrl|Control + Shift + <A-Z>` minus the reserved
/// letters `W`, `R`, `C`, `V` (case-insensitive parts). Digits are rejected:
/// `Ctrl+Shift+2` reaches xterm as `key="@"`, which Keyboard.ts maps to NUL and
/// writes to the PTY. Syntax errors block a settings save; the value is judged
/// byte-identical and never repaired, so a lower-case spelling is stored as-is.
pub fn validate_sidebar_compact_hotkey(value: &str) -> Result<(), String> {
    let reject = |reason: &str| Err(format!("Sidebar compact hotkey: {reason}"));
    let parts: Vec<&str> = value.trim().split('+').map(str::trim).collect();
    if parts.len() != 3 {
        return reject("expected exactly three '+' separated parts, e.g. Ctrl+Shift+E");
    }
    if !parts[0].eq_ignore_ascii_case("ctrl") && !parts[0].eq_ignore_ascii_case("control") {
        return reject("first part must be Ctrl or Control");
    }
    if !parts[1].eq_ignore_ascii_case("shift") {
        return reject("second part must be Shift");
    }
    let mut chars = parts[2].chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) => c,
        _ => return reject("third part must be exactly one character"),
    };
    if !key.is_ascii_alphabetic() {
        return reject("third part must be an ASCII letter");
    }
    if matches!(key.to_ascii_lowercase(), 'w' | 'r' | 'c' | 'v') {
        return reject("third part must not be one of the reserved letters W, R, C, V");
    }
    Ok(())
}

/// The OS suffix tokens a config-seed template folder may carry.
pub const CONFIG_SEED_OS_TOKENS: [&str; 3] = ["linux", "windows", "macos"];

/// `Some(stem)` when `dest` ends with an OS token, where `stem` is the
/// dest it collides with. `stem` is empty when `dest` is exactly `".<token>"`.
pub fn config_seed_dest_os_token_stem(dest: &str) -> Option<String> {
    let lower = dest.trim().to_ascii_lowercase();
    CONFIG_SEED_OS_TOKENS
        .iter()
        .find(|t| lower.ends_with(&format!(".{t}")))
        .map(|t| lower[..lower.len() - t.len() - 1].to_string())
}

pub use crate::config::seed_destination::validate_config_seed_dest;
