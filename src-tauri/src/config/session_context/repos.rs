//! Repo and agent paths, shared directories and cache keys.
use crate::filesystem::directories;

use std::path::Path;
pub(crate) fn resolved_paths_include_path(
    resolved_paths: &[(String, std::path::PathBuf)],
    candidate: &std::path::Path,
) -> bool {
    resolved_paths.iter().any(|(_, path)| {
        if path == candidate {
            return true;
        }

        match (
            crate::filesystem::session_context::canonical_context_source(path),
            crate::filesystem::session_context::canonical_context_source(candidate),
        ) {
            (Ok(left), Ok(right)) => left == right,
            _ => false,
        }
    })
}

pub(crate) fn has_agent_matrix_dir_name(path: &Path) -> bool {
    path.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|name| name.starts_with("_agent_"))
}

pub(crate) fn path_parent_is_ac_root(path: &Path) -> bool {
    path.parent()
        .and_then(std::path::Path::file_name)
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(crate::config::ac_root::is_ac_root_name)
}

/// True only for an ORIGIN Agent Matrix: a real (non-symlink) `_agent_*`
/// directory whose canonical parent is a workspace directory.
///
/// The memory rotation (`config::agent_memory`) is the second consumer and
/// depends on both halves of that contract. It relies on the `_agent_` prefix to
/// reject every `__agent_*` replica, including the `role_experiment` replicas
/// that do carry a `memory/` of their own (`cli/role_experiment.rs:2259-2267`),
/// and on the `ac-root-agent` name failing the prefix so the Root Agent is never
/// rotated (D6). Widening either half silently widens what rotation may move.
pub(crate) fn is_canonical_agent_matrix_dir(cwd: &str) -> bool {
    let path = Path::new(cwd);
    if !has_agent_matrix_dir_name(path) {
        return false;
    }

    let Ok(metadata) = crate::filesystem::session_context::inspect_context_source(path) else {
        return false;
    };
    let file_type = metadata.file_type();
    if !metadata.is_dir() || file_type.is_symlink() {
        return false;
    }

    let Ok(canonical_path) = crate::filesystem::session_context::canonical_context_source(path)
    else {
        return false;
    };
    has_agent_matrix_dir_name(&canonical_path) && path_parent_is_ac_root(&canonical_path)
}

pub(crate) fn is_agent_dir(cwd: &str) -> bool {
    is_replica_agent_dir(cwd)
        || is_canonical_agent_matrix_dir(cwd)
        || super::super::root_agent::is_root_agent_dir_name(cwd)
}

/// Build the `GIT_CEILING_DIRECTORIES` value for agent sessions rooted in a Project AC Root.
/// This blocks Git from traversing upward into the parent project repo when the
/// current directory is an agent matrix, a WG replica, or a descendant of those roots.
pub fn git_ceiling_directories_for_session_root(cwd: &str) -> Option<String> {
    if !is_agent_dir(cwd) {
        return None;
    }

    let cwd_path = std::path::Path::new(cwd);
    let mut ordered: Vec<std::path::PathBuf> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push_unique = |path: std::path::PathBuf| {
        let canonical = canonical_or_original(&path);
        let key = display_path(&canonical);
        if seen.insert(key) {
            ordered.push(canonical);
        }
    };

    if let Some(ac_root) = find_ac_root(cwd_path) {
        push_unique(ac_root);
    }

    push_unique(cwd_path.to_path_buf());

    match resolve_replica_matrix_root(cwd) {
        Ok(Some(matrix_root)) => push_unique(std::path::PathBuf::from(matrix_root)),
        Ok(None) => {}
        Err(e) => {
            log::warn!(
                "[session_context] Rejected invalid WG replica identity while building Git ceiling \
                    for '{cwd}': {e}"
            );
        }
    }

    if ordered.is_empty() {
        return None;
    }

    std::env::join_paths(ordered.iter())
        .ok()
        .map(|paths| paths.to_string_lossy().to_string())
        .or_else(|| {
            Some(
                ordered
                    .iter()
                    .map(|p| display_path(p))
                    .collect::<Vec<_>>()
                    .join(if cfg!(windows) { ";" } else { ":" }),
            )
        })
}

