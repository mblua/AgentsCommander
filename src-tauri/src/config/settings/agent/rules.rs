//! Pure ordering, env-key, `CODEX_HOME`, backend-image and preflight rules for coding agents.
//! Includes `restore_codex_home_carrier`; excludes file IO, profiles and catalog decoding.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::agent_schema::{AgentBackendConfig, AgentConfig, CodingAgentEnv};
use super::super::schema::AppSettings;
use crate::config::placeholders::AC_PLACEHOLDER_TOKENS;
use crate::pty::backend_kind::SessionBackendKind;
use crate::pty::container_paths::normalize_env_key_for_platform;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

/// #2306 P1 - sort `agents` into their effective order and rewrite every
/// `order` as a unique contiguous `0..n-1` value.
///
/// The sort key is the explicit [`AgentConfig::order`] when present, otherwise
/// the record's original array index; ties break by original array index, which
/// keeps a legacy file without ordinals in its exact vector order and makes the
/// result deterministic for mixed, duplicate and out-of-range ordinals. Records
/// move whole, so ids, labels, profile cells and every other field are
/// untouched. This is the load-side finalize and the only place allowed to
/// re-sort; use [`normalize_agent_order`] on the write side.
pub fn finalize_agent_order(agents: &mut Vec<AgentConfig>) {
    let permutation = agent_order_permutation(agents);
    if permutation
        .iter()
        .enumerate()
        .all(|(position, &index)| position == index)
    {
        normalize_agent_order(agents);
        return;
    }
    let mut slots: Vec<Option<AgentConfig>> =
        std::mem::take(agents).into_iter().map(Some).collect();
    let mut ordered: Vec<AgentConfig> = Vec::with_capacity(slots.len());
    for index in permutation {
        if let Some(agent) = slots[index].take() {
            ordered.push(agent);
        }
    }
    *agents = ordered;
    normalize_agent_order(agents);
}

pub(crate) fn agent_order_permutation(agents: &[AgentConfig]) -> Vec<usize> {
    let mut keyed: Vec<(u64, usize)> = agents
        .iter()
        .enumerate()
        .map(|(index, agent)| (agent.order.map_or(index as u64, u64::from), index))
        .collect();
    // The original index is part of the key, so the order is total and the
    // sort outcome does not depend on the sort implementation being stable.
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, index)| index).collect()
}

/// #2306 P1 - write-side normalizer: renumber `agents` in current vector order
/// as contiguous `0..n-1`.
///
/// It never sorts, so stale numeric values cannot resurrect an old order;
/// idempotent. Call it immediately before a write when the in-memory vector is
/// already the effective order.
pub fn normalize_agent_order(agents: &mut [AgentConfig]) {
    for (position, agent) in agents.iter_mut().enumerate() {
        agent.order = Some(position as u32);
    }
}

pub fn is_codex_home_key(key: &str) -> bool {
    normalize_env_key_for_platform(key) == normalize_env_key_for_platform("CODEX_HOME")
}

/// True for opencode's config-dir env key. Analogous to [`is_codex_home_key`];
/// the launch path uses it to auto-create the resolved `OPENCODE_CONFIG_DIR`
/// before spawn (opencode does not create that dir itself and exits 1 if it is
/// missing). Case-insensitive on Windows via `normalize_env_key_for_platform`.
pub fn is_opencode_config_dir_key(key: &str) -> bool {
    normalize_env_key_for_platform(key) == normalize_env_key_for_platform("OPENCODE_CONFIG_DIR")
}

pub fn is_reserved_env_key(key: &str) -> bool {
    let normalized = normalize_env_key_for_platform(key);
    let ac_prefix = normalize_env_key_for_platform("AGENTSCOMMANDER_");
    normalized.starts_with(&ac_prefix)
        || normalized == normalize_env_key_for_platform("AC_REAL_GIT")
        || normalized == normalize_env_key_for_platform("TERM")
        || normalized == normalize_env_key_for_platform("GIT_CEILING_DIRECTORIES")
        || normalized == normalize_env_key_for_platform("PATH")
        || normalized == normalize_env_key_for_platform("PATHEXT")
}

