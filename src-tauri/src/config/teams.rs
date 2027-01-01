//! Team discovery, peer listing and agent name/FQN helpers.
//! `DiscoveredTeam` describes a team read from `_team_*/config.json`; `agent_fqn_from_path`
//! and its siblings derive names from a cwd; `resolve_agent_target` (via `membership`) maps a
//! `--to` target to a replica and reports a `ResolutionError` if it cannot.
//! `lean_peers` returns the `list-peers-lean` view (`LeanPeerInfo`).
//! Discovery only reads the filesystem; it never creates teams or rooms.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use self::peer_projection::{is_false, LeanPeerInfo};
use crate::config::ac_root::has_ac_root;
use crate::config::agent_config::CodingAgentEntry;
use crate::config::peer_status::PeerSessionIndex;

mod discovery;
mod identity;
mod membership;
pub(crate) mod peer_projection;
mod replica;
mod routes;

#[cfg(all(test, windows))]
pub(crate) use self::discovery::create_test_junction;
pub(crate) use self::discovery::detect_wg_replica;
pub use self::discovery::discover_teams;
pub(crate) use self::discovery::discover_teams_for_cli;
pub(crate) use self::discovery::discover_teams_from_project_paths;
#[cfg(all(test, windows))]
use self::discovery::discover_teams_in_project;
pub(crate) use self::discovery::discover_teams_in_project_filtered;
#[cfg(test)]
use self::discovery::note_missing_team_config;
#[cfg(test)]
pub(crate) use self::identity::WgReplicaInfo;
pub use self::identity::{
    agent_fqn_from_path, project_from_path, split_project_prefix, workgroup_and_agent_from_path,
    DiscoveredTeam, ResolutionError,
};
use self::identity::{enumerate_project_dirs, is_valid_wg_local_shape, PeerRow};
#[cfg(all(test, unix))]
use self::identity::{enumerate_project_dirs_strict, ProjectOrigin};
pub use self::membership::can_communicate;
pub use self::membership::is_any_coordinator;
pub use self::membership::is_coordinator_for_cwd;
#[cfg(test)]
use self::membership::is_in_team;
pub use self::membership::resolve_agent_target;
#[cfg(test)]
use self::membership::{extract_wg_team, is_coordinator};
pub use self::replica::resolve_wg_coordinator_replica;
pub(crate) use self::replica::validate_pty_input_target_syntax;
pub(crate) use self::replica::validate_terminal_snapshot_target_syntax;
pub use self::replica::verified_wg_coordinator_target;
pub use self::replica::PtyInputAuthorityKind;
#[cfg(test)]
use self::replica::TerminalSnapshotAuthorityKind;
pub(crate) use self::replica::TerminalSnapshotTargetIdentity;
pub use self::replica::VerifiedPtyInputIdentity;
pub use self::replica::VerifiedPtyInputRoute;
pub use self::replica::VerifiedTerminalSnapshotRoute;
#[cfg(test)]
use self::replica::{identity_compare_key, logical_path_resolve, team_members};
pub(crate) use self::routes::discover_verified_terminal_snapshot_targets;
pub(crate) use self::routes::discover_verified_terminal_snapshot_targets_counted;
pub(crate) use self::routes::pty_input_create_gate_key_from_cwd;
#[cfg(all(test, unix))]
use self::routes::resolve_pty_input_target;
pub(crate) use self::routes::strict_wg_replica_anchor_from_cwd;
pub use self::routes::verify_pty_input_coordinator_root;
pub(crate) use self::routes::verify_pty_input_replica_cwd;
pub use self::routes::verify_pty_input_route;
pub(crate) use self::routes::verify_terminal_snapshot_root_identity;
pub(crate) use self::routes::verify_terminal_snapshot_route;
pub(crate) use self::routes::SnapshotDiscoverySkips;

