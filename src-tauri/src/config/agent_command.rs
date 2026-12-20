//! Builds the command that launches a configured coding agent.
//! `resolve_agent_spawn_command` resolves the profile, expands AC placeholders, merges agent,
//! profile and generated env, picks `CODEX_HOME`, and returns an `AgentSpawnCommand`.
//! `prepare_agent_spawn_command` does the only disk work: it creates an isolated `CODEX_HOME`
//! and, best-effort, an opencode `OPENCODE_CONFIG_DIR`.
//! Also holds command tokenizing (`normalize_legacy_agent_command`) and `resolve_program`.
//! It does not spawn the PTY or run the config-folder seed copy; the session layer does.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::config::coding_agent_profiles::{
    resolve_profile, ProfileResolution, ProfileResolutionRequest,
};
use crate::config::instance_artifacts::CODEX_HOME_DIR_NAME;
use crate::config::placeholders::{
    ac_placeholder_error, expand_placeholders, expand_placeholders_in_args,
    placeholder_context_for_launch_root, reject_unexpanded_markers, value_contains_ac_placeholder,
    PlaceholderContext,
};
use crate::config::settings::{
    is_codex_home_key, is_opencode_config_dir_key, normalize_env_key_for_platform,
    validate_expanded_codex_home_value, validate_user_env_key, AgentBackendConfig, AgentConfig,
    AppSettings,
};
pub(crate) use crate::path_utils::executable_basename;
use crate::session::profile::CodingAgentKind;

mod instructions;
mod matching;
mod preflight;
mod profile_hash;
mod seed_candidates;
mod seed_warning;
mod spawn_stamp;

/// Compares folder names to warn about a missing, mismatched or overwritten config directory.
/// This heuristic only logs a warning and never blocks launch.
pub fn compute_config_dir_warning(
    dest: &Path,
    shell: &str,
    shell_args: &[String],
    agent_env: &BTreeMap<String, String>,
    profile_env: &BTreeMap<String, String>,
    effective_codex_home: Option<&Path>,
) -> Option<String> {
    let key = match CodingAgentKind::detect(shell, shell_args) {
        Some(CodingAgentKind::Claude) => "CLAUDE_CONFIG_DIR",
        Some(CodingAgentKind::Codex) => "CODEX_HOME",
        Some(CodingAgentKind::Antigravity | CodingAgentKind::Pi | CodingAgentKind::Muse) => {
            return None
        }
        None if command_runs_opencode(shell, shell_args) => "OPENCODE_CONFIG_DIR",
        None => return None,
    };
    self::seed_warning::warning_for_key(key, dest, agent_env, profile_env, effective_codex_home)
}

pub use preflight::{
    configured_preflight, preflight_identity_frame, resolve_preflight_stages, PreflightStage,
    PreflightStageSource, DEFAULT_PREFLIGHT_TIMEOUT_SECONDS,
};

pub use instructions::{
    default_instructions_filename_for_command, is_safe_instructions_filename,
    managed_instructions_filenames, resolve_instructions_filename, resolve_target_filename,
};
#[cfg(test)]
use matching::resolve_portable_reference_logged;
pub use matching::{
    resolve_portable_reference, AgentMatch, MatchOutcome, MatchTier, StoredReference,
};
pub(crate) use profile_hash::profile_hash_preimage;
#[cfg(test)]
use profile_hash::render_command_token;
pub use profile_hash::{
    canonical_command_text, cell_identity, compose_effective_command, profile_content_hash,
    raw_merged_profile_env,
};

pub(crate) fn resolve_configured_agent_spawn_for_cwd(
    settings: &AppSettings,
    agent_id: &str,
    cwd: &str,
    requested_profile: Option<&str>,
    requested_profile_authoritative: bool,
) -> Result<Option<AgentSpawnCommand>, String> {
    // #2716 (B3, option C): the agents layer could not be read, so the list is not
    // the user's; refuse rather than fall through to a plain terminal.
    if let Some(path) = settings.agents_layer.unreadable_path() {
        return Err(crate::config::settings::agents_unreadable_session_error(
            path,
        ));
    }
    if !settings.agents.iter().any(|agent| agent.id == agent_id) {
        return Ok(None);
    }
    let cwd = crate::path_utils::normalize_windows_verbatim_path(cwd);
    crate::config::agent_command::resolve_agent_spawn_command(
        settings,
        agent_id,
        Some(std::path::Path::new(&cwd)),
        requested_profile,
        requested_profile_authoritative,
    )
    .map(Some)
}