pub fn validate_user_env_key(key: &str, context: &str) -> Result<(), String> {
    if key.trim() != key {
        return Err(format!(
            "{context}: env key must not have leading or trailing whitespace"
        ));
    }
    if key.is_empty() {
        return Err(format!("{context}: env key must not be empty"));
    }
    if key.contains('=') {
        return Err(format!("{context}: env key '{key}' must not contain '='"));
    }
    if key.contains('\0') || key.contains('\n') || key.contains('\r') {
        return Err(format!(
            "{context}: env key '{key}' must not contain NUL or newline characters"
        ));
    }
    if is_reserved_env_key(key) {
        return Err(format!(
            "{context}: env key '{key}' is reserved by AgentsCommander"
        ));
    }
    Ok(())
}

pub(crate) fn validate_codex_home_basic<'a>(
    value: &'a str,
    context: &str,
) -> Result<&'a str, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{context}: CODEX_HOME must not be empty"));
    }
    if trimmed.contains('\0') || trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(format!(
            "{context}: CODEX_HOME must not contain NUL or newline characters"
        ));
    }
    Ok(trimmed)
}

pub fn validate_codex_home_template_value(value: &str, context: &str) -> Result<(), String> {
    let trimmed = validate_codex_home_basic(value, context)?;

    // Accept when the value's COMPLETE LEADING path segment is a known token.
    // Do NOT pick "first token contained anywhere" (it would name the wrong token
    // for a value that starts with one token but mentions another later; #576 R1 F3).
    let starts_with_token = AC_PLACEHOLDER_TOKENS.iter().any(|&token| {
        trimmed == token
            || trimmed.starts_with(&format!("{token}/"))
            || trimmed.starts_with(&format!("{token}\\"))
    });
    if starts_with_token {
        // Leading segment OK; the remainder scanner rejects any unknown %marker%
        // (and skips known tokens that appear later in the path).
        reject_unknown_codex_home_template_markers(trimmed, context)?;
        return Ok(());
    }

    // No valid leading token. If a known token still appears anywhere, the leading
    // segment is wrong: report the "complete path segment" error naming that token.
    if let Some(&token) = AC_PLACEHOLDER_TOKENS
        .iter()
        .find(|&&token| trimmed.contains(token))
    {
        return Err(format!(
            "{context}: CODEX_HOME template must start with {token} as a complete path segment"
        ));
    }

    // No token at all: must already be a literal absolute path.
    reject_unknown_codex_home_template_markers(trimmed, context)?;
    validate_expanded_codex_home_value(trimmed, context).map(|_| ())
}

pub fn validate_expanded_codex_home_value(value: &str, context: &str) -> Result<PathBuf, String> {
    let trimmed = validate_codex_home_basic(value, context)?;
    crate::config::placeholders::reject_unexpanded_markers(trimmed, context, true)?;
    if trimmed.contains('$') || trimmed.contains('%') {
        return Err(format!(
            "{context}: CODEX_HOME must be an absolute literal path without variable markers"
        ));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(format!("{context}: CODEX_HOME must be an absolute path"));
    }
    Ok(path)
}

pub(crate) fn reject_unknown_codex_home_template_markers(
    value: &str,
    context: &str,
) -> Result<(), String> {
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        rest = &rest[start..];
        if let Some(&token) = AC_PLACEHOLDER_TOKENS
            .iter()
            .find(|&&token| rest.starts_with(token))
        {
            rest = &rest[token.len()..];
            continue;
        }
        if let Some(end) = rest[1..].find('%') {
            let marker = &rest[..end + 2];
            return Err(format!(
                "{context}: CODEX_HOME contains unknown placeholder {marker}"
            ));
        }
        break;
    }
    Ok(())
}