/// Decides close-session authority for an authenticated sender and a resolved target.
/// `project_paths` is the caller's active registered list. `session_cwds` are the working
/// directories of every session the caller can see, in any status; the CLI sees none.
pub(crate) fn authorize_close_session(
    sender: &str,
    target: &str,
    project_paths: &[String],
    session_cwds: &[String],
) -> Result<(), String> {
    let mut teams = Vec::new();
    if let (Some(project), local) = split_project_prefix(target)
        && is_valid_wg_local_shape(local)
        && let Some(dir) = unique_close_project(project, target, project_paths, session_cwds)?
    {
        discover_teams_in_project_filtered(&dir, &mut teams, |_| true);
    }
    self::membership::check_close_session_role(sender, target, &teams).map_err(str::to_string)
}

/// Returns the registered directory named `project`, if any. Rejects when two different
/// directories are found, or when a counted session's project directory cannot be identified.
fn unique_close_project(
    project: &str,
    target: &str,
    project_paths: &[String],
    session_cwds: &[String],
) -> Result<Option<PathBuf>, String> {
    use crate::filesystem::projects::canonical_project_path;
    let mut identities = std::collections::HashSet::new();
    let mut registered = None;
    // Same scan as team discovery; it skips what it cannot read, as discovery does.
    for (name, dir) in enumerate_project_dirs(project_paths) {
        if name == project
            && let Ok(identity) = canonical_project_path(&dir)
        {
            identities.insert(identity);
            registered = registered.or(Some(dir));
        }
    }
    let mut unverifiable = None;
    for cwd in session_cwds {
        let project_dir = crate::config::ac_root::find_ac_root_ancestor(Path::new(cwd))
            .and_then(|ac_root| ac_root.parent().map(Path::to_path_buf));
        let fqn = agent_fqn_from_path(cwd);
        let in_project = project_dir.as_deref().is_some_and(|dir| {
            dir.file_name().and_then(std::ffi::OsStr::to_str) == Some(project)
                && fqn
                    .strip_prefix(project)
                    .and_then(|rest| rest.strip_prefix(':'))
                    .is_some_and(is_valid_wg_local_shape)
        });
        if fqn != target && !in_project {
            continue;
        }
        match project_dir
            .filter(|dir| has_ac_root(dir))
            .map(|d| canonical_project_path(&d))
        {
            Some(Ok(identity)) => {
                identities.insert(identity);
            }
            _ => unverifiable = unverifiable.or(Some(cwd.as_str())),
        }
    }
    if identities.len() > 1 {
        return Err(format!(
            "close-session rejected: project name '{project}' is ambiguous because more than \
             one known project uses it; no session was closed"
        ));
    }
    if let Some(cwd) = unverifiable {
        return Err(format!(
            "close-session rejected: cannot find the project of the listed session at '{cwd}', \
             which counts for project name '{project}'; no session was closed"
        ));
    }
    Ok(registered)
}

/// Returns the single registered project directory named `project`, deduplicated
/// by canonical path. Rejects when zero or more than one distinct registered
/// project shares that name.
pub(crate) fn unique_registered_project_dir(
    project: &str,
    project_paths: &[String],
) -> Result<PathBuf, String> {
    use crate::filesystem::projects::canonical_project_path;
    let mut identities = std::collections::HashSet::new();
    let mut matched = None;
    for (name, dir) in enumerate_project_dirs(project_paths) {
        if name != project {
            continue;
        }
        if let Ok(identity) = canonical_project_path(&dir) {
            if identities.insert(identity) && matched.is_none() {
                matched = Some(dir);
            }
        }
    }
    match identities.len() {
        0 => Err(format!(
            "Project '{project}' not found in registered projects"
        )),
        1 => matched.ok_or_else(|| format!("Project '{project}' not found in registered projects")),
        _ => Err(format!(
            "Project name '{project}' is ambiguous across registered projects"
        )),
    }
}