pub(crate) fn build_configured_agent_spawn_for_cwd(
    settings: &AppSettings,
    agent_id: &str,
    cwd: &str,
    requested_profile: Option<&str>,
) -> Result<Option<AgentSpawnCommand>, String> {
    // #2716 (B3, option C): the same refusal as the resolver above; each builder
    // carries its own, so no entry point can reach a spawn past either one.
    if let Some(path) = settings.agents_layer.unreadable_path() {
        return Err(crate::config::settings::agents_unreadable_session_error(
            path,
        ));
    }
    if !settings.agents.iter().any(|agent| agent.id == agent_id) {
        return Ok(None);
    }
    let cwd = crate::path_utils::normalize_windows_verbatim_path(cwd);
    crate::config::agent_command::build_agent_spawn_command(
        settings,
        agent_id,
        Some(std::path::Path::new(&cwd)),
        requested_profile,
    )
    .map(Some)
}

/// #1551 - true when `token` is a bare program name (no path separator, not absolute):
/// the only form resolved through PATH, and the only form the version probe executes.
pub fn is_bare_program_token(token: &str) -> bool {
    !(token.contains('/') || token.contains('\\') || Path::new(token).is_absolute())
}

/// #1551 - resolve a program token to a file. Lifted byte-equivalently from the
/// `resolve_token_to_file` helper that `commands::session` used for the claude token:
/// explicit path (separator or absolute) -> Some iff it is a file, never consulting
/// PATH; bare name -> `which::which_in` (plus PATHEXT on Windows, so npm `.cmd`
/// shims resolve). #2589 - bare names are searched in
/// `agent_path::effective_search_path`: the inherited PATH first, then the user
/// bin dirs a GUI launch leaves out.
pub fn resolve_program(token: &str) -> Option<PathBuf> {
    resolve_program_in(token, &crate::config::agent_path::effective_search_path())
}

