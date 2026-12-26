//! Path validation for profile selection: Agent Matrix dirs, Room replicas and AC roots.
//! `validate_profile_selection_agent_path` checks a launch path is a real `_agent_*` matrix
//! or `__agent_*` replica under a configured project `.ac` root and finds its origin matrix.
//! Also lists configured AC roots and normalizes profile letters from each source.
//! It reads replica identity but writes nothing; profile resolution lives in `resolve`.

use crate::config::ac_root::{
    ensure_authoritative_ac_root, is_ac_root_name, CANONICAL_AC_ROOT_DIR,
};
use crate::config::settings::{normalize_profile_letter, AppSettings};
use crate::filesystem::coding_agent_profiles::{
    canonical_profile_path, profile_path_is_dir, profile_path_symlink_metadata, read_profile_text,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProfileAgentPath {
    pub launch_path: PathBuf,
    pub origin_matrix_dir: PathBuf,
}

fn read_json_object(path: &Path) -> Option<Value> {
    let content = read_profile_text(path).ok()?;
    serde_json::from_str::<Value>(&content).ok()
}

pub(super) fn strip_extended_prefix(path: PathBuf) -> PathBuf {
    crate::path_utils::normalize_windows_verbatim_path_buf(&path)
}

pub(super) fn canonical_existing_dir(path: &Path, label: &str) -> Result<PathBuf, String> {
    let metadata = profile_path_symlink_metadata(path)
        .map_err(|e| format!("{} '{}' is not readable: {}", label, path.display(), e))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(format!(
            "{} '{}' is not a real directory",
            label,
            path.display()
        ));
    }
    canonical_profile_path(path)
        .map(strip_extended_prefix)
        .map_err(|e| {
            format!(
                "Failed to canonicalize {} '{}': {}",
                label,
                path.display(),
                e
            )
        })
}

#[cfg(windows)]
pub(super) fn same_canonical_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
}

#[cfg(not(windows))]
pub(super) fn same_canonical_path(left: &Path, right: &Path) -> bool {
    left == right
}

pub(super) fn collect_ac_root_candidate(out: &mut Vec<PathBuf>, candidate: &Path) {
    if !profile_path_is_dir(candidate) || ensure_authoritative_ac_root(candidate).is_err() {
        return;
    }
    let Ok(canonical) = canonical_existing_dir(candidate, "Project AC Root") else {
        return;
    };
    if !out
        .iter()
        .any(|existing| same_canonical_path(existing, &canonical))
    {
        out.push(canonical);
    }
}

pub(crate) fn configured_ac_roots(settings: &AppSettings) -> Vec<PathBuf> {
    let mut ac_roots = Vec::new();
    for project_path in &settings.project_paths {
        let base = Path::new(project_path);
        if base
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(is_ac_root_name)
        {
            collect_ac_root_candidate(&mut ac_roots, base);
        }

        collect_ac_root_candidate(&mut ac_roots, &base.join(CANONICAL_AC_ROOT_DIR));

        crate::filesystem::projects::visit_profile_project_children(base, |path| {
            collect_ac_root_candidate(&mut ac_roots, &path.join(CANONICAL_AC_ROOT_DIR));
        });
    }
    ac_roots
}

pub(super) fn ensure_ac_root_is_configured(
    settings: &AppSettings,
    ac_root: &Path,
) -> Result<(), String> {
    let ac_root = canonical_existing_dir(ac_root, "Project AC Root")?;
    let configured = configured_ac_roots(settings);
    if configured
        .iter()
        .any(|candidate| same_canonical_path(candidate, &ac_root))
    {
        return Ok(());
    }

    Err(format!(
        "Agent path is outside configured AC project roots: {}",
        ac_root.display()
    ))
}

pub(super) fn validate_authoritative_matrix_dir(matrix_dir: &Path) -> Result<PathBuf, String> {
    let matrix_dir = canonical_existing_dir(matrix_dir, "Agent Matrix")?;
    let dir_name = matrix_dir
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| format!("Agent Matrix '{}' has no valid name", matrix_dir.display()))?;
    if !dir_name.starts_with("_agent_") {
        return Err(format!(
            "Agent Matrix '{}' must be named '_agent_<name>'",
            matrix_dir.display()
        ));
    }
    let ac_root = matrix_dir.parent().ok_or_else(|| {
        format!(
            "Agent Matrix '{}' has no parent Project AC Root",
            matrix_dir.display()
        )
    })?;
    ensure_authoritative_ac_root(ac_root)?;
    Ok(matrix_dir)
}

