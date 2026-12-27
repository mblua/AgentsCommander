//! Picks the instructions filename (for example `CLAUDE.md` or `AGENTS.md`) for a coding agent.
//! Uses an explicit, safe `instructions_filename` when set, else a default derived from the
//! command via `CodingAgentKind::detect`; `resolve_target_filename` handles launch-time choice.
//! `resolve_instructions_size_limit` picks the byte limit that file should respect.
//! Pure functions: it owns no state and writes no files.
//! Writing the instructions file lives in `crate::config::session_context`.

use crate::config::command_text::normalize_legacy_agent_command;
use crate::config::instructions_filename::ManagedContextTarget;
use crate::config::settings::{command_executable_basename, AgentConfig, AppSettings};
use crate::session::profile::CodingAgentKind;

/// Per-command default when no explicit filename is configured. Derives the
/// filename from the command via the same `CodingAgentKind::detect` the launch
/// path uses, so a configured agent's default matches what detection would pick.
pub fn default_instructions_filename_for_command(command: &str) -> &'static str {
    // Shared AGENTS.md filename; Codex is one of its existing providers.
    let agents_md_filename = ManagedContextTarget::Codex.filename();
    match normalize_legacy_agent_command(command) {
        Ok(n) => match CodingAgentKind::detect(&n.shell, &n.shell_args) {
            Some(CodingAgentKind::Claude) => {
                crate::config::instructions_filename::CLAUDE_MD_FILE_NAME
            }
            Some(
                CodingAgentKind::Codex
                | CodingAgentKind::Pi
                | CodingAgentKind::Antigravity
                | CodingAgentKind::Muse,
            ) => agents_md_filename,
            // OpenCode, custom, and unknown commands also use AGENTS.md.
            None => agents_md_filename,
        },
        Err(_) => agents_md_filename,
    }
}

/// Resolved instructions filename for a configured coding agent: the explicit
/// (trimmed, validated) value when set, else the command-derived default. An
/// empty/whitespace/unsafe stored value silently falls back to the default, so
/// a hand-edited `settings.json` with a bad value never reaches the writer.
pub fn resolve_instructions_filename(agent: &AgentConfig) -> String {
    match agent.instructions_filename.as_deref().map(str::trim) {
        Some(f) if !f.is_empty() && is_safe_instructions_filename(f) => f.to_string(),
        _ => default_instructions_filename_for_command(&agent.command).to_string(),
    }
}

/// Union of every configured agent's resolved filename, used as the writer's
/// extra-cleanup set so launching one agent removes another's stale file. The
/// built-in managed names are always added by the writer itself; this only
/// contributes the configured + custom names.
pub fn managed_instructions_filenames(settings: &AppSettings) -> Vec<String> {
    let mut set: Vec<String> = Vec::new();
    for agent in &settings.agents {
        let f = resolve_instructions_filename(agent);
        if !set.contains(&f) {
            set.push(f);
        }
    }
    set
}

/// Pure launch-time resolver (R1.9): pick the instructions filename for a
/// launch given the post-resolution `agent_id`, the settings, and the
/// detection-derived target. Four branches:
///   1. configured agent with explicit valid filename -> that filename;
///   2. configured agent without one -> command-derived default;
///   3. no configured agent but a detected kind -> the detected filename;
///   4. neither -> `None` (no instructions file is materialized).
pub fn resolve_target_filename(
    agent_id: Option<&str>,
    settings: &AppSettings,
    detected: Option<ManagedContextTarget>,
) -> Option<String> {
    agent_id
        .and_then(|aid| settings.agents.iter().find(|a| a.id == aid))
        .map(resolve_instructions_filename)
        .or_else(|| detected.map(|t| t.filename().to_string()))
}

/// Byte limit of the instructions file for one launch, and the agent name to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionsSizeLimit {
    pub agent_label: String,
    pub max_bytes: u32,
}

impl InstructionsSizeLimit {
    /// Warning text when `bytes` is over the limit; `None` when the file fits.
    pub fn exceeded_message(&self, filename: &str, bytes: u64) -> Option<String> {
        let Self {
            agent_label,
            max_bytes,
        } = self;
        if bytes <= u64::from(*max_bytes) {
            return None;
        }
        let excess = bytes - u64::from(*max_bytes);
        Some(format!(
            "{filename} for {agent_label} is {bytes} bytes, {excess} over its \
             {max_bytes}-byte limit. The agent may not read the rest. Shorten its \
             instructions, or change the limit in Settings > Coding Agents."
        ))
    }
}

/// Instructions size limit for a launch: the agent's own positive value, else the
/// verified limit of its kind, else `None`. The kind comes from the executable of the
/// configured command first, because `CodingAgentKind::detect` scans every argument and
/// reads `agy --model claude-x` as Claude; `launched` covers wrappers such as `cmd /c agy`.
pub fn resolve_instructions_size_limit(
    agent_id: Option<&str>,
    settings: &AppSettings,
    launched: Option<CodingAgentKind>,
) -> Option<InstructionsSizeLimit> {
    let agent = agent_id.and_then(|aid| settings.agents.iter().find(|a| a.id == aid));
    let kind = agent
        .and_then(|agent| command_executable_basename(&agent.command))
        .and_then(|stem| CodingAgentKind::detect(&stem, &[]))
        .or(launched);
    let max_bytes = agent
        .and_then(|agent| agent.instructions_max_bytes)
        .filter(|bytes| *bytes > 0)
        .or_else(|| kind.and_then(|kind| kind.profile().instructions_max_bytes))?;
    let agent_label = match agent {
        Some(agent) => agent.label.clone(),
        None => kind?.as_str().to_string(),
    };
    Some(InstructionsSizeLimit {
        agent_label,
        max_bytes,
    })
}

pub use crate::config::instructions_filename::is_safe_instructions_filename;
