//! Telegram bridge: Bot API calls, attachments, the agent output watchers
//! (Antigravity, Claude, and Codex), redaction and the bridge manager.

mod antigravity_watcher;
pub(crate) mod api;
pub(crate) mod attachments;
pub(crate) mod bridge;
mod claude_watcher;
mod codex_watcher;
mod jsonl_kernel;
pub mod manager;
pub(crate) mod output;
pub(crate) mod prefix;
pub(crate) mod redact;
pub(crate) mod transfer_contract;
pub(crate) mod types;

pub(crate) fn existing_codex_sessions_root(home: &std::path::Path) -> Option<std::path::PathBuf> {
    let root = home.join(".codex").join("sessions");
    if crate::filesystem::directories::codex_sessions_root_is_dir(&root) {
        Some(root)
    } else {
        None
    }
}