/// #2589 - `resolve_program` against an explicit search path.
pub fn resolve_program_in(token: &str, search_path: &OsStr) -> Option<PathBuf> {
    let p = Path::new(token);
    if !is_bare_program_token(token) {
        return if crate::filesystem::directories::agent_program_is_file(p) {
            Some(p.to_path_buf())
        } else {
            None
        };
    }
    which::which_in(
        token,
        Some(search_path),
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    )
    .ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedAgentCommand {
    pub shell: String,
    pub shell_args: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgentSpawnCommand {
    pub shell: String,
    pub shell_args: Vec<String>,
    pub agent_env: BTreeMap<String, String>,
    pub profile_env: BTreeMap<String, String>,
    pub generated_env: BTreeMap<String, String>,
    pub child_env: Vec<(String, String)>,
    pub env_remove_keys: Vec<String>,
    pub effective_codex_home: Option<PathBuf>,
    pub profile_resolution: ProfileResolution,
    /// 16-hex SHA-256 of the effective resolved cell's RAW command + env
    /// (#592). Drift detector only; positional identity stays the locator.
    pub profile_content_hash: String,
    pub trusted_agent_id: String,
    pub trusted_agent_label: String,
    pub backend: AgentBackendConfig,
    /// Filesystem preparation deferred until immediately before spawn. This is
    /// private so callers cannot fabricate or mutate the resolution contract.
    isolated_codex_home_to_prepare: Option<PathBuf>,
    /// #598 - resolved config-folder seed (pure path math; executed at the
    /// session chokepoint, never here). `None` when the agent has no active seed
    /// or the launch root is not an AC replica/root-agent.
    pub seed: Option<crate::config::config_seed::ResolvedConfigSeed>,
    /// #3516 - ordered preflight stages (0-2). `Err` carries an invalid saved
    /// preflight; spawn resolution itself never fails because of it.
    pub preflight_stages: Result<Vec<PreflightStage>, String>,
    /// #2434 - the #2451 `matchTier` carrier value (`MatchTier::as_wire_str`).
    /// `None` unless a restart resolved a reference through the matcher.
    pub match_tier: Option<String>,
    /// #2434 - the #2451 `originalProfileLetter` carrier value.
    pub original_profile_letter: Option<String>,
}

impl AgentSpawnCommand {
    pub fn effective_child_env(&self) -> Vec<(String, String)> {
        self.child_env
            .iter()
            .filter(|(key, _)| {
                !self
                    .env_remove_keys
                    .iter()
                    .any(|remove| env_key_matches_platform(remove, key))
            })
            .cloned()
            .collect()
    }

    pub fn effective_env_value(&self, key: &str) -> Option<&str> {
        let wanted = normalize_env_key_for_platform(key);
        self.child_env
            .iter()
            .rev()
            .filter(|(candidate, _)| {
                !self
                    .env_remove_keys
                    .iter()
                    .any(|remove| env_key_matches_platform(remove, candidate))
            })
            .find(|(candidate, _)| normalize_env_key_for_platform(candidate) == wanted)
            .map(|(_, value)| value.as_str())
    }
}

fn env_key_matches_platform(left: &str, right: &str) -> bool {
    normalize_env_key_for_platform(left) == normalize_env_key_for_platform(right)
}

pub fn normalize_legacy_agent_command(command: &str) -> Result<NormalizedAgentCommand, String> {
    let input = command.trim_matches(|c: char| c.is_ascii_whitespace());
    if input.is_empty() {
        return Err("agent command is empty".to_string());
    }

    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut token_started = false;

    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(q), '\\') => {
                let mut slash_count = 1;
                while matches!(chars.peek(), Some('\\')) {
                    slash_count += 1;
                    chars.next();
                }
                if chars.peek().copied() == Some(q) {
                    current.extend(std::iter::repeat_n('\\', slash_count / 2));
                    if slash_count % 2 == 1 {
                        current.push(q);
                        chars.next();
                    } else {
                        quote = None;
                        chars.next();
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', slash_count));
                }
                token_started = true;
            }
            (Some(q), c) if c == q => {
                quote = None;
                token_started = true;
            }
            (Some(_), c) => {
                current.push(c);
                token_started = true;
            }
            (None, '\'' | '"') => {
                quote = Some(ch);
                token_started = true;
            }
            (None, c) if c.is_ascii_whitespace() => {
                if token_started {
                    tokens.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            (None, c) => {
                current.push(c);
                token_started = true;
            }
        }
    }

    if let Some(q) = quote {
        return Err(format!(
            "unclosed {} quote",
            if q == '"' { "double" } else { "single" }
        ));
    }

    if token_started {
        tokens.push(current);
    }

    let Some((shell, args)) = tokens.split_first() else {
        return Err("agent command is empty".to_string());
    };
    if shell.is_empty() {
        return Err("agent executable is empty".to_string());
    }

    Ok(NormalizedAgentCommand {
        shell: shell.clone(),
        shell_args: args.to_vec(),
    })
}

// ---------------------------------------------------------------------------
// #529 - per-coding-agent instructions filename (written to the agent root at
// launch; content is the same AC context + Role.md AC already generates).
// ---------------------------------------------------------------------------

pub fn stringify_agent_command_tokens(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| stringify_agent_command_token(token))
        .collect::<Vec<_>>()
        .join(" ")
}

fn stringify_agent_command_token(token: &str) -> String {
    if token.is_empty() {
        return "\"\"".to_string();
    }
    if !token
        .chars()
        .any(|ch| ch.is_ascii_whitespace() || ch == '"' || ch == '\'')
    {
        return token.to_string();
    }
    let mut out = String::with_capacity(token.len() + 2);
    out.push('"');
    let mut slash_count = 0;
    for ch in token.chars() {
        if ch == '\\' {
            slash_count += 1;
            continue;
        }
        if ch == '"' {
            out.extend(std::iter::repeat_n('\\', slash_count * 2 + 1));
            out.push(ch);
            slash_count = 0;
            continue;
        }
        out.extend(std::iter::repeat_n('\\', slash_count));
        slash_count = 0;
        out.push(ch);
    }
    out.extend(std::iter::repeat_n('\\', slash_count * 2));
    out.push('"');
    out
}

/// Lowercased final path component WITH its extension (unlike
/// [`executable_basename`], which strips the last extension via `file_stem`).
/// Used by the opencode arg-scan to match exact executable forms and reject
/// look-alikes such as `opencode.md`.
fn executable_filename(s: &str) -> String {
    std::path::Path::new(s)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(s)
        .to_lowercase()
}

fn collect_agent_env(
    agent: &AgentConfig,
    placeholder_context: Option<&PlaceholderContext>,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for row in agent.envs.iter().filter(|row| row.enabled) {
        let context = format!("Agent '{}' env settings", agent.label);
        validate_user_env_key(&row.key, &context)?;
        let normalized = normalize_env_key_for_platform(&row.key);
        if let Some(previous) = seen.insert(normalized, row.key.clone()) {
            return Err(format!(
                "{}: duplicate env keys '{}' and '{}'",
                context, previous, row.key
            ));
        }
        let strict_path = is_codex_home_key(&row.key);
        let value = expand_runtime_value(&row.value, placeholder_context, &context, strict_path)?;
        if strict_path {
            validate_expanded_codex_home_value(&value, &context)?;
        }
        out.insert(row.key.clone(), value);
    }
    Ok(out)
}

fn collect_profile_env(
    agent_id: &str,
    profile: &str,
    env: &BTreeMap<String, String>,
    placeholder_context: Option<&PlaceholderContext>,
) -> Result<BTreeMap<String, String>, String> {
    let context = format!("Profile '{agent_id}:{profile}' env settings");
    let mut out = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for (key, value) in env {
        validate_user_env_key(key, &context)?;
        let normalized = normalize_env_key_for_platform(key);
        if let Some(previous) = seen.insert(normalized, key.clone()) {
            return Err(format!(
                "{context}: duplicate env keys '{previous}' and '{key}'"
            ));
        }
        let strict_path = is_codex_home_key(key);
        let value = expand_runtime_value(value, placeholder_context, &context, strict_path)?;
        if strict_path {
            validate_expanded_codex_home_value(&value, &context)?;
        }
        out.insert(key.clone(), value);
    }
    Ok(out)
}

fn expand_runtime_value(
    value: &str,
    placeholder_context: Option<&PlaceholderContext>,
    context: &str,
    strict_path_value: bool,
) -> Result<String, String> {
    match placeholder_context {
        Some(context_obj) => {
            let expanded = expand_placeholders(value, context_obj)?;
            reject_unexpanded_markers(&expanded, context, strict_path_value)?;
            Ok(expanded)
        }
        None => {
            if value_contains_ac_placeholder(value) {
                return Err(ac_placeholder_error().to_string());
            }
            reject_unexpanded_markers(value, context, strict_path_value)?;
            Ok(value.to_string())
        }
    }
}

fn find_env_value<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a String> {
    let wanted = normalize_env_key_for_platform(key);
    env.iter()
        .find(|(candidate, _)| normalize_env_key_for_platform(candidate) == wanted)
        .map(|(_, value)| value)
}

fn sanitize_codex_home_id(agent_id: &str) -> String {
    let sanitized: String = agent_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches('-');
    if trimmed.is_empty() {
        "codex".to_string()
    } else {
        trimmed.to_string()
    }
}

struct ComputedCodexHome {
    generated_env: BTreeMap<String, String>,
    effective_codex_home: Option<PathBuf>,
    env_remove_keys: Vec<String>,
    isolated_home_to_prepare: Option<PathBuf>,
}

fn compute_codex_home(
    agent: &AgentConfig,
    home_key: Option<&str>,
    shell: &str,
    shell_args: &[String],
    agent_env: &BTreeMap<String, String>,
    profile_env: &BTreeMap<String, String>,
) -> Result<ComputedCodexHome, String> {
    let mut generated_env = BTreeMap::new();
    let mut env_remove_keys = Vec::new();
    let agent_kind = CodingAgentKind::detect(shell, shell_args);
    if agent_kind != Some(CodingAgentKind::Codex) && executable_basename(shell) != "codex" {
        return Ok(ComputedCodexHome {
            generated_env,
            effective_codex_home: None,
            env_remove_keys,
            isolated_home_to_prepare: None,
        });
    }

    if agent.isolated_home {
        let leaf = match home_key {
            Some(key)
                if !key.is_empty()
                    && key.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || byte == b'-'
                            || byte == b'_'
                    }) =>
            {
                key.to_string()
            }
            Some(_) => {
                return Err(format!(
                    "Invalid isolated Codex HOME key for '{}'",
                    agent.id
                ))
            }
            None => sanitize_codex_home_id(&agent.id),
        };
        let config_dir = crate::config::config_dir()
            .ok_or_else(|| "Could not determine config directory for CODEX_HOME".to_string())?;
        let home = config_dir.join(CODEX_HOME_DIR_NAME).join(leaf);
        generated_env.insert("CODEX_HOME".to_string(), home.to_string_lossy().to_string());
        return Ok(ComputedCodexHome {
            generated_env,
            effective_codex_home: Some(home.clone()),
            env_remove_keys,
            isolated_home_to_prepare: Some(home),
        });
    }

    if let Some(value) = find_env_value(profile_env, "CODEX_HOME") {
        let path = validate_expanded_codex_home_value(value, "Profile CODEX_HOME")?;
        return Ok(ComputedCodexHome {
            generated_env,
            effective_codex_home: Some(path),
            env_remove_keys,
            isolated_home_to_prepare: None,
        });
    }
    if let Some(value) = find_env_value(agent_env, "CODEX_HOME") {
        let path = validate_expanded_codex_home_value(value, "Agent CODEX_HOME")?;
        return Ok(ComputedCodexHome {
            generated_env,
            effective_codex_home: Some(path),
            env_remove_keys,
            isolated_home_to_prepare: None,
        });
    }
    if let Ok(value) = std::env::var("CODEX_HOME") {
        match validate_expanded_codex_home_value(&value, "Inherited CODEX_HOME") {
            Ok(path) => {
                return Ok(ComputedCodexHome {
                    generated_env,
                    effective_codex_home: Some(path),
                    env_remove_keys,
                    isolated_home_to_prepare: None,
                })
            }
            Err(e) => {
                log::warn!("[codex-home] {e}. Removing inherited CODEX_HOME for child.");
                env_remove_keys.push("CODEX_HOME".to_string());
            }
        }
    }

    Ok(ComputedCodexHome {
        generated_env,
        effective_codex_home: None,
        env_remove_keys,
        isolated_home_to_prepare: None,
    })
}

