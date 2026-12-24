//! Agent update planning: `build_update_plan`, mise detection (`MiseLayout`, `mise_managed`),
//! command program resolution and install-state probes (`TargetProbeOutcome`, `ProbeFn`),
//! and the `update_overview` entry points. It plans and probes; it does not run updates.

use super::gate::AgentUpdateGate;
use crate::agent_version::{
    probe_version_cancellable_retained, probe_version_in, version_probe_args, AgentInstallCache,
    CancellableProbeOutcome, Completion, InstallState, ProbeOutcome, ProbeTicket,
    RetainedProbeOwner, Scheduling, INSTALL_CACHE_TTL, PROBE_TIMEOUT,
};
use crate::config::agent_command::{
    is_bare_program_token, normalize_legacy_agent_command, resolve_program, resolve_program_in,
};
use crate::config::agent_path::{effective_search_path, warm_login_shell_path};
use crate::config::coding_agents_catalog::{
    load_catalog_for_settings, CatalogUnavailable, CodingAgentDefinition,
};
use crate::config::settings::SettingsState;
use crate::filesystem::directories::{dir_entry_paths, dir_has_entry_with_stem};
use crate::web::event_broadcast::ManagedBroadcastEvents;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

/// Detached update tasks run on the runtime selected by the command edge.
pub trait AgentUpdateTasks: Send + Sync {
    fn spawn_update_task(&self, task: Pin<Box<dyn Future<Output = ()> + Send + 'static>>);
}

/// Typed, lazy access preserves state lookup timing inside the update supervisor.
pub trait AgentUpdateState: Send + Sync {
    fn update_settings(&self) -> &SettingsState;
    #[cfg(target_os = "linux")]
    fn disable_auto_update<'a>(
        &'a self,
        command: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>>;
    fn install_cache(&self) -> Option<&Arc<AgentInstallCache>>;
}

/// Every agent-update event reaches Tauri windows AND WebSocket clients.
/// The guard test pins the sole `managed_event` call to this function.
pub(super) fn emit_all<E: ManagedBroadcastEvents + ?Sized>(app: &E, event: &str, payload: Value) {
    let _ = app.managed_event(event, &payload);
}

/// One command's update run: the shell sequences to execute and where.
#[derive(Debug, Clone)]
pub struct UpdateTarget {
    pub command: String,
    pub label: String,
    pub commands: Vec<String>,
    pub cwd: PathBuf,
}

/// The startup plan: what to prompt about and what to run.
pub struct AgentUpdatePlan {
    pub prompts: Vec<UpdateTarget>,
    pub updates: Vec<UpdateTarget>,
}

/// One row of the read-only Settings "Auto-update" table.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpdateOverviewRow {
    pub key: String,
    pub label: String,
    pub command: String,
    pub color: String,
    pub update_commands: Vec<String>,
    pub install: InstallState,
    /// `Some("mise")` when the resolved binary is mise-managed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_by: Option<String>,
}

