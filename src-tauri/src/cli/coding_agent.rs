//! `coding-agent` CLI verb - scriptable create/inspect/update/remove of
//! Coding Agent configs (`settings.agents[]`) without the GUI.
//!
//! No `--token`: this mutates the user-local `settings.json`, which any local
//! process can already write (same boundary argument as `open-project`).
//!
//! Safe-write routing. `list`/`show`/`catalog` always read disk and print JSON.
//! Mutations (`add`/`update`/`remove`) NEVER direct-write while a GUI for this
//! binary identity is running:
//!   - GUI running (probe via the single-instance mutex): the mutation is queued
//!     as a file the GUI's `MailboxPoller` drains against its authoritative
//!     in-memory settings, writing a result this CLI waits on. The poller claims
//!     each request with an atomic `.processing` rename, so a timeout-cancel can
//!     never be reported as "cancelled" for a mutation that actually applied.
//!   - GUI not running: a strict load (refuses to modify a present-but-unparseable
//!     settings.json rather than silently defaulting) then apply then save.
//!
//! Known limitation (documented for scripts): a `SettingsModal` already open with
//! an unsaved draft can, on its next Save, revert a concurrent CLI mutation. The
//! CLI does not clobber the GUI, but the reverse remains. Run `--launch` (or
//! re-`show`) right after `add` so consumption happens before a Modal Save.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use clap::{Args, Subcommand, ValueEnum};

use crate::config::coding_agent_mutations::{
    self as ops, AgentPatch, CodingAgentOp, CodingAgentOpOutcome, CodingAgentRequest,
    CodingAgentResult, DEFAULT_CUSTOM_COLOR,
};
use crate::config::coding_agent_profiles::{
    agent_profiles_view, profile_letter, ProfileOutcome, ProfilePatch,
};
use crate::config::coding_agents_catalog::{
    load_catalog_report_for_settings, CodingAgentDefinition,
};
use crate::config::settings::{
    load_settings_for_cli, load_settings_for_cli_strict, normalize_container_image_input,
    save_settings, validate_user_env_key, AgentConfig, AppSettings, CodingAgentEnv,
    CodingAgentEnvSource, ConfigSeedConfig,
};
use crate::pty::backend::SessionBackendKind;

const DEFAULT_CONFIRM_TIMEOUT_SECS: u64 = 30;
/// Grace window (one poller interval + margin) after an ENOENT cancel.
const GRACE_WAIT: Duration = Duration::from_secs(4);
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Args)]
#[command(after_help = "\
PURPOSE: Scriptable management of Coding Agent configs (settings.agents) without \
the GUI. `create-agent` / `create-agent-matrix --launch` consume agents created \
here. `profile` reads and edits the per-agent profile cells \
(`codingAgentProfiles`).\n\n\
OUTPUT: JSON on stdout, diagnostics on stderr, exit 0 on success, 1 on error.\n\n\
GUI ROUTING: while the GUI runs, mutations are routed through it (safe against \
clobber). While it is closed, they write settings.json directly.\n\n\
EXIT 1 is either terminal (validation) or retryable (GUI busy). Only a \
\"cancelled (safe to retry)\" message is blind-retry-safe; a \"may or may not have \
applied\" message is NOT - run `coding-agent show --id <id>` first.\n\n\
PLATFORM: GUI detection is Windows-only; off-Windows a running GUI is not \
detected and the direct write path is always used.")]
pub struct CodingAgentArgs {
    #[command(subcommand)]
    pub cmd: CodingAgentCmd,
}

#[derive(Subcommand)]
pub enum CodingAgentCmd {
    /// List configured coding agents (settings.agents) as a JSON array
    List,
    /// Show one configured coding agent by exact id as JSON
    Show(ShowArgs),
    /// List the read-only coding-agent catalog as JSON
    Catalog,
    /// Add a coding agent (custom, or seeded with --from-catalog <key>)
    Add(AddArgs),
    /// Update fields of an existing coding agent (partial; only given flags change)
    Update(UpdateArgs),
    /// Remove a coding agent by exact id (profile entries are left as orphans)
    Remove(RemoveArgs),
    /// Read and edit coding-agent profiles (letters A-Z)
    Profile(ProfileArgs),
}

