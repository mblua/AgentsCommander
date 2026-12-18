//! Team, project and peer identities, paths and role metadata.
//! Discovery and authority decisions belong to the sibling modules.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::config::ac_root::{find_ac_root_segment, has_ac_root};
use crate::config::agent_config::CodingAgentEntry;
use crate::config::instructions_filename::CLAUDE_MD_FILE_NAME;
use crate::config::peer_status::PeerStatus;

/// A team discovered from `_team_*/config.json` in Project AC Root directories.
#[derive(Debug, Clone)]
pub struct DiscoveredTeam {
    pub name: String,
    /// Project folder this team was discovered in (dir name, not path). Forms
    /// the left-hand side of the canonical FQN for WG replicas matched to this
    /// team, and gates cross-project leakage in WG-aware membership checks.
    pub project: String,
    /// Agent display names in "project/agent" format (from `resolve_agent_ref`).
    /// Index-aligned with `agent_paths` — both vecs always have the same length.
    pub agent_names: Vec<String>,
    /// Absolute paths to agent directories (resolved from team config refs).
    /// `None` entries mean the directory was not found on disk.
    pub agent_paths: Vec<Option<PathBuf>>,
    /// Coordinator display name
    pub coordinator_name: Option<String>,
    /// Absolute path to coordinator directory
    pub coordinator_path: Option<PathBuf>,
}

/// Derive agent name (parent/folder) from a path, stripping `__agent_`/`_agent_` prefixes.
pub fn agent_name_from_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let components: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    if components.len() >= 2 {
        let parent = components[components.len() - 2];
        let last = components[components.len() - 1];
        let stripped = last
            .strip_prefix("__agent_")
            .or_else(|| last.strip_prefix("_agent_"))
            .unwrap_or(last);
        format!("{parent}/{stripped}")
    } else {
        normalized
    }
}

/// Split a possibly-qualified agent name into (project, local) parts.
/// Returns `(None, name)` when no `:` separator is present (backward-compat path).
pub fn split_project_prefix(name: &str) -> (Option<&str>, &str) {
    match name.split_once(':') {
        Some((proj, local)) if !proj.is_empty() && !local.is_empty() => (Some(proj), local),
        _ => (None, name),
    }
}

/// Derive the fully-qualified agent name from a CWD.
///
/// - WG replica CWD `<...>/<project>/.ac/wg-N-team/__agent_alice[/...]`
///   → `<project>:wg-N-team/alice`
/// - Non-WG CWD `<...>/<project>/<agent>`
///   → `<project>/<agent>` (unchanged from `agent_name_from_path`)
///
/// Uses `rposition` so a pathological path containing an earlier workspace
/// segment (e.g. `C:/.ac/repos/proj/.ac/wg-1-devs/__agent_x`) anchors
/// on the right-most occurrence — the identity anchor. Subdirectories inside
/// a replica (`.ac/wg-1-devs/__agent_alice/some/deep`) resolve to the
/// owning replica's FQN, consistent with "alice owns her subdirs".
pub fn agent_fqn_from_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();

    if let Some(ac_idx) = find_ac_root_segment(&parts) {
        if ac_idx > 0 && ac_idx + 2 < parts.len() {
            let project = parts[ac_idx - 1];
            let wg = parts[ac_idx + 1];
            let agent_dir = parts[ac_idx + 2];
            if crate::config::entity_prefix::has_entity_prefix(wg)
                && agent_dir.starts_with("__agent_")
            {
                let agent = agent_dir.strip_prefix("__agent_").unwrap_or(agent_dir);
                return format!("{project}:{wg}/{agent}");
            }
        }
    }

    agent_name_from_path(path)
}