/// Pure plan builder. Binding rules:
/// 0. Only commands in `registered_commands` (the command strings of
///    `settings.agents[]`, i.e. agents the user actually registered) are
///    considered: a catalog-only command is never prompted nor updated.
///    Zero registered commands -> empty plan.
/// 1. The FIRST catalog entry for a command is the effective entry:
///    distinct commands keep catalog order, and `label`/`commands` come from
///    that first entry. A later duplicate never contributes anything.
/// 2. An empty effective sequence means no prompt and no update: the command is
///    skipped entirely. Nothing is borrowed from a later duplicate, so a
///    non-empty duplicate can never re-enable an empty winner.
/// 3. `answers[command]` absent -> prompt (default No on timeout);
///    `Some(true)` -> update now; `Some(false)` -> nothing.
///
/// Prompts and updates are disjoint by construction.
pub fn build_update_plan(
    catalog: &[crate::config::coding_agents_catalog::CodingAgentDefinition],
    registered_commands: &HashSet<String>,
    answers: &BTreeMap<String, bool>,
    default_cwd: PathBuf,
) -> AgentUpdatePlan {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut prompts: Vec<UpdateTarget> = Vec::new();
    let mut updates: Vec<UpdateTarget> = Vec::new();

    for entry in catalog {
        if !registered_commands.contains(&entry.command) {
            continue; // catalog-only command: never prompted, never updated
        }
        // First occurrence wins - including an empty sequence, which suppresses
        // the command for this pass (a later duplicate cannot re-enable it).
        if !seen.insert(entry.command.as_str()) {
            continue;
        }
        if entry.update_commands.is_empty() {
            continue; // effective sequence empty: no prompt, no update
        }
        let target = UpdateTarget {
            command: entry.command.clone(),
            label: entry.label.clone(),
            commands: entry.update_commands.clone(),
            cwd: default_cwd.clone(),
        };
        match answers.get(&entry.command) {
            None => prompts.push(target),
            Some(true) => updates.push(target),
            Some(false) => {}
        }
    }

    AgentUpdatePlan { prompts, updates }
}

/// One row per DISTINCT effective command with a non-empty
/// sequence, in catalog order. The first entry of a command wins: its
/// key/label/color and its exact sequence are used, a later duplicate adds no
/// row, and an empty first sequence suppresses the command for good (a later
/// non-empty duplicate cannot bring it back). Commands without an install entry
/// are `checking` (seq 0).
pub fn build_update_overview_rows(
    catalog: &[CodingAgentDefinition],
    install_by_command: &HashMap<String, InstallState>,
    managed_by_command: &HashMap<String, String>,
) -> Vec<AgentUpdateOverviewRow> {
    let mut seen: HashSet<&str> = HashSet::new();
    catalog
        .iter()
        .filter(|entry| {
            if !seen.insert(entry.command.as_str()) {
                return false; // first effective entry wins
            }
            !entry.update_commands.is_empty()
        })
        .map(|entry| AgentUpdateOverviewRow {
            key: entry.key.clone(),
            label: entry.label.clone(),
            command: entry.command.clone(),
            color: entry.color.clone(),
            update_commands: entry.update_commands.clone(),
            install: install_by_command
                .get(&entry.command)
                .cloned()
                .unwrap_or_else(InstallState::checking),
            managed_by: managed_by_command.get(&entry.command).cloned(),
        })
        .collect()
}

/// Mise tools whose install dir also holds packages installed by their own
/// package manager: an agent there was installed by npm/pip/gem/go, not by mise.
const MISE_RUNTIMES: [&str; 6] = ["node", "bun", "deno", "python", "ruby", "go"];

/// Where a resolved path sits in a mise data dir. Pure: path components only.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MiseLayout {
    /// `<data>/command-wrappers/bin/<name>` or `<data>/shims/<name>`: a mise entry point.
    Entry { data_dir: PathBuf, name: OsString },
    /// `<data>/installs/<tool>/<1+ components>`.
    Install { tool: OsString },
}

/// `rest` is the path relative to the data dir `data_dir`.
fn mise_in_layout(data_dir: &Path, rest: &Path) -> Option<MiseLayout> {
    let mut parts: Vec<&OsStr> = Vec::new();
    for component in rest.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        parts.push(part);
    }
    let entry = |name: &OsStr| MiseLayout::Entry {
        data_dir: data_dir.to_path_buf(),
        name: name.to_os_string(),
    };
    match parts.as_slice() {
        [wrappers, bin, name] if *wrappers == "command-wrappers" && *bin == "bin" => {
            Some(entry(name))
        }
        [shims, name] if *shims == "shims" => Some(entry(name)),
        [installs, tool, _, ..] if *installs == "installs" => Some(MiseLayout::Install {
            tool: tool.to_os_string(),
        }),
        _ => None,
    }
}