/// Outcome of [`ensure_opencode_config_dir`]. Returned for unit testing; the
/// launch path ignores it (the operation is best-effort, see the fn docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpencodeConfigDirOutcome {
    /// Command does not run opencode, or no `OPENCODE_CONFIG_DIR` is set, or the
    /// value is not an absolute path: nothing was created.
    Skipped,
    /// `create_dir_all` succeeded (dir created, or already existed).
    Ensured,
    /// `create_dir_all` failed; the launch proceeds anyway (warning logged).
    Failed,
}

/// Executable `file_name` forms that count as opencode when found among the
/// command ARGS. The bare `opencode` covers the `cmd /c opencode` wrapper; the
/// `.exe`/`.cmd`/`.bat` forms cover a direct path or an npm-style shim.
const OPENCODE_ARG_FORMS: [&str; 4] = ["opencode", "opencode.exe", "opencode.cmd", "opencode.bat"];

/// True when the launch command runs opencode, matched by executable name.
/// There is no `CodingAgentKind::OpenCode` (the closed enum covers Claude,
/// Codex, Antigravity, and Pi, but `detect` does not know opencode), so this mirrors the
/// `executable_basename(shell) == "codex"` fallback in [`compute_codex_home`].
///
/// The `shell` (the program being launched) is matched on `file_stem`, like the
/// codex fallback: an `opencode.exe`/`.cmd` shell still resolves to `opencode`.
/// Args are scanned with a tighter rule: the token `file_name` (extension kept)
/// must be one of [`OPENCODE_ARG_FORMS`]. This still recognizes a
/// `cmd /c opencode` wrapper, but does NOT mistake a non-opencode agent whose
/// command merely references an `opencode.md` (or `.json`) file for an opencode
/// launch (a `file_stem` match would, since `file_stem("opencode.md")` is
/// `opencode`). An arg cannot be a bare-stem executable the way a shell can, so
/// the extension carries real signal here.
///
/// `pub(crate)` so the config-directory warning can reuse it (#598).
pub(crate) fn command_runs_opencode(shell: &str, shell_args: &[String]) -> bool {
    if executable_basename(shell) == "opencode" {
        return true;
    }
    shell_args
        .iter()
        .flat_map(|arg| arg.split_whitespace())
        .any(|token| OPENCODE_ARG_FORMS.contains(&executable_filename(token).as_str()))
}

