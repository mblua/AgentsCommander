//! Profile identity hashing and rendering for raw commands and merged environments.
//! Key items: `raw_merged_profile_env`, `cell_identity`,
//! `canonical_command_text` and `profile_content_hash` (16 hex chars of SHA-256).
//! Pure functions over raw, unexpanded input; it owns no state and does no IO.
//! The real spawn env is built by `merge_env_layers`; drift checks and storage live elsewhere.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::collections::BTreeMap;

use super::compose_effective_command;
use crate::config::command_text::{canonical_command_tokens, profile_hash_preimage};
use crate::config::settings::{AgentConfig, ProfileCellConfig};
use sha2::{Digest, Sha256};

/// RAW (pre-expansion) merged env used for the content hash: the agent's
/// ENABLED env rows overlaid by the cell env (profile-wins), keys folded to
/// uppercase on every OS so a case-only difference does not double-count.
/// Values verbatim.
/// Mirrors `merge_env_layers`' agent-then-profile precedence but stays raw and
/// excludes the generated layer (`CODEX_HOME` isolation etc.), which is derived
/// state, not user config (decision §0.2; see Notes for the accepted limitation).
pub fn raw_merged_profile_env(
    agent: &AgentConfig,
    cell_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    // Keys fold to uppercase on EVERY OS before the overlay, so the
    // profile-wins precedence below is platform-independent. Hash input only; the
    // real spawn env is built by `merge_env_layers` with the platform rule.
    for row in agent.envs.iter().filter(|row| row.enabled) {
        merged.insert(row.key.to_ascii_uppercase(), row.value.clone());
    }
    for (key, value) in cell_env {
        merged.insert(key.to_ascii_uppercase(), value.clone());
    }
    merged
}

/// The identity of one profile cell: the single definition of what a
/// cell's digest is over. The spawn path and later producers/matchers call this.
/// A configured preflight chain appends its frame; an empty chain keeps
/// the legacy `profile_content_hash` bytes.
pub fn cell_identity(agent: &AgentConfig, cell: &ProfileCellConfig) -> String {
    let command = compose_effective_command(&agent.command, &cell.command);
    let env = raw_merged_profile_env(agent, &cell.env);
    match super::preflight::preflight_identity_frame(agent, cell) {
        None => profile_content_hash(&command, &env),
        Some(frame) => {
            let mut buf = profile_hash_preimage(&command, &env);
            buf.push_str(&frame);
            hex16(&buf)
        }
    }
}

/// The canonical command TEXT: executable reduced by
/// `command_token_basename`, arguments lowercased (never path-normalized), each
/// token rendered so `normalize_legacy_agent_command` reads back the same vector.
/// An untokenizable command falls back to its trimmed, whitespace-collapsed text.
pub fn canonical_command_text(command: &str) -> String {
    match canonical_command_tokens(command) {
        Ok(tokens) => tokens
            .iter()
            .map(|token| render_command_token(token))
            .collect::<Vec<_>>()
            .join(" "),
        Err(raw) => raw,
    }
}

/// Inverse of `normalize_legacy_agent_command` for one token.
pub(super) fn render_command_token(token: &str) -> String {
    let bare = !token.is_empty()
        && !token
            .chars()
            .any(|c| c.is_ascii_whitespace() || c == '\'' || c == '"');
    if bare {
        return token.to_string();
    }
    let mut out = String::with_capacity(token.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in token.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', 2 * backslashes + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', 2 * backslashes));
    out.push('"');
    out
}

/// Stable 16-hex content fingerprint for profile drift detection
/// ("loaded != configured"). Hashes the RAW `command` + `env` it is given
/// (placeholders un-expanded); the primitive is agnostic to how those are built.
/// Callers now pass the COMPOSED effective command (agent base + cell
/// params) via `compose_effective_command` and the merged env (agent enabled rows
/// overlaid by the cell, profile-wins) via `raw_merged_profile_env`, so an edit to
/// the base command, cell command, base env, or cell env all flip the hash
/// (SUPERSEDES the original cell-only input). Env keys fold to uppercase on
/// every OS, then are ordered via `BTreeMap`, so a case-only key edit does
/// not false-flag and iteration order is irrelevant. SHA-256 (stable across Rust versions, unlike
/// `DefaultHasher`), truncated to the first 16 hex chars (matches the existing
/// `profile_assignment_fingerprint` 16-hex shape).
/// Canonicalized inside `profile_hash_preimage` (portable across OSes and
/// path shapes); tag `v2`.
pub fn profile_content_hash(command: &str, env: &BTreeMap<String, String>) -> String {
    hex16(&profile_hash_preimage(command, env))
}

/// First 16 hex chars of SHA-256: the single digest rule for cell identities.
fn hex16(buf: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(buf.as_bytes()));
    // Hex is ASCII single-byte; slicing the first 16 chars is char-boundary safe.
    digest[..16].to_string()
}