/// (a) relative to `mise_data_dir` when set; if (a) gives None, (b) relative to
/// the first `mise` component of `resolved` (the default data dir layout).
pub(crate) fn mise_layout(resolved: &Path, mise_data_dir: Option<&Path>) -> Option<MiseLayout> {
    let from_env = mise_data_dir.and_then(|data_dir| {
        let rest = resolved.strip_prefix(data_dir).ok()?;
        mise_in_layout(data_dir, rest)
    });
    from_env.or_else(|| {
        let mut components = resolved.components();
        let mut data_dir = PathBuf::new();
        for component in components.by_ref() {
            data_dir.push(component);
            if component == Component::Normal(OsStr::new("mise")) {
                return mise_in_layout(&data_dir, components.as_path());
            }
        }
        None
    })
}

/// True when `resolved` is mise-managed (plan v4 P01 rule). Reads only directory
/// listings under `<data>/installs/<runtime>/`; no process, no config, no canonicalize.
pub(crate) fn mise_managed(resolved: &Path, mise_data_dir: Option<&Path>) -> bool {
    match mise_layout(resolved, mise_data_dir) {
        Some(MiseLayout::Install { tool }) => !MISE_RUNTIMES.iter().any(|r| tool == *r),
        Some(MiseLayout::Entry { data_dir, name }) => !mise_runtime_has_global(&data_dir, &name),
        None => false,
    }
}

/// A runtime global (npm/pip/... bin) named like the entry point exists, so the
/// owner of the shim or wrapper is unknown. Matches entry NAMES only, of any type.
fn mise_runtime_has_global(data_dir: &Path, name: &OsStr) -> bool {
    let Some(stem) = Path::new(name).file_stem() else {
        return false;
    };
    let installs = data_dir.join("installs");
    MISE_RUNTIMES.iter().any(|runtime| {
        dir_entry_paths(&installs.join(runtime))
            .iter()
            .any(|version| {
                [
                    version.join("bin"),
                    version.join("Scripts"),
                    version.clone(),
                ]
                .iter()
                .any(|dir| dir_has_entry_with_stem(dir, stem))
            })
    })
}

/// First token of a registered command (`normalize_legacy_agent_command(cmd).shell`)
/// resolved with `resolve_program`. None when empty or not resolvable.
pub(crate) fn resolve_command_program(command: &str) -> Option<PathBuf> {
    let normalized = normalize_legacy_agent_command(command).ok()?;
    resolve_program(&normalized.shell)
}