pub(super) fn validated_replica_origin(replica_dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let replica_dir = canonical_existing_dir(replica_dir, "Room replica")?;
    let dir_name = replica_dir
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| format!("Room replica '{}' has no valid name", replica_dir.display()))?;
    if !dir_name.starts_with("__agent_") {
        return Err(format!(
            "Room replica '{}' must be named '__agent_<name>'",
            replica_dir.display()
        ));
    }
    let wg_dir = replica_dir.parent().ok_or_else(|| {
        format!(
            "Room replica '{}' has no parent room",
            replica_dir.display()
        )
    })?;
    let wg_name = wg_dir
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("");
    if !crate::config::entity_prefix::has_entity_prefix(wg_name) {
        return Err(format!(
            "Room replica '{}' is not inside a `room-*` or legacy `wg-*` Room directory",
            replica_dir.display()
        ));
    }

    let persisted_identity = read_json_object(&crate::config::config_file_path(&replica_dir))
        .and_then(|config| {
            config
                .get("identity")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        });
    let identity = crate::config::replica_identity::validate_or_repair_wg_replica_identity(
        &replica_dir,
        persisted_identity.as_deref(),
    )?;
    let origin = validate_authoritative_matrix_dir(&identity.matrix_dir)?;
    Ok((replica_dir, origin))
}

pub fn validate_profile_selection_agent_path(
    settings: &AppSettings,
    launch_path: &Path,
) -> Result<ValidatedProfileAgentPath, String> {
    let dir_name = launch_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| format!("Agent path '{}' has no valid name", launch_path.display()))?;

    if dir_name.starts_with("_agent_") {
        let launch_path = validate_authoritative_matrix_dir(launch_path)?;
        let ac_root = launch_path.parent().ok_or_else(|| {
            format!(
                "Agent Matrix '{}' has no parent Project AC Root",
                launch_path.display()
            )
        })?;
        ensure_ac_root_is_configured(settings, ac_root)?;
        return Ok(ValidatedProfileAgentPath {
            origin_matrix_dir: launch_path.clone(),
            launch_path,
        });
    }

    if dir_name.starts_with("__agent_") {
        let (launch_path, origin_matrix_dir) = validated_replica_origin(launch_path)?;
        let ac_root = origin_matrix_dir.parent().ok_or_else(|| {
            format!(
                "Agent Matrix '{}' has no parent Project AC Root",
                origin_matrix_dir.display()
            )
        })?;
        ensure_ac_root_is_configured(settings, ac_root)?;
        return Ok(ValidatedProfileAgentPath {
            launch_path,
            origin_matrix_dir,
        });
    }

    Err(format!(
        "Agent path '{}' is not an Agent Matrix or Room replica",
        launch_path.display()
    ))
}

pub(crate) fn agent_name_from_dir(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    name.strip_prefix("_agent_")
        .or_else(|| name.strip_prefix("__agent_"))
        .map(str::to_string)
}

pub(super) fn origin_matrix_dir_for_launch_path(
    launch_path: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(dir_name) = launch_path.file_name().and_then(std::ffi::OsStr::to_str) else {
        return Ok(None);
    };

    if dir_name.starts_with("_agent_") {
        return validate_authoritative_matrix_dir(launch_path).map(Some);
    }

    if !dir_name.starts_with("__agent_") {
        return Ok(None);
    }

    validated_replica_origin(launch_path).map(|(_, origin)| Some(origin))
}

pub(super) fn normalize_profile_from_source(
    raw: Option<String>,
    warnings: &mut Vec<String>,
    source: &str,
) -> Option<String> {
    match raw {
        Some(value) => match normalize_profile_letter(&value) {
            Some(letter) => Some(letter),
            None => {
                warnings.push(format!(
                    "Ignoring invalid profile letter '{value}' from {source}"
                ));
                None
            }
        },
        None => None,
    }
}