/// Resolved `OPENCODE_CONFIG_DIR` value with profile-over-agent precedence,
/// mirroring `merge_env_layers` (`generated_env` never carries this key).
fn find_opencode_config_dir<'a>(
    agent_env: &'a BTreeMap<String, String>,
    profile_env: &'a BTreeMap<String, String>,
) -> Option<&'a String> {
    profile_env
        .iter()
        .find(|(key, _)| is_opencode_config_dir_key(key))
        .or_else(|| {
            agent_env
                .iter()
                .find(|(key, _)| is_opencode_config_dir_key(key))
        })
        .map(|(_, value)| value)
}

/// #576 follow-up: opencode does not create its `OPENCODE_CONFIG_DIR`; at
/// startup it writes a managed `.gitignore` into that dir and exits 1 if the dir
/// is missing (ENOENT on the parent). When the launch runs opencode and the
/// resolved (post-expansion) `OPENCODE_CONFIG_DIR` is an absolute path, create
/// it up front so the child can start.
///
/// This mirrors the `create_dir_all` precedent in [`compute_codex_home`], with
/// one deliberate difference: it is BEST-EFFORT. A `create_dir_all` failure is
/// logged and the launch proceeds (opencode will surface its own error), so a
/// transient failure never blocks a spawn, unlike the AC-owned isolated codex
/// home which aborts. A non-absolute value (relative, empty, or otherwise not a
/// real path) is skipped, never created.
///
/// Scope: only the agent and profile env layers are inspected (the AC-managed,
/// config-driven sources, same precedence as `compute_codex_home`). An
/// `OPENCODE_CONFIG_DIR` that AC merely inherits from its own ambient
/// environment is intentionally NOT created here: AC does not own that value,
/// and the bug this targets comes from AC-configured replica-local paths.
fn ensure_opencode_config_dir(
    shell: &str,
    shell_args: &[String],
    agent_env: &BTreeMap<String, String>,
    profile_env: &BTreeMap<String, String>,
) -> OpencodeConfigDirOutcome {
    if !command_runs_opencode(shell, shell_args) {
        return OpencodeConfigDirOutcome::Skipped;
    }
    let Some(value) = find_opencode_config_dir(agent_env, profile_env) else {
        return OpencodeConfigDirOutcome::Skipped;
    };
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        log::debug!(
            "[opencode] OPENCODE_CONFIG_DIR '{value}' is not an absolute path; not creating it."
        );
        return OpencodeConfigDirOutcome::Skipped;
    }
    match crate::filesystem::agent_command::ensure_opencode_config_directory(&path) {
        Ok(()) => {
            log::info!(
                "[opencode] Ensured OPENCODE_CONFIG_DIR '{}'",
                path.display()
            );
            OpencodeConfigDirOutcome::Ensured
        }
        Err(e) => {
            log::warn!(
                "[opencode] Failed to create OPENCODE_CONFIG_DIR '{}': {}. Launching anyway.",
                path.display(),
                e
            );
            OpencodeConfigDirOutcome::Failed
        }
    }
}