/// Derive the `(workgroup, agent)` identity from a CWD for the Resource
/// Monitor's human-readable agent-group label.
///
/// - WG replica CWD `<...>/<project>/.ac/wg-N-team/__agent_alice[/...]`
///   becomes `(Some("wg-N-team"), Some("alice"))`.
/// - Any other shape (origin agent, root agent, ad-hoc shell, unparseable)
///   becomes `(None, None)`.
///
/// Anchors on the right-most `.ac` workspace segment via `find_ac_root_segment`,
/// identical to `agent_fqn_from_path`, so subdirectories inside a replica resolve
/// to the owning replica's identity. The workgroup is the bare `wg-N-team` segment
/// (not project-prefixed), and the agent is the replica dir with `__agent_` stripped.
/// The root-agent label fallback is applied by the caller (which knows
/// `is_root_agent`); this returns only the raw pair and never panics.
pub fn workgroup_and_agent_from_path(path: &str) -> (Option<String>, Option<String>) {
    let normalized = path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();

    if let Some(ac_idx) = find_ac_root_segment(&parts) {
        if ac_idx + 2 < parts.len() {
            let wg = parts[ac_idx + 1];
            let agent_dir = parts[ac_idx + 2];
            if crate::config::entity_prefix::has_entity_prefix(wg)
                && agent_dir.starts_with("__agent_")
            {
                let agent = agent_dir.strip_prefix("__agent_").unwrap_or(agent_dir);
                return (Some(wg.to_string()), Some(agent.to_string()));
            }
        }
    }

    (None, None)
}

/// Derive the project folder name from a CWD: the directory immediately
/// preceding the `.ac` workspace segment. Mirrors the project anchor used by
/// `agent_fqn_from_path`. Returns `None` when there is no workspace
/// segment (origin agents, ad-hoc shells) or `.ac` is the first segment.
///
/// Deliberately more permissive than `workgroup_and_agent_from_path`: it
/// returns `Some(project)` for ANY cwd with a `.ac` segment that has a parent,
/// so root agents (`<proj>/.ac/ac-root-agent`) and origin/matrix agents
/// (`<proj>/.ac/_agent_x`) also carry a project even when their wg/agent are
/// `None`. Only a cwd with no `.ac` segment at all yields `None`.
pub fn project_from_path(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let ac_idx = find_ac_root_segment(&parts)?;
    (ac_idx > 0).then(|| parts[ac_idx - 1].to_string())
}

// ── FQN resolution (shared between CLI and mailbox — §AR2-shared) ──

/// Error type for `resolve_agent_target`. Each variant carries the data needed to
/// produce an actionable user message via `thiserror::Display`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResolutionError {
    /// Target string is neither FQN (contains `:`), nor a WG-local-form
    /// (`wg-N-team/agent`), nor a bare agent name. Examples: empty, contains
    /// path separators, has >1 colons, qualified but RHS has wrong shape.
    #[error("target '{0}' is not a valid agent name shape")]
    InvalidShape(String),

    /// Target is fully qualified (`proj:wg-N/agent`) but no matching replica
    /// exists on disk under the `project_paths` scan.
    #[error("target '{0}' is qualified but not found in any known project")]
    UnknownQualified(String),

    /// Target is unqualified (WG-local) and scan found zero matching replicas.
    #[error("target '{0}' not found in any known project")]
    NoMatch(String),

    /// Target is unqualified and matches >1 replica across projects. Candidates
    /// are FQN so the user can re-issue the command with a project-qualified form.
    #[error("target '{target}' is ambiguous; candidates: {}", candidates.join(", "))]
    Ambiguous {
        target: String,
        candidates: Vec<String>,
    },

    /// Target's agent segment starts with the on-disk replica/matrix prefix
    /// (`__agent_` or `_agent_`) — i.e. the caller passed a filesystem directory
    /// name instead of a peer FQN. Common Codex-agent fallback bug when
    /// `list-peers` returned empty.
    #[error(
        "target '{0}' looks like a filesystem directory name, not a peer FQN. \
         Use the 'name' field from `list-peers-lean` (e.g. 'project:room-N-team/agent' \
         for Room replicas, 'project/agent' for origin agents). Directory names \
         like '__agent_*' or '_agent_*' are NEVER valid --to values."
    )]
    LooksLikeFilesystemDir(String),
}