#[cfg(target_os = "linux")]
fn pacman_program(target: &UpdateTarget, path: &OsStr) -> Option<PathBuf> {
    use crate::filesystem::directories::{agent_executable, matches_dispatcher};
    let token = normalize_legacy_agent_command(&target.command).ok()?.shell;
    let cwd = &target.cwd;
    if !is_bare_program_token(&token) {
        let program = cwd.join(token);
        return (program.is_absolute() && agent_executable(&program)).then_some(program);
    }
    let dirs = std::env::split_paths(path)
        .map(|dir| cwd.join(dir))
        .collect::<Vec<_>>();
    if dirs.iter().any(|dir| !dir.is_absolute()) {
        return None;
    }
    let search = std::env::join_paths(&dirs).ok()?;
    let selected = resolve_program_in(&token, &search)?;
    if !matches!(token.as_str(), "claude" | "codex" | "grok")
        || !selected.parent()?.ends_with("omarchy/agent-accounts/bin")
    {
        return Some(selected);
    }
    let script = format!("#!/bin/bash\nexec omarchy-agent-account-exec {token} \"$@\"\n");
    if !matches_dispatcher(&selected, script.as_bytes()).ok()? {
        return Some(selected);
    }
    // Match the helper's textual exclusion before resolving relative entries against cwd.
    for (raw, dir) in std::env::split_paths(path).zip(dirs) {
        let candidate = raw.join(&token);
        if candidate.to_str()?.contains("/omarchy/agent-accounts/bin/") {
            continue;
        }
        let program = dir.join(&token);
        if agent_executable(&program) {
            return Some(program);
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub(super) fn pacman_query(
    target: &UpdateTarget,
    #[cfg(test)] fixture: Option<&(PathBuf, OsString)>,
) -> Option<crate::process::agent::ContainedRunSpec> {
    #[cfg(test)]
    let (tool, path) = fixture?;
    #[cfg(not(test))]
    let tool = Path::new("/usr/bin/pacman");
    if !tool.is_absolute() || !crate::filesystem::directories::agent_executable(tool) {
        log::debug!("[agent-update] pacman unavailable");
        return None;
    }
    #[cfg(not(test))]
    let path = &effective_search_path();
    let Some(program) =
        pacman_program(target, path).and_then(|p| p.into_os_string().into_string().ok())
    else {
        log::debug!("[agent-update] no unambiguous pacman candidate");
        return None;
    };
    Some(crate::process::agent::ContainedRunSpec {
        program: tool.to_str()?.into(),
        args: vec!["-Qo".into(), "--".into(), program],
        windows_raw_args: None,
        cwd: "/".into(),
        env: vec![("LC_ALL".into(), "C".into())],
        timeout: std::time::Duration::from_secs(2),
    })
}

#[cfg(target_os = "linux")]
pub(super) async fn pacman_managed(
    query: crate::process::agent::ContainedRunSpec,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) -> bool {
    use crate::process::agent::{run_contained, ContainedRunEnd};
    let run = run_contained(query, &mut cancel).await;
    let owned = run.end == ContainedRunEnd::Exited(0) && run.cleanup_defect.is_none();
    if !owned {
        log::debug!("[agent-update] pacman ownership not confirmed");
    }
    owned
}

/// Some("mise") when `command` resolves to a mise-managed binary, else None.
pub(crate) fn command_managed_by(command: &str) -> Option<&'static str> {
    let path = resolve_command_program(command)?;
    let data_dir = crate::config::environment::mise_data_dir();
    mise_managed(&path, data_dir.as_deref().map(Path::new)).then_some("mise")
}

/// Resolve + probe policy for one catalog command. Executes a process ONLY for a
/// bare token whose stem has a built-in probe (plan 5.2): a project-authored catalog can
/// name `claude` and get the user's own PATH `claude`, but can never point the probe at a
/// bundled binary. Explicit paths and unknown stems report presence only (`unprobed`).
pub(crate) fn resolve_command_install_probe(
    command: &str,
) -> Result<(PathBuf, &'static [&'static str]), InstallState> {
    resolve_command_install_probe_with(command, resolve_program)
}

/// `resolve_command_install_probe` against an explicit search path.
pub(crate) fn resolve_command_install_probe_in(
    command: &str,
    search_path: &OsStr,
) -> Result<(PathBuf, &'static [&'static str]), InstallState> {
    resolve_command_install_probe_with(command, |token| resolve_program_in(token, search_path))
}

pub(crate) fn resolve_command_install_probe_with(
    command: &str,
    resolve: impl FnOnce(&str) -> Option<PathBuf>,
) -> Result<(PathBuf, &'static [&'static str]), InstallState> {
    let Ok(normalized) = normalize_legacy_agent_command(command) else {
        return Err(InstallState::missing("empty command".to_string()));
    };
    let token = normalized.shell;
    let bare = is_bare_program_token(&token);
    let Some(path) = resolve(&token) else {
        return Err(InstallState::missing(if bare {
            format!("'{token}' was not found on PATH")
        } else {
            format!("'{token}' is not a file")
        }));
    };
    if !bare {
        return Err(InstallState::unprobed(
            &path,
            "explicit path: version not probed".to_string(),
        ));
    }
    let stem = Path::new(&token)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let Some(args) = version_probe_args(&stem) else {
        return Err(InstallState::unprobed(
            &path,
            format!("no built-in version probe for '{stem}'"),
        ));
    };
    Ok((path, args))
}