fn merge_env_layers(layers: &[&BTreeMap<String, String>]) -> Vec<(String, String)> {
    let mut by_normalized: BTreeMap<String, (String, String)> = BTreeMap::new();
    for layer in layers {
        for (key, value) in *layer {
            by_normalized.insert(
                normalize_env_key_for_platform(key),
                (key.clone(), value.clone()),
            );
        }
    }
    by_normalized.into_values().collect()
}

fn normalize_launch_path_for_spawn(launch_path: Option<&Path>) -> Option<PathBuf> {
    launch_path.map(crate::path_utils::normalize_windows_verbatim_path_buf)
}

fn resolve_spawn_command_placeholders(
    agent: &AgentConfig,
    profile_resolution: &ProfileResolution,
    effective_command: &str,
    launch_path: Option<&Path>,
    seed_active: bool,
) -> Result<(NormalizedAgentCommand, Option<PlaceholderContext>), String> {
    let normalized = normalize_legacy_agent_command(effective_command).map_err(|e| {
        format!(
            "Invalid profile command for '{}:{}': {}. command={:?}",
            agent.id, profile_resolution.effective_profile, e, effective_command
        )
    })?;
    let mut command_tokens = Vec::with_capacity(normalized.shell_args.len() + 1);
    command_tokens.push(normalized.shell);
    command_tokens.extend(normalized.shell_args);
    let needs_placeholder_context = command_tokens
        .iter()
        .any(|value| value_contains_ac_placeholder(value))
        || agent
            .envs
            .iter()
            .filter(|row| row.enabled)
            .any(|row| value_contains_ac_placeholder(&row.value))
        || profile_resolution
            .cell
            .env
            .values()
            .any(|value| value_contains_ac_placeholder(value))
        // #598: an active seed needs the placeholder context (for the dest, the
        // tier candidates, and content substitution). The `launch_path.is_some()`
        // guard keeps a configured seed from turning a no-path build (e.g.
        // prevalidation) into a hard error at the `?` below.
        || (seed_active && launch_path.is_some());
    let placeholder_context = if needs_placeholder_context {
        Some(
            launch_path
                .ok_or_else(|| ac_placeholder_error().to_string())
                .and_then(placeholder_context_for_launch_root)?,
        )
    } else {
        None
    };
    let expanded_command_tokens = if let Some(context) = placeholder_context.as_ref() {
        expand_placeholders_in_args(&command_tokens, context)?
    } else {
        for token in &command_tokens {
            reject_unexpanded_markers(token, "Agent command", false)?;
        }
        command_tokens
    };
    let Some((shell, shell_args)) = expanded_command_tokens.split_first() else {
        return Err("agent command is empty".to_string());
    };
    let shell = shell.clone();
    let shell_args = shell_args.to_vec();
    Ok((
        NormalizedAgentCommand { shell, shell_args },
        placeholder_context,
    ))
}