/// Does the agent segment of `target` start with the on-disk replica/matrix
/// prefix? Checks the right-hand-most `/`-delimited segment after stripping
/// an optional `proj:` prefix — catches `__agent_x`, `proj/__agent_x`,
/// `wg-1-team/__agent_x`, and `proj:wg-1-team/__agent_x` alike.
pub(crate) fn agent_segment_is_filesystem_dir(target: &str) -> bool {
    let after_colon = target.split_once(':').map_or(target, |(_, l)| l);
    let agent = after_colon.rsplit_once('/').map_or(after_colon, |(_, a)| a);
    agent.starts_with("__agent_") || agent.starts_with("_agent_")
}

/// Validate that a qualified target's right-hand side is shaped
/// `wg-<digits>-<team>/<agent>` (§G2-7 optional hardening). Returns true on match.
pub(crate) fn is_valid_wg_local_shape(local: &str) -> bool {
    let Some((prefix, agent)) = local.split_once('/') else {
        return false;
    };
    if agent.is_empty() {
        return false;
    }
    let Some(rest) = crate::config::entity_prefix::strip_entity_prefix(prefix) else {
        return false;
    };
    let Some((digits, team)) = rest.split_once('-') else {
        return false;
    };
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) && !team.is_empty()
}

/// Enumerate project folders reachable from `project_paths`, mirroring the
/// base-plus-immediate-non-dot-children scan in `discover_teams_in_project`.
/// Returns `(project_folder_name, project_dir_path)` pairs.
pub(crate) fn enumerate_project_dirs(project_paths: &[String]) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for rp in project_paths {
        let base = Path::new(rp);
        if !crate::filesystem::projects::project_path_is_dir(base) {
            continue;
        }

        // Include base itself if it contains a Project AC Root.
        if has_ac_root(base) {
            if let Some(name) = base.file_name().and_then(std::ffi::OsStr::to_str) {
                out.push((name.to_string(), base.to_path_buf()));
            }
        }

        // Plus immediate non-dot children that contain a Project AC Root.
        let _ = crate::filesystem::projects::visit_project_kind_children(base, |entry| {
            if let Ok(p) = entry {
                if !crate::filesystem::projects::project_path_is_dir(&p) {
                    return std::ops::ControlFlow::Continue(());
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.starts_with('.') {
                    return std::ops::ControlFlow::Continue(());
                }
                if has_ac_root(&p) {
                    out.push((name.to_string(), p));
                }
            }
            std::ops::ControlFlow::Continue(())
        });
    }
    out
}

pub(crate) fn strict_project_ac_root(project: &Path) -> Result<Option<PathBuf>, String> {
    let ac_root = project.join(crate::config::ac_root::CANONICAL_AC_ROOT_DIR);
    if !crate::filesystem::projects::project_ac_root_try_exists(&ac_root)
        .map_err(|_| "unsafe_path".to_string())?
    {
        return Ok(None);
    }
    let identity = crate::path_identity::verify_directory(&ac_root)?;
    if identity
        .canonical_path
        .file_name()
        .and_then(|value| value.to_str())
        != Some(crate::config::ac_root::CANONICAL_AC_ROOT_DIR)
    {
        return Err("unsafe_path".to_string());
    }
    Ok(Some(ac_root))
}

/// Where a candidate project directory came from. A caller-supplied
/// (`Configured`) path stays fail-closed; a `ScannedChild` found by walking the
/// caller's tree is skipped and counted when it fails identity verification
///.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProjectOrigin {
    Configured,
    ScannedChild,
}