pub async fn probe_command_install_state(command: &str) -> InstallState {
    warm_login_shell_path().await;
    probe_command_install_state_in(command, &effective_search_path()).await
}

/// Resolve AND execute the probe with `search_path`, so both the agent
/// and its `#!/usr/bin/env` interpreter are found.
pub(crate) async fn probe_command_install_state_in(
    command: &str,
    search_path: &OsStr,
) -> InstallState {
    let (path, args) = match resolve_command_install_probe_in(command, search_path) {
        Ok(probe) => probe,
        Err(state) => return state,
    };
    match probe_version_in(&path, args, PROBE_TIMEOUT, search_path).await {
        ProbeOutcome::Version(version) => InstallState::installed(version, &path),
        ProbeOutcome::Failed(detail) => InstallState::probe_failed(&path, detail),
    }
}

pub(crate) enum TargetProbeOutcome {
    Completed(InstallState),
    Cancelled,
    CleanupFailed(String),
}

pub(crate) async fn probe_command_install_state_cancellable<I, O>(
    command: &str,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
    owner_slot: &mut RetainedProbeOwner,
    owner_installed: I,
    cancellation_observed: O,
) -> TargetProbeOutcome
where
    I: FnOnce(),
    O: FnOnce(),
{
    if *cancel.borrow() {
        return TargetProbeOutcome::Cancelled;
    }
    let (path, args) = match resolve_command_install_probe(command) {
        Ok(probe) => probe,
        Err(state) => return TargetProbeOutcome::Completed(state),
    };
    match probe_version_cancellable_retained(
        &path,
        args,
        PROBE_TIMEOUT,
        &effective_search_path(),
        cancel,
        owner_slot,
        owner_installed,
        cancellation_observed,
    )
    .await
    {
        CancellableProbeOutcome::Completed(ProbeOutcome::Version(version)) => {
            TargetProbeOutcome::Completed(InstallState::installed(version, &path))
        }
        CancellableProbeOutcome::Completed(ProbeOutcome::Failed(detail)) => {
            TargetProbeOutcome::Completed(InstallState::probe_failed(&path, detail))
        }
        CancellableProbeOutcome::Cancelled => TargetProbeOutcome::Cancelled,
        CancellableProbeOutcome::CleanupFailed(detail) => {
            log::warn!("[agent-update] cancellable probe cleanup defective: {detail}");
            TargetProbeOutcome::CleanupFailed(detail)
        }
    }
}

/// The probe a scheduled task runs; production = `probe_command_install_state`.
pub type ProbeFn =
    Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = InstallState> + Send>> + Send + Sync>;

pub fn production_probe() -> ProbeFn {
    Arc::new(|command| Box::pin(async move { probe_command_install_state(&command).await }))
}

/// Instant: never awaits a probe, never waits on the gate, never holds a lock across
/// an await. Probes are scheduled ONLY once the startup pass is finished, so a version probe
/// can never overlap an update of the same CLI, and ONLY through the single-lock
/// `lookup_or_begin`, so two overlapping calls can never open two tickets.
/// P4 - `Err` when the persisted catalog is unavailable; nothing is probed or
/// scheduled in that case.
pub async fn update_overview<E>(
    app: &E,
    settings: &SettingsState,
    gate: &AgentUpdateGate,
    cache: &Arc<AgentInstallCache>,
) -> Result<Vec<AgentUpdateOverviewRow>, CatalogUnavailable>
where
    E: ManagedBroadcastEvents + AgentUpdateTasks + Clone + 'static,
{
    update_overview_with(app, settings, gate, cache, production_probe()).await
}