// #598 - resolve the config-folder seed. Pure path math plus a log-only
// warning string; NO filesystem is touched here. The destructive copy runs
// later at the single session chokepoint (create_session_inner).
fn resolve_spawn_config_seed(
    seed_choice: Option<&crate::config::settings::ConfigSeedConfig>,
    effective_profile: &str,
    placeholder_context: Option<&PlaceholderContext>,
    command: &NormalizedAgentCommand,
    agent_env: &BTreeMap<String, String>,
    profile_env: &BTreeMap<String, String>,
    effective_codex_home: Option<&Path>,
) -> Option<crate::config::config_seed::ResolvedConfigSeed> {
    let cfg = seed_choice?;
    // #2162: the host OS token drives the `.<os>` refinement of every tier.
    let os_token = crate::config::config_seed::host_os_token();
    let mut resolved = crate::config::config_seed::resolve_config_seed(
        &cfg.dest,
        effective_profile,
        placeholder_context,
        os_token,
    );
    if let Some(r) = resolved.as_mut() {
        seed_candidates::append_catalog_defaults(
            &cfg.dest,
            placeholder_context,
            os_token,
            &mut r.candidates,
        );
        r.config_dir_warning = compute_config_dir_warning(
            &r.dest,
            &command.shell,
            &command.shell_args,
            agent_env,
            profile_env,
            effective_codex_home,
        );
    }
    resolved
}