pub(crate) fn enumerate_project_dirs_strict(
    project_paths: &[String],
    skipped_children: &mut usize,
) -> Result<Vec<(String, PathBuf, ProjectOrigin)>, String> {
    if project_paths.len() > 1_024 {
        return Err("invalid_target".to_string());
    }
    let mut out = Vec::new();
    let mut scanned_entries = 0usize;
    for configured in project_paths {
        if configured.is_empty() || configured.contains('\0') {
            return Err("unsafe_path".to_string());
        }
        let base_identity = crate::path_identity::verify_directory(Path::new(configured))?;
        let base = base_identity.canonical_path;
        if strict_project_ac_root(&base)?.is_some() {
            let name = base
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .ok_or_else(|| "unsafe_path".to_string())?;
            out.push((name.to_string(), base.clone(), ProjectOrigin::Configured));
        }
        crate::filesystem::projects::visit_team_project_children_strict(
            &base,
            &mut scanned_entries,
            |name, child| {
                // A scanned neighbour that fails identity verification is
                // irrelevant to the caller's request and can never be emitted as a
                // target, so it is skipped and counted instead of aborting the
                // whole scan. The caller-supplied path at the top of this loop
                // stays fail-closed.
                let Ok(child_identity) = crate::path_identity::verify_directory(&child) else {
                    *skipped_children = skipped_children.saturating_add(1);
                    return Ok(());
                };
                let Ok(child_ac_root) = strict_project_ac_root(&child_identity.canonical_path)
                else {
                    *skipped_children = skipped_children.saturating_add(1);
                    return Ok(());
                };
                if child_ac_root.is_some() {
                    out.push((
                        name,
                        child_identity.canonical_path,
                        ProjectOrigin::ScannedChild,
                    ));
                    if out.len() > 1_024 {
                        return Err("invalid_target".to_string());
                    }
                }
                Ok(())
            },
        )?;
    }
    Ok(out)
}

// Shadow `agent_name_from_path`/`strip_agent_prefix` removed — canonical
// helpers live in `config::teams::identity` (§AR2-order step 7 / §DR2). Origin agents
// use `agent_name_from_path` (project/agent); WG replicas use
// `agent_fqn_from_path` (project:wg-N/agent).

/// Extract a role description from markdown content: finds the `## Role` section
/// and returns up to 3 lines. Falls back to the first `fallback_lines` non-heading lines.
pub(crate) fn extract_role_section(
    content: &str,
    fallback_lines: usize,
    default_msg: &str,
) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut in_role = false;
    let mut role_lines: Vec<&str> = Vec::new();

    for line in &lines {
        if line.starts_with("## Role Prompt") || line.starts_with("## Role") {
            in_role = true;
            continue;
        }
        if in_role {
            if line.starts_with("## ") || line.starts_with("---") {
                break;
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                role_lines.push(trimmed);
            }
        }
    }

    if !role_lines.is_empty() {
        return role_lines.into_iter().take(3).collect::<Vec<_>>().join(" ");
    }

    let fallback: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .take(fallback_lines)
        .collect();

    if fallback.is_empty() {
        default_msg.to_string()
    } else {
        fallback.join(" ")
    }
}

/// Read role from CLAUDE.md: extract ## Role section, or first 5 lines.
pub(crate) fn read_role(repo_path: &str) -> String {
    let claude_md = Path::new(repo_path).join(CLAUDE_MD_FILE_NAME);
    match crate::filesystem::documents::read_repository_role(&claude_md) {
        Ok(content) => extract_role_section(&content, 5, "No role description available."),
        Err(_) => "No role description available.".to_string(),
    }
}

pub(crate) struct WgReplicaInfo {
    pub(crate) my_agent_name: String,
    pub(crate) my_wg_name: String,
    pub(crate) my_wg_dir: PathBuf,
    pub(crate) ac_root: PathBuf,
    /// Project folder name (the dir containing the Project AC Root). Forms the
    /// LHS of the canonical FQN for WG replicas.
    pub(crate) my_project: String,
}

pub(crate) struct PeerRow {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) role: String,
    pub(crate) teams: Vec<String>,
    pub(crate) reachable: bool,
    pub(crate) last_coding_agent: Option<String>,
    pub(crate) coding_agents: HashMap<String, CodingAgentEntry>,
    pub(crate) session: PeerStatus,
}