pub(crate) fn validate_env_map(
    env: &BTreeMap<String, String>,
    context: &str,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (key, value) in env {
        validate_user_env_key(key, context)?;
        let normalized = normalize_env_key_for_platform(key);
        if !seen.insert(normalized) {
            return Err(format!("{context}: duplicate env key '{key}'"));
        }
        if is_codex_home_key(key) {
            validate_codex_home_template_value(value, context)?;
        }
    }
    Ok(())
}

pub(crate) fn validate_env_rows(rows: &[CodingAgentEnv], context: &str) -> Result<(), String> {
    let mut seen = HashSet::new();
    for row in rows.iter().filter(|row| row.enabled) {
        validate_user_env_key(&row.key, context)?;
        let normalized = normalize_env_key_for_platform(&row.key);
        if !seen.insert(normalized) {
            return Err(format!("{context}: duplicate env key '{}'", row.key));
        }
        if is_codex_home_key(&row.key) {
            validate_codex_home_template_value(&row.value, context)?;
        }
    }
    Ok(())
}

pub fn normalize_container_image_input(value: &str, context: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{context} must not be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{context} must not start with '-'"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn normalize_agent_backend_config(
    backend: &mut AgentBackendConfig,
    context: &str,
) -> Result<(), String> {
    if backend.kind == SessionBackendKind::LocalProcess {
        backend.image = None;
        return Ok(());
    }

    let Some(raw_image) = backend.image.take() else {
        return Ok(());
    };
    let trimmed = raw_image.trim();
    if trimmed.is_empty() {
        backend.image = None;
        return Ok(());
    }
    backend.image = Some(normalize_container_image_input(trimmed, context)?);
    Ok(())
}

pub(crate) fn normalize_agent_backend_configs(settings: &mut AppSettings) -> Result<(), String> {
    for agent in &mut settings.agents {
        normalize_agent_backend_config(
            &mut agent.backend,
            &format!("Agent \"{}\" container image", agent.label),
        )?;
    }
    Ok(())
}

/// Validate stored seconds without resolving the later execution default.
pub fn validate_preflight_timeout_seconds(value: Option<u32>) -> Result<(), String> {
    if value == Some(0) {
        Err("preflightTimeoutSeconds must be at least 1 second".to_string())
    } else {
        Ok(())
    }
}

pub fn validate_preflight_timeouts(settings: &AppSettings) -> Result<(), String> {
    for agent in &settings.agents {
        validate_preflight_timeout_seconds(agent.preflight_timeout_seconds)
            .map_err(|error| format!("Agent '{}' {error}", agent.id))?;
    }
    for (agent_id, cells) in &settings.coding_agent_profiles.profiles_by_agent {
        for (letter, cell) in cells {
            validate_preflight_timeout_seconds(cell.preflight_timeout_seconds)
                .map_err(|error| format!("Agent '{agent_id}' profile '{letter}' {error}"))?;
        }
    }
    Ok(())
}

/// Restore only the backend-owned carrier; ordinary profile edits still apply.
/// Absence in the physical base removes a forged client/overlay carrier.
pub(crate) fn restore_codex_home_carrier(
    out: &mut Map<String, Value>,
    base_profiles: Option<&Value>,
) {
    const KEY: &str = "codexHomeKeyByAgent";
    let carrier = base_profiles
        .and_then(Value::as_object)
        .and_then(|profiles| profiles.get(KEY));
    if carrier.is_some() {
        out.entry("codingAgentProfiles")
            .or_insert_with(|| Value::Object(Map::new()));
    }
    if let Some(profiles) = out
        .get_mut("codingAgentProfiles")
        .and_then(Value::as_object_mut)
    {
        match carrier {
            Some(value) => {
                profiles.insert(KEY.to_string(), value.clone());
            }
            None => {
                profiles.remove(KEY);
            }
        }
    }
}