pub(crate) fn resolve_agent_spawn_command(
    settings: &AppSettings,
    agent_id: &str,
    launch_path: Option<&Path>,
    requested_profile: Option<&str>,
    requested_profile_authoritative: bool,
) -> Result<AgentSpawnCommand, String> {
    let normalized_launch_path = normalize_launch_path_for_spawn(launch_path);
    let launch_path = normalized_launch_path.as_deref();
    let agent = settings
        .agents
        .iter()
        .find(|agent| agent.id == agent_id)
        .ok_or_else(|| format!("Agent '{agent_id}' is not configured"))?;
    let profile_resolution = resolve_profile(
        settings,
        ProfileResolutionRequest {
            coding_agent_id: &agent.id,
            launch_path,
            agent_matrix_name: None,
            requested_profile,
            requested_profile_authoritative,
        },
    );
    for warning in &profile_resolution.warnings {
        log::warn!("[profiles] {warning}");
    }

    // #598 - active config-folder seed for this agent (resolved below).
    // `is_active` = enabled AND non-empty dest.
    let seed_choice = agent.config_seed.as_ref().filter(|c| c.is_active());

    // #597 - the effective command CONCATENATES the agent base command (the
    // binary, possibly with its own fixed args) with the profile cell command
    // (extra params): `<base> <cell>`. An empty side drops cleanly; both empty
    // yields an empty string that the tokenizer rejects, same as a blank command
    // has always been rejected.
    let effective_command =
        compose_effective_command(&agent.command, &profile_resolution.cell.command);

    // #597 - fingerprint the RAW effective command (base+cell, pre-expansion) and
    // the RAW merged env (agent enabled rows + cell, profile-wins) so an edit to
    // the base command, cell command, base env, or cell env is detectable as
    // drift. SUPERSEDES the #592 cell-only hash input.
    // #2431 - via `cell_identity`, the single composition site in this module.
    let profile_hash = cell_identity(agent, &profile_resolution.cell);
    spawn_stamp::log_profile_stamp(
        agent,
        &profile_resolution,
        &profile_hash,
        &effective_command,
    );

    let (command, placeholder_context) = resolve_spawn_command_placeholders(
        agent,
        &profile_resolution,
        &effective_command,
        launch_path,
        seed_choice.is_some(),
    )?;
    // #3516 - no `?`: read-only callers share this builder (P01 contract).
    let preflight_stages = resolve_preflight_stages(
        agent,
        &profile_resolution,
        launch_path,
        placeholder_context.as_ref(),
    );

    let agent_env = collect_agent_env(agent, placeholder_context.as_ref())?;
    let profile_env = collect_profile_env(
        &agent.id,
        &profile_resolution.effective_profile,
        &profile_resolution.cell.env,
        placeholder_context.as_ref(),
    )?;
    let computed_codex_home = compute_codex_home(
        agent,
        settings
            .coding_agent_profiles
            .codex_home_key_by_agent
            .get(&agent.id)
            .map(String::as_str),
        &command.shell,
        &command.shell_args,
        &agent_env,
        &profile_env,
    )?;
    let child_env =
        merge_env_layers(&[&agent_env, &profile_env, &computed_codex_home.generated_env]);

    let seed = resolve_spawn_config_seed(
        seed_choice,
        &profile_resolution.effective_profile,
        placeholder_context.as_ref(),
        &command,
        &agent_env,
        &profile_env,
        computed_codex_home.effective_codex_home.as_deref(),
    );
    let NormalizedAgentCommand { shell, shell_args } = command;

    Ok(AgentSpawnCommand {
        shell,
        shell_args,
        agent_env,
        profile_env,
        generated_env: computed_codex_home.generated_env,
        child_env,
        env_remove_keys: computed_codex_home.env_remove_keys,
        effective_codex_home: computed_codex_home.effective_codex_home,
        profile_resolution,
        profile_content_hash: profile_hash,
        trusted_agent_id: agent.id.clone(),
        trusted_agent_label: agent.label.clone(),
        backend: agent.backend.clone(),
        isolated_codex_home_to_prepare: computed_codex_home.isolated_home_to_prepare,
        seed,
        preflight_stages,
        match_tier: None,
        original_profile_letter: None,
    })
}

/// Perform the filesystem preparation carried by a read-only spawn resolution.
/// Isolated `CODEX_HOME` creation is required; `OpenCode` configuration-directory
/// creation preserves its existing best-effort policy.
pub(crate) fn prepare_agent_spawn_command(command: &AgentSpawnCommand) -> Result<(), String> {
    if let Some(home) = command.isolated_codex_home_to_prepare.as_ref() {
        crate::filesystem::agent_command::ensure_isolated_codex_home_directory(home).map_err(
            |e| {
                format!(
                    "Failed to create isolated CODEX_HOME '{}': {}",
                    home.display(),
                    e
                )
            },
        )?;
    }
    ensure_opencode_config_dir(
        &command.shell,
        &command.shell_args,
        &command.agent_env,
        &command.profile_env,
    );
    Ok(())
}

pub fn build_agent_spawn_command(
    settings: &AppSettings,
    agent_id: &str,
    launch_path: Option<&Path>,
    requested_profile: Option<&str>,
) -> Result<AgentSpawnCommand, String> {
    let command =
        resolve_agent_spawn_command(settings, agent_id, launch_path, requested_profile, false)?;
    prepare_agent_spawn_command(&command)?;
    Ok(command)
}

pub(crate) fn read_claude_resume_wrapper(path: &Path) -> Option<Vec<u8>> {
    crate::filesystem::documents::read_claude_resume_wrapper(path)
}

pub(crate) fn resume_host_directory_is_dir(path: &Path) -> bool {
    crate::filesystem::directories::resume_host_directory_is_dir(path)
}

#[cfg(test)]
mod tests;