/// `update_overview` with an injectable probe so the scheduling tests control timing.
pub async fn update_overview_with<E>(
    app: &E,
    settings: &SettingsState,
    gate: &AgentUpdateGate,
    cache: &Arc<AgentInstallCache>,
    probe: ProbeFn,
) -> Result<Vec<AgentUpdateOverviewRow>, CatalogUnavailable>
where
    E: ManagedBroadcastEvents + AgentUpdateTasks + Clone + 'static,
{
    let settings = settings
        .current_snapshot()
        .await
        .map_err(|error| CatalogUnavailable {
            code: "settings_unavailable".to_string(),
            path: String::new(),
            reason: error.to_string(),
        })?;
    let catalog = load_catalog_for_settings(&settings)?;
    // Read the gate ONCE, before any cache operation: that order is what makes
    // "finished implies the post-pass generation" hold (plan 5.4 step 8).
    let pass_finished = gate.is_finished();
    let now = Instant::now();
    let mut install_by_command: HashMap<String, InstallState> = HashMap::new();
    let mut managed_by_command: HashMap<String, String> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();

    for entry in &catalog {
        // First effective entry wins: an empty winner is skipped (no row, no
        // probe) and a later duplicate is ignored entirely.
        if !seen.insert(entry.command.as_str()) {
            continue;
        }
        if entry.update_commands.is_empty() {
            continue;
        }
        if let Some(manager) = command_managed_by(&entry.command) {
            managed_by_command.insert(entry.command.clone(), manager.to_string());
        }
        match cache.lookup_or_begin(&entry.command, now, INSTALL_CACHE_TTL, pass_finished) {
            Scheduling::Fresh(state) => {
                install_by_command.insert(entry.command.clone(), state);
            }
            // Another call's probe is running, or the pass is not finished yet:
            // the row stays `checking` and nothing is scheduled.
            Scheduling::InFlight | Scheduling::Deferred => {}
            Scheduling::Began(ticket) => {
                spawn_probe_task(app, &entry.command, ticket, Arc::clone(&probe));
            }
        }
    }

    Ok(build_update_overview_rows(
        &catalog,
        &install_by_command,
        &managed_by_command,
    ))
}

/// The ONE spawn site for probe tasks: the Settings-triggered scheduling of
/// `update_overview_with` and the post-pass scheduling of `schedule_post_update_probes`
/// both come through here. `tauri::async_runtime::spawn`, never `tokio::spawn`, so it
/// runs from any caller context.
pub(crate) fn spawn_probe_task<E>(app: &E, command: &str, ticket: ProbeTicket, probe: ProbeFn)
where
    E: ManagedBroadcastEvents + AgentUpdateTasks + Clone + 'static,
{
    let app = app.clone();
    let command = command.to_string();
    let spawner = app.clone();
    spawner.spawn_update_task(Box::pin(async move {
        probe_commit_announce(&app, &command, ticket, move |c| probe(c)).await;
    }));
}

/// The probe task body. Announces `agent_install_state_changed` ONLY for a state
/// committed to the current cache generation: a completion rejected by an invalidation is
/// re-probed once on the same (renewed) ticket; a second rejection emits nothing and drops
/// the ticket, which frees the slot so the next overview call schedules fresh work. At most
/// two processes per command per overview call.
pub(crate) async fn probe_commit_announce<F, Fut>(
    app: &impl ManagedBroadcastEvents,
    command: &str,
    ticket: ProbeTicket,
    probe: F,
) where
    F: Fn(String) -> Fut,
    Fut: Future<Output = InstallState>,
{
    let committed = match ticket.complete(probe(command.to_string()).await) {
        Completion::Committed(state) => Some(state),
        Completion::Stale(retry) => match retry.complete(probe(command.to_string()).await) {
            Completion::Committed(state) => Some(state),
            Completion::Stale(abandoned) => {
                drop(abandoned);
                None
            }
        },
    };
    if let Some(install) = committed {
        emit_all(
            app,
            "agent_install_state_changed",
            json!({ "command": command, "install": install }),
        );
    }
}