/// The Root prologue is Root-specific, so its empty case and its intro
/// sentence name the Root Agent instead of a workgroup replica. `is_root_agent`
/// is `is_root_agent_path`, which no matrix or WG root satisfies, so every
/// non-root rendering stays byte-identical to before.
pub(crate) fn agent_repos_empty_block(is_root_agent: bool) -> &'static str {
    if is_root_agent {
        "# Agent Repos\n\nNo repos configured for the Root Agent.\n"
    } else {
        "# Agent Repos\n\nNo repos configured for this replica.\n"
    }
}

pub(crate) fn agent_repos_header(is_root_agent: bool) -> &'static str {
    if is_root_agent {
        "# Agent Repos\n\n\
         You are the Root Agent. Your code repos are listed below; you MUST change into the \
         appropriate repo directory before any code work (git, file edits, builds).\n\n\
         ## Repos\n\n"
    } else {
        "# Agent Repos\n\n\
         You are working inside a room replica. Your code repos are listed below; you MUST change \
         into the \
         appropriate repo directory before any code work (git, file edits, builds).\n\n\
         ## Repos\n\n"
    }
}

pub(crate) fn render_agent_repos_string(
    cwd_path: &std::path::Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    is_root_agent: bool,
) -> String {
    // A containerized session renders CONTAINER paths from the ONE
    // resolution session.rs already built (plan Sec 5), so the injected context
    // and the Docker mounts cannot disagree. A local session (repo_mounts = None)
    // keeps today's host-path rendering, byte-for-byte.
    if let Some(resolution) = repo_mounts {
        return render_agent_repos_containerized(resolution, is_root_agent);
    }
    let repos = config
        .and_then(|config| config.get("repos"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if repos.is_empty() {
        return agent_repos_empty_block(is_root_agent).to_string();
    }

    let mut md = String::from(agent_repos_header(is_root_agent));

    for repo_val in &repos {
        let rel = match repo_val.as_str() {
            Some(s) => s,
            None => continue,
        };

        let resolved = cwd_path.join(rel);
        // Canonicalize to get a clean absolute path (strip \\?\ on Windows)
        let abs_path = directories::canonical_context_repo(&resolved).map_or_else(
            |_| resolved.to_string_lossy().to_string(),
            |p| display_path(&p),
        );

        let repo_name = resolved
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or(rel);

        if !directories::context_repo_exists(&resolved) {
            md.push_str(&format!(
                "- **{repo_name}** — Path: `{abs_path}` — **(NOT FOUND)**\n"
            ));
            continue;
        }

        let branch = detect_git_branch(&abs_path).unwrap_or_else(|| "unknown".to_string());
        md.push_str(&format!(
            "- **{repo_name}** — Path: `{abs_path}` — Branch: `{branch}`\n"
        ));
    }

    md
}

/// Render the injected "Agent Repos" block for a CONTAINER session
/// from the resolved mounts. Container paths (/repos/repo-X) are shown, never the
/// Windows host path, which does not resolve inside the container (defect D2). The
/// branch is still detected host-side from the canonical host path.
pub(crate) fn render_agent_repos_containerized(
    resolution: &crate::pty::container_repos::RepoMountResolution,
    is_root_agent: bool,
) -> String {
    use crate::pty::container_repos::RepoOutcome;

    if resolution.entries.is_empty() {
        return agent_repos_empty_block(is_root_agent).to_string();
    }

    let mut md = String::from(agent_repos_header(is_root_agent));

    for entry in &resolution.entries {
        match &entry.outcome {
            RepoOutcome::Mounted {
                name,
                host_path,
                container_path,
            } => {
                let branch = detect_git_branch(&host_path.to_string_lossy())
                    .unwrap_or_else(|| "unknown".to_string());
                md.push_str(&format!(
                    "- **{name}** — Path: `{container_path}` — Branch: `{branch}`\n"
                ));
            }
            RepoOutcome::NotFound => {
                let name = std::path::Path::new(&entry.config_entry)
                    .file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .unwrap_or(&entry.config_entry);
                md.push_str(&format!(
                    "- **{}** — Path: `{}/{}` — **(NOT FOUND)**\n",
                    name,
                    crate::pty::container_repos::CONTAINER_REPOS_ROOT,
                    name
                ));
            }
        }
    }

    md
}

/// Backstop for a project or a room that predates shared locations. Bootstrap
/// (`config::seeded_context_templates`) and room creation (`commands::entity_creation`)
/// create these eagerly and hard-error on failure.
///
/// Takes BOTH the raw and the canonical agent root and applies the SAME two-name Root
/// guard as the content selection at :187-188. A Root Agent directory that is a junction
/// onto a replica path has a raw basename of `ac-root-agent` and a canonical basename of
/// `__agent_<name>`; guarding on one name only would create directories on that Root
/// Agent's behalf. `T10` pins this.
///
/// Resolves with the SAME `replica_shared_roots` the renderer uses, from the SAME
/// canonical root, so creation and rendering can never disagree about which directories
/// entry 5 and entry 6 name. `T13` pins that a session start creates them and `T6b` that
/// the resolver gates the creation.
///
/// Best-effort on purpose: refusing to start a session because a shared directory could
/// not be created would be a worse outcome than the grant it protects. A grant over a
/// directory that is missing fails at use time with an ordinary filesystem error, and
/// the warning below names the path. `T11` pins that a failure does not fail the session.
pub(crate) fn ensure_replica_shared_locations(agent_root: &str, canonical_root: &str) {
    if crate::config::root_agent::is_root_agent_dir_name(agent_root)
        || crate::config::root_agent::is_root_agent_dir_name(canonical_root)
    {
        return;
    }
    let Some((ac_root, room_root)) = replica_shared_roots(canonical_root) else {
        return;
    };
    if let Err(e) = crate::config::shared_locations::create_project_shared_dirs(&ac_root) {
        log::warn!(
            "[session_context] #1795 could not create project shared dirs under {}: {}",
            ac_root.display(),
            e
        );
    }
    if let Err(e) = crate::config::shared_locations::create_room_shared_dir(&room_root) {
        log::warn!(
            "[session_context] #1795 could not create room shared dir under {}: {}",
            room_root.display(),
            e
        );
    }
}

/// Resolve the canonical Agent Matrix root for a WG replica from config.json "identity".
pub(crate) fn resolve_replica_matrix_root(replica_root: &str) -> Result<Option<String>, String> {
    if !is_replica_agent_dir(replica_root) {
        return Ok(None);
    }
    let replica_path = std::path::Path::new(replica_root);
    crate::config::replica_identity::read_and_repair_wg_replica_config(
        replica_path,
        crate::config::replica_identity::WG_REPLICA_REQUIRED_CONTEXT,
    )
    // Canonicalize so the embedded matrix path matches the canonicalized
    // replica root (`canonical_root` in `ensure_session_context_with_config`)
    // and the skills roots. Without this, a non-canonical base dir (e.g. CI
    // runner 8.3 short names or differing case) makes the matrix path diverge
    // from every other rendered path and from `assert_contains_canonical_path`.
    .map(|(_, identity)| Some(display_path(&canonical_or_original(&identity.matrix_dir))))
    .map_err(|e| {
        format!(
            "Invalid Room replica identity for '{}': {}",
            replica_path.display(),
            e
        )
    })
}

pub(crate) fn canonical_or_original(path: &std::path::Path) -> std::path::PathBuf {
    crate::filesystem::session_context::canonical_context_source(path)
        .unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn find_ac_root(path: &std::path::Path) -> Option<std::path::PathBuf> {
    crate::config::ac_root::find_ac_root_ancestor(path).map(|p| canonical_or_original(&p))
}

/// The project `.ac` root and the room root for an authoritative room replica, or
/// `None` for anything else.
///
/// #1795. This is deliberately STRICTER than `phone::messaging::workgroup_root`, which
/// gates Golden Rule branch A. `workgroup_root` walks ancestors and accepts any
/// descendant, at any depth, of any `room-<n>-`/`wg-<n>-` directory under any parent
/// (`phone/messaging.rs:146-157`, `:372-383`). Entry 4 can afford that, because it
/// renders a path INSIDE the room. Entry 5 renders paths in the room's PARENT, so the
/// loose predicate would grant read and write over `<anything>/plans`, `<anything>/tools`,
/// `<anything>/errors` and `<anything>/project-shared` for an input such as
/// `C:/x/room-1-t/__agent_dev/sub/nested` or `C:/x/room-1-t/notanagent`. Those are not
/// attacks; they are ordinary directories that exist and resolve, and round 1's resolver
/// would have granted them. This one fails closed instead.
///
/// The three checks below are exactly the first three of
/// `config::ac_root::wg_replica_layout_from_agent_dir` (`config/ac_root.rs:127-173`),
/// and they are pure NAME checks, so this function touches no disk and section 6's
/// deterministic byte budget is unaffected (3.2).
///
/// There is no Root Agent check here and none is needed: `ROOT_AGENT_DIR_NAME` is
/// `"ac-root-agent"` (`config.rs:49`), which never begins with `__agent_`, so check
/// one already rejects every Root Agent directory. The Root Agent exclusion that IS
/// load-bearing lives at the call sites: `session_context.rs:187-188` for rendering and
/// `ensure_replica_shared_locations` for creation, both testing the raw AND the
/// canonical basename.
pub(crate) fn replica_shared_roots(
    agent_root: &str,
) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let agent_path = Path::new(agent_root);

    // 1. the agent directory itself must be an `__agent_` replica
    if !agent_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .map(|name| name.starts_with("__agent_"))
        .unwrap_or(false)
    {
        return None;
    }

    // 2. its DIRECT parent must be the room root. Using the parent rather than
    //    `workgroup_root`'s ancestor walk is what rejects a nested non-replica.
    let room_root = agent_path.parent()?;
    if !crate::config::entity_prefix::has_entity_prefix(
        room_root.file_name().and_then(std::ffi::OsStr::to_str)?,
    ) {
        return None;
    }

    // 3. the room's parent must be a Project AC Root BY NAME (`.ac`).
    let ac_root = room_root.parent()?;
    if !crate::config::ac_root::is_ac_root_name(
        ac_root.file_name().and_then(std::ffi::OsStr::to_str)?,
    ) {
        return None;
    }

    Some((ac_root.to_path_buf(), room_root.to_path_buf()))
}

pub(crate) fn is_replica_agent_dir(cwd: &str) -> bool {
    std::path::Path::new(cwd)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .map(|name| name.starts_with("__agent_"))
        .unwrap_or(false)
}

/// Detect git branch for a given directory path.
pub(crate) fn detect_git_branch(dir: &str) -> Option<String> {
    crate::process::git::context::detect_session_branch(dir)
}

/// Convert a path to a stable, user-facing display string on Windows.
pub(crate) fn display_path(path: &std::path::Path) -> String {
    crate::path_utils::path_to_string_without_windows_verbatim_prefix(path)
}

/// The Root Agent's dedicated context builder.
///
/// Root never enters `build_replica_context`, so the global sentinel token can
/// never reach that builder's `$AGENTSCOMMANDER_CONTEXT` branch and no
/// `Ok(None)` fallback can drop Root's mandatory governance. The code-owned
/// runtime prologue is always the first resolved path, even when `context[]` is
/// absent, null, non-array, or empty; the configured raw Root files follow in
/// their stored order.
pub(crate) fn root_context_candidate(root: &str) -> bool {
    crate::config::root_agent::is_root_agent_dir_name(root)
        || crate::config::root_agent::is_root_agent_path(root)
        || crate::filesystem::session_context::canonical_context_source(root).is_ok_and(|path| {
            crate::config::root_agent::is_root_agent_dir_name(&display_path(&path))
        })
}

/// Simple deterministic hash for a string (for temp file naming).
pub(crate) fn simple_hash(s: &str) -> u64 {
    let mut hash: u64 = 5381;
    for byte in s.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(u64::from(byte));
    }
    hash
}
