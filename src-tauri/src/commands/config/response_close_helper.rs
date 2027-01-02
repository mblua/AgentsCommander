//! Tauri command that checks one response-close helper pattern for Settings.
//!
//! Uses the same compiler as the detection, `pty::response_close::helper_pattern`. It reads
//! no settings, files or sessions, and owns no state.

use crate::pty::response_close::helper_pattern;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseCloseHelperPreview {
    /// Why the pattern approves nothing; `None` when it is valid.
    pub error: Option<String>,
    /// The pattern also matches ordinary programs, so it could hide real work.
    pub broad: bool,
}

/// An invalid pattern is a result, not a failed command.
#[tauri::command]
pub async fn preview_response_close_helper(pattern: String) -> ResponseCloseHelperPreview {
    match helper_pattern::compile(&pattern) {
        Ok(compiled) => ResponseCloseHelperPreview {
            error: None,
            broad: helper_pattern::is_broad(&compiled),
        },
        Err(error) => ResponseCloseHelperPreview {
            error: Some(error),
            broad: false,
        },
    }
}

#[cfg(test)]
mod tests;