/// Resolves `<project>:<room>` to its verified room orchestrator FQN and
/// on-disk replica directory within the uniquely registered `project`.
pub(crate) fn resolve_room_orchestrator_target(
    project: &str,
    room: &str,
    project_paths: &[String],
) -> Result<(String, PathBuf), String> {
    let project_dir = unique_registered_project_dir(project, project_paths)?;
    let ac_root = crate::config::ac_root::existing_ac_root(&project_dir)
        .ok_or_else(|| format!("Project '{project}' has no Project AC Root directory"))?;
    let wg_dir = ac_root.join(room);
    let resolved = resolve_wg_coordinator_replica(&ac_root, &wg_dir).ok_or_else(|| {
        format!("No verified orchestrator replica found for room '{project}:{room}'")
    })?;
    Ok((
        format!("{project}:{room}/{}", resolved.agent_name),
        resolved.replica_dir,
    ))
}

/// Resolves `<project>:<room>/<agent>` strictly within the uniquely registered
/// `project`, returning `(canonical_fqn, replica_dir, is_orchestrator)`.
pub(crate) fn resolve_room_replica_target(
    project: &str,
    room: &str,
    agent: &str,
    project_paths: &[String],
) -> Result<(String, PathBuf, bool), String> {
    let project_dir = unique_registered_project_dir(project, project_paths)?;
    let ac_root = crate::config::ac_root::existing_ac_root(&project_dir)
        .ok_or_else(|| format!("Project '{project}' has no Project AC Root directory"))?;
    let fqn = format!("{project}:{room}/{agent}");
    let scoped = [project_dir.to_string_lossy().into_owned()];
    let canonical_fqn = resolve_agent_target(&fqn, &scoped).map_err(|err| err.to_string())?;
    let wg_dir = ac_root.join(room);
    let replica_dir = wg_dir.join(format!("__agent_{agent}"));
    if !crate::filesystem::projects::project_path_is_dir(&replica_dir) {
        return Err(format!(
            "Replica directory for '{fqn}' not found under registered project '{project}'"
        ));
    }
    let is_orchestrator =
        resolve_wg_coordinator_replica(&ac_root, &wg_dir).is_some_and(|c| c.agent_name == agent);
    Ok((canonical_fqn, replica_dir, is_orchestrator))
}

/// Maximum length (in Unicode chars) of `roleSummary`, **including any
/// trailing ellipsis**. Any input longer than this limit is truncated to
/// `ROLE_SUMMARY_MAX - 1` chars plus `…`, so the final string is always
/// `≤ ROLE_SUMMARY_MAX` chars.
///
/// Chosen to be:
///   - long enough to convey a one-line role hint;
///   - short enough that a list of 20 peers stays under ~5 KB of JSON
///     worst-case (multi-byte scripts like CJK), well within the 32 KB
///     notification-line budget agents have to read.
pub(crate) const ROLE_SUMMARY_MAX: usize = 80;

/// Compute a single-line, length-capped summary from a full `role` string.
///
/// - Takes the first non-empty trimmed line.
/// - Returns `""` for empty/whitespace-only input, the documented
///   "no-role" sentinels, or the standard `AgentsCommander` CLAUDE.md
///   preamble openings (which are uniform across replicas and carry no
///   role-hint signal).
/// - If the surviving line is ≤ `ROLE_SUMMARY_MAX` chars, returns it
///   unchanged.
/// - Otherwise returns the first `ROLE_SUMMARY_MAX - 1` chars followed by
///   `…`, so the result is always ≤ `ROLE_SUMMARY_MAX` chars total.
///
/// Note: `roleSummary` is best-effort. When a peer's role document has no
/// `## Role` section (or no `# Role:` heading for WG replicas), the field
/// reflects the first non-heading lines that `extract_role_section` falls
/// back to — which may not be a true role description. Treat the field as
/// a hint, not authoritative.
pub(crate) fn lean_role_summary(role: &str) -> String {
    const NO_ROLE_SENTINELS: &[&str] = &["No role description available.", "Room replica agent."];
    // Standard AgentsCommander preamble openings. These appear verbatim in
    // every replica's CLAUDE.md by design, so when they surface through the
    // `extract_role_section` fallback they carry no discriminating signal —
    // suppress them rather than ship 20 peers with identical roleSummary.
    const PREAMBLE_PREFIXES: &[&str] = &[
        "You are running inside an AgentsCommander session",
        "# AgentsCommander Context",
    ];

    let line = role
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");

    if line.is_empty() || NO_ROLE_SENTINELS.contains(&line) {
        return String::new();
    }
    if PREAMBLE_PREFIXES.iter().any(|p| line.starts_with(p)) {
        return String::new();
    }

    let char_count = line.chars().count();
    if char_count <= ROLE_SUMMARY_MAX {
        return line.to_string();
    }
    // Truncate to MAX-1 chars + ellipsis → exactly MAX chars total.
    let truncated: String = line.chars().take(ROLE_SUMMARY_MAX - 1).collect();
    format!("{truncated}…")
}