#[derive(Args)]
pub struct ShowArgs {
    /// Exact agent id
    #[arg(long)]
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliBackendKind {
    Local,
    Container,
}

impl From<CliBackendKind> for SessionBackendKind {
    fn from(kind: CliBackendKind) -> Self {
        match kind {
            CliBackendKind::Local => SessionBackendKind::LocalProcess,
            CliBackendKind::Container => SessionBackendKind::ContainerTransport,
        }
    }
}

#[derive(Args)]
pub struct AddArgs {
    /// Seed label/command/color/envs/isolatedHome (and optional instructions/seed)
    /// from this catalog key; explicit flags below override seeded values.
    #[arg(long = "from-catalog", value_name = "KEY")]
    pub from_catalog: Option<String>,
    /// Custom agent id (default: a minted `agent_<ms>_<hex>` id)
    #[arg(long)]
    pub id: Option<String>,
    /// Display label (required unless --from-catalog supplies a non-empty one)
    #[arg(long, allow_hyphen_values = true)]
    pub label: Option<String>,
    /// Launch command (required unless --from-catalog supplies it)
    #[arg(long)]
    pub command: Option<String>,
    /// Color as #RRGGBB (default #6366f1 for custom agents)
    #[arg(long)]
    pub color: Option<String>,
    /// Env row KEY=VALUE (repeatable). All CLI envs are source=user, enabled=true.
    #[arg(long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,
    /// Provide an isolated `CODEX_HOME` at spawn (Codex)
    #[arg(long = "isolated-home", value_name = "true|false", action = clap::ArgAction::Set)]
    pub isolated_home: Option<bool>,
    /// Bare .md filename AC writes into the agent root at launch
    #[arg(long = "instructions-filename", value_name = "NAME.md")]
    pub instructions_filename: Option<String>,
    /// Config-folder seed destination NAME under the replica root (implies enabled)
    #[arg(long = "config-seed-dest", value_name = "FOLDER")]
    pub config_seed_dest: Option<String>,
    /// Enable/disable the config-folder seed
    #[arg(long = "config-seed-enabled", value_name = "true|false", action = clap::ArgAction::Set)]
    pub config_seed_enabled: Option<bool>,
    /// Runtime backend: local or container
    #[arg(long = "backend", value_enum)]
    pub backend: Option<CliBackendKind>,
    /// Docker image for container runtime. Implies --backend container.
    #[arg(long = "container-image", value_name = "IMAGE")]
    pub container_image: Option<String>,
    /// Seconds to wait for the GUI to process the request (daemon path only)
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    pub confirm_timeout: u64,
}

#[derive(Args)]
pub struct UpdateArgs {
    /// Exact agent id to update
    #[arg(long)]
    pub id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub label: Option<String>,
    #[arg(long)]
    pub command: Option<String>,
    /// Color as #RRGGBB
    #[arg(long)]
    pub color: Option<String>,
    /// Env row KEY=VALUE (repeatable). Any --env REPLACES the whole env list
    /// (including source=system rows).
    #[arg(long = "env", value_name = "KEY=VALUE")]
    pub env: Vec<String>,
    /// Clear the whole env list (conflicts with --env)
    #[arg(long = "clear-envs")]
    pub clear_envs: bool,
    #[arg(long = "isolated-home", value_name = "true|false", action = clap::ArgAction::Set)]
    pub isolated_home: Option<bool>,
    #[arg(long = "instructions-filename", value_name = "NAME.md")]
    pub instructions_filename: Option<String>,
    /// Clear the instructions filename (conflicts with --instructions-filename)
    #[arg(long = "clear-instructions-filename")]
    pub clear_instructions_filename: bool,
    #[arg(long = "config-seed-dest", value_name = "FOLDER")]
    pub config_seed_dest: Option<String>,
    #[arg(long = "config-seed-enabled", value_name = "true|false", action = clap::ArgAction::Set)]
    pub config_seed_enabled: Option<bool>,
    /// Clear the config-folder seed (conflicts with the other seed flags)
    #[arg(long = "clear-config-seed")]
    pub clear_config_seed: bool,
    /// Runtime backend: local or container
    #[arg(long = "backend", value_enum)]
    pub backend: Option<CliBackendKind>,
    /// Docker image for container runtime. Implies --backend container.
    #[arg(long = "container-image", value_name = "IMAGE")]
    pub container_image: Option<String>,
    /// Clear the per-agent Docker image override
    #[arg(long = "clear-container-image")]
    pub clear_container_image: bool,
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    pub confirm_timeout: u64,
}

#[derive(Args)]
pub struct RemoveArgs {
    /// Exact agent id to remove
    #[arg(long)]
    pub id: String,
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    pub confirm_timeout: u64,
}

#[derive(Args)]
pub struct ProfileArgs {
    #[command(subcommand)]
    cmd: ProfileCmd,
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// Show one agent's profiles (letter, label, inUse, cell) as JSON
    List(ProfileListArgs),
    /// Create the profile cell <id>:<letter> (the letter slot is created if missing)
    Add(ProfileEditArgs),
    /// Patch the existing profile cell <id>:<letter> (only given flags change)
    Update(ProfileEditArgs),
    /// Remove this agent's cell and label for a letter (the slot stays)
    Clear(ProfileCellArgs),
    /// Delete a profile letter for every agent (refused while an agent uses it)
    Remove(ProfileRemoveArgs),
}

#[derive(Args)]
struct ProfileListArgs {
    /// Exact agent id
    #[arg(long)]
    id: String,
}

#[derive(Args)]
struct ProfileEditArgs {
    /// Exact agent id
    #[arg(long)]
    id: String,
    /// Profile letter A-Z (lowercase is accepted)
    #[arg(long)]
    letter: String,
    /// Additional arguments for the agent command, e.g. --args "--model x"
    #[arg(long = "args", value_name = "TEXT", allow_hyphen_values = true)]
    args: Option<String>,
    /// Env entry KEY=VALUE (repeatable). Any --env replaces the whole env map.
    #[arg(long = "env", value_name = "KEY=VALUE")]
    env: Vec<String>,
    /// Empty the env map (update only)
    #[arg(long = "clear-env")]
    clear_env: bool,
    /// Free-text notes
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    notes: Option<String>,
    /// This agent's label for the letter ("" removes it)
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    label: Option<String>,
    /// Enable or disable the cell
    #[arg(long, value_name = "true|false", action = clap::ArgAction::Set)]
    enabled: Option<bool>,
    /// Seconds to wait for the GUI to process the request (daemon path only)
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    confirm_timeout: u64,
}

#[derive(Args)]
struct ProfileCellArgs {
    /// Exact agent id
    #[arg(long)]
    id: String,
    /// Profile letter A-Z (lowercase is accepted)
    #[arg(long)]
    letter: String,
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    confirm_timeout: u64,
}

#[derive(Args)]
struct ProfileRemoveArgs {
    /// Profile letter A-Z (lowercase is accepted)
    #[arg(long)]
    letter: String,
    #[arg(long = "confirm-timeout", default_value_t = DEFAULT_CONFIRM_TIMEOUT_SECS)]
    confirm_timeout: u64,
}

pub fn execute(args: CodingAgentArgs) -> i32 {
    run(args, crate::config::profile::gui_instance_running())
}

/// Split from `execute` so the direct/daemon branch selection is unit-testable
/// with an injected `gui_running` bool (no live mutex needed).
fn run(args: CodingAgentArgs, gui_running: bool) -> i32 {
    let result = match args.cmd {
        CodingAgentCmd::List => cmd_list(),
        CodingAgentCmd::Show(a) => cmd_show(a),
        CodingAgentCmd::Catalog => cmd_catalog(),
        CodingAgentCmd::Add(a) => cmd_add(a, gui_running),
        CodingAgentCmd::Update(a) => cmd_update(a, gui_running),
        CodingAgentCmd::Remove(a) => cmd_remove(a, gui_running),
        CodingAgentCmd::Profile(a) => cmd_profile(a, gui_running),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    }
}

// ---- read verbs (R1: strict loader, never a silent-default read) -----------

fn cmd_list() -> Result<(), String> {
    let settings = load_settings_for_cli_strict()?;
    refuse_unreadable_agents_layer(&settings)?;
    print_json(&settings.agents)
}

fn cmd_show(a: ShowArgs) -> Result<(), String> {
    let settings = load_settings_for_cli_strict()?;
    refuse_unreadable_agents_layer(&settings)?;
    let agent = settings
        .agents
        .iter()
        .find(|ag| ag.id == a.id)
        .ok_or_else(|| ops::unknown_agent_id_error(&a.id, &settings.agents))?;
    print_json(agent)
}

/// An unreadable agents layer is reported as such, never
/// as an empty list or an unknown id.
fn refuse_unreadable_agents_layer(settings: &AppSettings) -> Result<(), String> {
    match settings.agents_layer.unreadable_path() {
        Some(path) => Err(crate::config::settings::agents_unreadable_cli_error(path)),
        None => Ok(()),
    }
}

/// Resolve the persisted catalog for a CLI verb. The shared logger
/// suppresses stderr while `AC_MACHINE_OUTPUT` is set (main.rs sets it for every
/// `coding-agent` invocation), so warnings are echoed to stderr explicitly here,
/// mirroring the report IPC payload; stdout stays the JSON document. An
/// unavailable persisted catalog is a normal CLI error carrying the report's
/// code/path/reason - the embedded default is never substituted.
fn resolve_catalog_for_cli(settings: &AppSettings) -> Result<Vec<CodingAgentDefinition>, String> {
    let report = load_catalog_report_for_settings(settings);
    for warning in &report.warnings {
        eprintln!(
            "warning [{}] {}: {}",
            warning.code, warning.path, warning.reason
        );
    }
    report
        .into_result()
        .map_err(|unavailable| unavailable.to_string())
}

fn cmd_catalog() -> Result<(), String> {
    // The persisted catalog is the only source: with no readable
    // persisted file the verb exits nonzero instead of serving the embedded
    // default.
    let settings = load_settings_for_cli();
    let catalog = resolve_catalog_for_cli(&settings)?;
    print_json(&catalog)
}

// ---- mutation verbs --------------------------------------------------------

fn cmd_add(a: AddArgs, gui_running: bool) -> Result<(), String> {
    cmd_add_with_io(
        a,
        gui_running,
        || resolve_catalog_for_cli(&load_settings_for_cli()),
        dispatch_mutation,
    )
}

fn cmd_add_with_io(
    a: AddArgs,
    gui_running: bool,
    catalog: impl FnOnce() -> Result<Vec<CodingAgentDefinition>, String>,
    dispatch: impl FnOnce(CodingAgentOp, bool, u64) -> Result<(), String>,
) -> Result<(), String> {
    // R6: strict color/label checks apply ONLY to explicitly typed flags.
    if let Some(color) = &a.color {
        ops::validate_agent_color(color)?;
    }
    if let Some(label) = &a.label {
        if label.trim().is_empty() {
            return Err("--label must not be empty".to_string());
        }
    }
    let confirm_timeout = a.confirm_timeout;

    // Seed from the catalog (Rust port of definitionToSeed) or start blank.
    let mut agent = if let Some(key) = &a.from_catalog {
        // Resolve the persisted catalog like `cmd_catalog`. An
        // unavailable catalog aborts here, before any settings mutation; an
        // unknown key keeps the existing not-found error.
        let catalog = catalog()?;
        let def = catalog.iter().find(|d| &d.key == key).ok_or_else(|| {
            let keys: Vec<&str> = catalog.iter().map(|d| d.key.as_str()).collect();
            format!(
                "catalog key '{key}' not found. Available: {}",
                keys.join(", ")
            )
        })?;
        definition_to_agent_seed(def)
    } else {
        blank_agent()
    };

    // Explicit flags override seeded values.
    if let Some(label) = a.label {
        agent.label = label.trim().to_string();
    }
    if let Some(command) = a.command {
        agent.command = command;
    }
    if let Some(color) = a.color {
        agent.color = color;
    }
    if !a.env.is_empty() {
        agent.envs = parse_env_flags(&a.env)?;
    }
    if let Some(isolated) = a.isolated_home {
        agent.isolated_home = isolated;
    }
    if let Some(name) = a.instructions_filename {
        agent.instructions_filename = Some(name);
    }
    apply_seed_flags(&mut agent, a.config_seed_dest, a.config_seed_enabled);
    apply_backend_flags(&mut agent, a.backend, a.container_image)?;

    // Custom (not from-catalog) requires label + command (mirrors Onboarding).
    if a.from_catalog.is_none()
        && (agent.label.trim().is_empty() || agent.command.trim().is_empty())
    {
        return Err("add requires --label and --command (or --from-catalog <key>)".to_string());
    }

    agent.id = match a.id {
        Some(id) => {
            ops::validate_custom_agent_id(&id)?;
            id
        }
        None => ops::mint_agent_id(),
    };

    dispatch(CodingAgentOp::Add { agent }, gui_running, confirm_timeout)
}

fn cmd_update(a: UpdateArgs, gui_running: bool) -> Result<(), String> {
    // Flag-conflict checks first (fast feedback, before any disk / routing).
    if a.clear_envs && !a.env.is_empty() {
        return Err("--clear-envs conflicts with --env".to_string());
    }
    if a.clear_instructions_filename && a.instructions_filename.is_some() {
        return Err(
            "--clear-instructions-filename conflicts with --instructions-filename".to_string(),
        );
    }
    if a.clear_config_seed && (a.config_seed_dest.is_some() || a.config_seed_enabled.is_some()) {
        return Err(
            "--clear-config-seed conflicts with --config-seed-dest / --config-seed-enabled"
                .to_string(),
        );
    }
    if a.clear_container_image && a.container_image.is_some() {
        return Err("--clear-container-image conflicts with --container-image".to_string());
    }
    if a.backend == Some(CliBackendKind::Local) && a.container_image.is_some() {
        return Err("--backend local conflicts with --container-image".to_string());
    }
    if let Some(color) = &a.color {
        ops::validate_agent_color(color)?;
    }
    if let Some(label) = &a.label {
        if label.trim().is_empty() {
            return Err("--label must not be empty".to_string());
        }
    }

    let envs = if a.clear_envs {
        Some(Vec::new())
    } else if a.env.is_empty() {
        None
    } else {
        Some(parse_env_flags(&a.env)?)
    };
    let (backend_kind, container_image, clear_container_image) =
        backend_patch_fields(a.backend, a.container_image, a.clear_container_image)?;

    let patch = AgentPatch {
        label: a.label.map(|l| l.trim().to_string()),
        command: a.command,
        color: a.color,
        envs,
        isolated_home: a.isolated_home,
        instructions_filename: a.instructions_filename,
        clear_instructions_filename: a.clear_instructions_filename,
        config_seed_dest: a.config_seed_dest,
        config_seed_enabled: a.config_seed_enabled,
        clear_config_seed: a.clear_config_seed,
        backend_kind,
        container_image,
        clear_container_image,
    };
    dispatch_mutation(
        CodingAgentOp::Update { id: a.id, patch },
        gui_running,
        a.confirm_timeout,
    )
}

fn cmd_remove(a: RemoveArgs, gui_running: bool) -> Result<(), String> {
    dispatch_mutation(
        CodingAgentOp::Remove { id: a.id },
        gui_running,
        a.confirm_timeout,
    )
}

// ---- profile verbs ---------------------------------------------------------

fn cmd_profile(a: ProfileArgs, gui_running: bool) -> Result<(), String> {
    match a.cmd {
        ProfileCmd::List(a) => cmd_profile_list(a),
        ProfileCmd::Add(a) => cmd_profile_edit_with(a, true, gui_running, dispatch_mutation),
        ProfileCmd::Update(a) => cmd_profile_edit_with(a, false, gui_running, dispatch_mutation),
        ProfileCmd::Clear(a) => cmd_profile_clear_with(a, gui_running, dispatch_mutation),
        ProfileCmd::Remove(a) => cmd_profile_remove_with(a, gui_running, dispatch_mutation),
    }
}

/// Same strict read path as `show`, so a GUI-created profile is visible.
fn cmd_profile_list(a: ProfileListArgs) -> Result<(), String> {
    let settings = load_settings_for_cli_strict()?;
    refuse_unreadable_agents_layer(&settings)?;
    print_json(&profiles_view_or_err(&settings, &a.id)?)
}

fn profiles_view_or_err(s: &AppSettings, id: &str) -> Result<serde_json::Value, String> {
    agent_profiles_view(s, id).ok_or_else(|| ops::unknown_agent_id_error(id, &s.agents))
}

/// `profile add` (`is_add`) or `profile update`. All flag checks run before routing.
fn cmd_profile_edit_with(
    a: ProfileEditArgs,
    is_add: bool,
    gui_running: bool,
    dispatch: impl FnOnce(CodingAgentOp, bool, u64) -> Result<(), String>,
) -> Result<(), String> {
    let letter = profile_letter(&a.letter)?;
    if is_add && a.clear_env {
        return Err("--clear-env is only valid for update".to_string());
    }
    if a.clear_env && !a.env.is_empty() {
        return Err("--clear-env conflicts with --env".to_string());
    }
    let mut env = a.clear_env.then(BTreeMap::new);
    for row in parse_env_flags(&a.env)? {
        let map = env.get_or_insert_with(BTreeMap::new);
        if map.insert(row.key.clone(), row.value).is_some() {
            return Err(format!("--env key '{}' given more than once", row.key));
        }
    }
    let patch = ProfilePatch {
        additional_arguments: a.args,
        env,
        notes: a.notes,
        enabled: a.enabled,
        label: a.label,
    };
    let (agent_id, timeout) = (a.id, a.confirm_timeout);
    let op = if is_add {
        CodingAgentOp::ProfileAdd {
            agent_id,
            letter,
            patch,
        }
    } else if patch == ProfilePatch::default() {
        return Err("profile update needs at least one change".to_string());
    } else {
        CodingAgentOp::ProfileUpdate {
            agent_id,
            letter,
            patch,
        }
    };
    dispatch(op, gui_running, timeout)
}

fn cmd_profile_clear_with(
    a: ProfileCellArgs,
    gui_running: bool,
    dispatch: impl FnOnce(CodingAgentOp, bool, u64) -> Result<(), String>,
) -> Result<(), String> {
    let letter = profile_letter(&a.letter)?;
    let op = CodingAgentOp::ProfileClear {
        agent_id: a.id,
        letter,
    };
    dispatch(op, gui_running, a.confirm_timeout)
}

fn cmd_profile_remove_with(
    a: ProfileRemoveArgs,
    gui_running: bool,
    dispatch: impl FnOnce(CodingAgentOp, bool, u64) -> Result<(), String>,
) -> Result<(), String> {
    let letter = profile_letter(&a.letter)?;
    dispatch(
        CodingAgentOp::ProfileRemove { letter },
        gui_running,
        a.confirm_timeout,
    )
}

// ---- routing ---------------------------------------------------------------

fn dispatch_mutation(
    op: CodingAgentOp,
    gui_running: bool,
    confirm_timeout: u64,
) -> Result<(), String> {
    if gui_running {
        let config_dir = crate::config::config_dir().ok_or("Could not resolve config dir")?;
        dispatch_via_daemon(&config_dir, op, confirm_timeout)
    } else {
        dispatch_direct(op)
    }
}

/// GUI closed: strict load (R1) -> apply -> save. `save_settings` is the
/// preserve-project-paths default (this op never touches the project list).
fn dispatch_direct(op: CodingAgentOp) -> Result<(), String> {
    let settings = load_settings_for_cli_strict()?;
    let outcome = apply_and_save_direct(settings, &op, save_settings)?;
    print_outcome(&outcome)
}

fn apply_and_save_direct(
    mut settings: AppSettings,
    op: &CodingAgentOp,
    save: impl FnOnce(&AppSettings) -> Result<AppSettings, String>,
) -> Result<CodingAgentOpOutcome, String> {
    let outcome = ops::apply_coding_agent_op(&mut settings, op)?;
    let written = save(&settings)?;
    ops::outcome_from_written(outcome, &written)
}

/// GUI running: queue the request and wait on the result (R2/R3).
fn dispatch_via_daemon(
    config_dir: &Path,
    op: CodingAgentOp,
    confirm_timeout: u64,
) -> Result<(), String> {
    let (requests_dir, results_dir) = ops::coding_agent_queue_directories(config_dir);

    let request_id = uuid::Uuid::new_v4().to_string();
    let request = CodingAgentRequest {
        request_id: request_id.clone(),
        created_at_ms: now_unix_ms(),
        op,
    };
    let request_path = ops::write_coding_agent_request(&requests_dir, &request)?;

    // Poll for the result up to the confirm timeout (check first, so a 0 timeout
    // does one non-blocking check).
    let deadline = Instant::now() + Duration::from_secs(confirm_timeout);
    loop {
        if let Some(result) = take_result(&results_dir, &request_id) {
            return finish_daemon_result(result);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    // Timeout: cancel by removing our own request file (R2/R3).
    match ops::cancel_coding_agent_request(&request_path) {
        Ok(()) => Err(format!(
            "GUI did not process the request within {confirm_timeout}s; \
             request cancelled (safe to retry)"
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // The poller already claimed it: bounded grace wait, then honest
            // unknown-state (do NOT report a safe cancel).
            grace_wait_for_result(&results_dir, &request_id)
        }
        Err(e) => Err(format!("failed to cancel request: {e}")),
    }
}

fn grace_wait_for_result(results_dir: &Path, request_id: &str) -> Result<(), String> {
    let deadline = Instant::now() + GRACE_WAIT;
    loop {
        if let Some(result) = take_result(results_dir, request_id) {
            return finish_daemon_result(result);
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    Err(
        "request was claimed by the GUI but no result arrived; the change may or may not have \
applied. Run `coding-agent show --id <id>` before retrying. Do NOT blind-retry."
            .to_string(),
    )
}

/// Read a result and best-effort delete the result file.
fn take_result(results_dir: &Path, request_id: &str) -> Option<CodingAgentResult> {
    ops::take_coding_agent_result(results_dir, request_id)
}

fn finish_daemon_result(result: CodingAgentResult) -> Result<(), String> {
    print_json(&daemon_result_json(result)?)
}

/// The stdout value of a daemon-path result; matches `outcome_json` of the direct path.
fn daemon_result_json(result: CodingAgentResult) -> Result<serde_json::Value, String> {
    if result.ok {
        let json = if let Some(p) = &result.profile {
            profile_result_json(result.op.as_deref().unwrap_or_default(), p)
        } else if let Some(id) = result.removed_id {
            serde_json::json!({ "ok": true, "op": "remove", "id": id })
        } else {
            serde_json::json!({ "ok": true, "op": result.op, "agent": result.agent })
        };
        Ok(json)
    } else {
        Err(result.error.unwrap_or_else(|| "request failed".to_string()))
    }
}

// ---- helpers ---------------------------------------------------------------

fn outcome_json(outcome: &CodingAgentOpOutcome) -> serde_json::Value {
    if let Some(p) = &outcome.profile {
        profile_result_json(outcome.op, p)
    } else if outcome.op == "remove" {
        serde_json::json!({ "ok": true, "op": "remove", "id": outcome.removed_id })
    } else {
        serde_json::json!({ "ok": true, "op": outcome.op, "agent": outcome.agent })
    }
}

fn profile_result_json(op: &str, p: &ProfileOutcome) -> serde_json::Value {
    serde_json::json!({ "ok": true, "op": op, "profile": p })
}

fn print_outcome(outcome: &CodingAgentOpOutcome) -> Result<(), String> {
    print_json(&outcome_json(outcome))
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize JSON: {e}"))?;
    crate::cli_println!("{}", json);
    Ok(())
}

fn blank_agent() -> AgentConfig {
    AgentConfig {
        preflight: None,
        preflight_timeout_seconds: None,
        id: String::new(),
        id_hash: None,
        id_hash_debug: None,
        label: String::new(),
        command: String::new(),
        color: DEFAULT_CUSTOM_COLOR.to_string(),
        // The position is assigned by the op layer on Add.
        order: None,
        envs: Vec::new(),
        isolated_home: false,
        instructions_filename: None,
        instructions_max_bytes: None,
        config_seed: None,
        context_regex: None,
        response_close_helpers: Default::default(),
        blocking_menus: None,
        backend: Default::default(),
    }
}

/// Rust port of `definitionToSeed` (agent-presets.ts): copy
/// label/command/color/envs/isolatedHome; carry instructionsFilename/configSeed
/// only when present; drop key/description/removable; id is minted by the caller.
fn definition_to_agent_seed(def: &CodingAgentDefinition) -> AgentConfig {
    AgentConfig {
        preflight: None,
        preflight_timeout_seconds: None,
        id: String::new(),
        id_hash: None,
        id_hash_debug: None,
        label: def.label.clone(),
        command: def.command.clone(),
        color: def.color.clone(),
        // The position is assigned by the op layer on Add.
        order: None,
        envs: def.envs.clone(),
        isolated_home: def.isolated_home,
        instructions_filename: def.instructions_filename.clone(),
        instructions_max_bytes: None,
        config_seed: def.config_seed.clone(),
        // Presets carry no context regex: it is per-agent user config with no
        // counterpart in a definition, so a seeded agent starts with the feature off.
        context_regex: None,
        response_close_helpers: Default::default(),
        blocking_menus: None,
        backend: Default::default(),
    }
}

/// `--config-seed-dest` implies enabled=true unless `--config-seed-enabled false`.
fn apply_seed_flags(agent: &mut AgentConfig, dest: Option<String>, enabled: Option<bool>) {
    if dest.is_none() && enabled.is_none() {
        return;
    }
    let mut seed = agent.config_seed.clone().unwrap_or(ConfigSeedConfig {
        enabled: true,
        dest: String::new(),
    });
    if let Some(dest) = dest {
        seed.dest = dest;
    }
    if let Some(enabled) = enabled {
        seed.enabled = enabled;
    }
    agent.config_seed = Some(seed);
}

fn apply_backend_flags(
    agent: &mut AgentConfig,
    backend: Option<CliBackendKind>,
    container_image: Option<String>,
) -> Result<(), String> {
    if backend == Some(CliBackendKind::Local) && container_image.is_some() {
        return Err("--backend local conflicts with --container-image".to_string());
    }
    if let Some(kind) = backend {
        agent.backend.kind = kind.into();
    }
    if let Some(image) = container_image {
        agent.backend.kind = SessionBackendKind::ContainerTransport;
        agent.backend.image = Some(normalize_container_image_input(
            &image,
            "--container-image",
        )?);
    }
    if agent.backend.kind == SessionBackendKind::LocalProcess {
        agent.backend.image = None;
    }
    Ok(())
}

fn backend_patch_fields(
    backend: Option<CliBackendKind>,
    container_image: Option<String>,
    clear_container_image: bool,
) -> Result<(Option<SessionBackendKind>, Option<String>, bool), String> {
    if clear_container_image && container_image.is_some() {
        return Err("--clear-container-image conflicts with --container-image".to_string());
    }
    let mut backend_kind = backend.map(SessionBackendKind::from);
    let mut clear_image = clear_container_image;
    let image = if let Some(image) = container_image {
        if backend == Some(CliBackendKind::Local) {
            return Err("--backend local conflicts with --container-image".to_string());
        }
        backend_kind = Some(SessionBackendKind::ContainerTransport);
        Some(normalize_container_image_input(
            &image,
            "--container-image",
        )?)
    } else {
        None
    };
    if backend_kind == Some(SessionBackendKind::LocalProcess) {
        clear_image = true;
    }
    Ok((backend_kind, image, clear_image))
}

/// Parse `--env KEY=VALUE` (C8): split on the FIRST `=`; missing `=` or an
/// invalid key is a CLI error (surfaced here, not via a poller round-trip).
fn parse_env_flags(raw: &[String]) -> Result<Vec<CodingAgentEnv>, String> {
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let (key, value) = item
            .split_once('=')
            .ok_or_else(|| format!("--env '{item}' must be KEY=VALUE"))?;
        validate_user_env_key(key, "--env")?;
        out.push(CodingAgentEnv {
            key: key.to_string(),
            value: value.to_string(),
            source: CodingAgentEnvSource::User,
            enabled: true,
        });
    }
    Ok(out)
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests;