impl From<&PeerInfo> for LeanPeerInfo {
    fn from(p: &PeerInfo) -> Self {
        LeanPeerInfo {
            name: p.name.clone(),
            working: p.working,
            session_status: p.session_status.clone(),
            waiting_for_input: p.waiting_for_input,
            blocked_menu: p.blocked_menu,
            blocked_menu_message: p.blocked_menu_message.clone(),
            reachable: p.reachable,
            teams: p.teams.clone(),
            role_summary: lean_role_summary(&p.role),
            context_percent: p.context_percent,
            agent: p.agent.clone(),
            profile: p.profile.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PeerInfo {
    pub(crate) name: String,
    pub(crate) path: String,
    /// Legacy: "active" iff working==true, else "unknown".
    /// Preserved verbatim for callers that string-match the old field.
    /// New callers should read `working` / `sessionStatus`.
    pub(crate) status: String,
    pub(crate) role: String,
    pub(crate) teams: Vec<String>,
    pub(crate) reachable: bool,
    pub(crate) last_coding_agent: Option<String>,

    // ── NEW ────────────────────────────────────────────
    /// True iff the peer has a matching session in Running or Active
    /// state AND `waiting_for_input == false`. Mirrors the sidebar
    /// `running-peer` badge predicate (ProjectPanel.tsx:780-786).
    pub(crate) working: bool,
    /// Fine-grained status. One of:
    ///   "active"   — `SessionStatus::Active` (focused session)
    ///   "running"  — `SessionStatus::Running`
    ///   "idle"     — `SessionStatus::Idle`
    ///   "waiting"  — matching live session (`Active`, `Running`, or `Idle`)
    ///                with `waiting_for_input == true` (an `Exited` row still
    ///                reports `"exited"`, mirroring `sessionActivity()` in
    ///                `session-activity.ts`)
    ///   "exited"   — `SessionStatus::Exited(_)`
    ///   "none"     — no session matches this peer (WG peers match by
    ///                name+cwd, non-WG peers match by cwd only)
    pub(crate) session_status: String,
    /// UUID of the matched session, when one was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) session_id: Option<String>,
    /// True if the matched live session has `waiting_for_input`; false when
    /// the session is exited or no session matches.
    pub(crate) waiting_for_input: bool,
    /// True when the matched session is parked on a blocking terminal
    /// menu (a folder-trust prompt detected by the #1646/#1647 menu guard).
    /// OMITTED entirely when the session is not blocked, so existing consumers
    /// are unaffected. `working`, `sessionStatus` and `waitingForInput` keep
    /// their normal values in this state: the blocked condition is communicated
    /// ONLY through this field and `blockedMenuMessage`.
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) blocked_menu: bool,
    /// The agent-specific notice for that menu, e.g. "codex is waiting
    /// for you to answer the folder-trust menu in this terminal". Omitted when
    /// the session is not blocked or the row carries no message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) blocked_menu_message: Option<String>,
    /// Exit code, present iff `session_status` == "exited".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) exit_code: Option<i32>,
    /// The peer's live context-usage percent (0-100), the same figure
    /// the Sidebar badge shows, read from the matched session's persisted row.
    /// Omitted when there is no reading (agent has no `context_regex`, the
    /// session was not sampled yet, or no session matches this peer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) context_percent: Option<u8>,
    /// Effective coding-agent id of the peer's chosen live session (the
    /// session the peer status was computed from). None when no session matched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) agent: Option<String>,
    /// Effective profile letter of that session (post-fallback). None when no
    /// session matched or the session is not an agent session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) profile: Option<String>,
    // ────────────────────────────────────────────────────────────────
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub(crate) coding_agents: HashMap<String, CodingAgentEntry>,
}

impl From<PeerRow> for PeerInfo {
    fn from(row: PeerRow) -> Self {
        Self {
            name: row.name,
            path: row.path,
            role: row.role,
            teams: row.teams,
            reachable: row.reachable,
            last_coding_agent: row.last_coding_agent,
            coding_agents: row.coding_agents,
            status: row.session.status_legacy.to_string(),
            working: row.session.working,
            session_status: row.session.session_status.to_string(),
            session_id: row.session.session_id,
            waiting_for_input: row.session.waiting_for_input,
            blocked_menu: row.session.blocked_menu,
            blocked_menu_message: row.session.blocked_menu_message,
            exit_code: row.session.exit_code,
            context_percent: row.session.context_percent,
            agent: row.session.agent_id,
            profile: row.session.effective_profile,
        }
    }
}

fn peer_infos(rows: Vec<PeerRow>) -> Vec<PeerInfo> {
    rows.into_iter().map(PeerInfo::from).collect()
}

pub(crate) fn discover_peers<I: PeerSessionIndex>(root: &str) -> Result<Vec<PeerInfo>, String> {
    self::discovery::discover_peers::<I>(root).map(peer_infos)
}

#[cfg(test)]
pub(crate) fn discover_wg_peers<I: PeerSessionIndex>(
    wg: WgReplicaInfo,
    project_paths: &[String],
) -> Vec<PeerInfo> {
    peer_infos(self::discovery::discover_wg_peers::<I>(wg, project_paths))
}

#[cfg(test)]
pub(crate) fn discover_root_coordinator_peers_from_project_paths<I: PeerSessionIndex>(
    project_paths: &[String],
) -> Vec<PeerInfo> {
    peer_infos(
        self::discovery::discover_root_coordinator_peers_from_project_paths::<I>(project_paths),
    )
}

#[cfg(test)]
pub(crate) fn build_root_agent_synthetic_peer(
    wg: &WgReplicaInfo,
    project_paths: &[String],
) -> Option<PeerInfo> {
    self::routes::build_root_agent_synthetic_peer(wg, project_paths).map(PeerInfo::from)
}

#[cfg(test)]
pub(crate) fn temp_room_peers_in(base: &Path) -> Vec<PeerInfo> {
    peer_infos(self::routes::temp_room_peers_in(base))
}

/// §8.2 - public in-process `list-peers-lean` for the in-daemon API.
///
/// Runs the SAME discovery as `execute_lean` (WG-replica / origin / root
/// dispatch) and the SAME `reachable` computation (via `can_communicate`),
/// returning the lean projection directly instead of printing to stdout. The
/// API handler calls this with the caller's bound replica root, so an API
/// `peers` response is byte-identical to the CLI's for the same fixture. Keeps
/// `PeerInfo` and `discover_peers` private; only `LeanPeerInfo` is exposed.
pub fn lean_peers<I: PeerSessionIndex>(root: &str) -> Result<Vec<LeanPeerInfo>, String> {
    let peers = discover_peers::<I>(root)?;
    Ok(peers.iter().map(LeanPeerInfo::from).collect())
}

#[cfg(test)]
mod tests;
