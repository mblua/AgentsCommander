//! File helpers for the Root Agent: role file and default skill file staging and publishing.
//! Writes, replaces and syncs `Role.md` atomically, and publishes missing default skill files.
//! Also repairs the Root `config.json` `context` array and reads `lastCodingAgent`.
//! Raw file calls live in `crate::filesystem::agent_files`; the provisioning flow that uses
//! these helpers lives in `provisioning`.
//! Validates Root Agent directories and skill file entries.

use crate::config::shared_locations::SKILL_MD_FILENAME;
use crate::filesystem::agent_files;
use crate::filesystem::projects::entities::roles;
use serde_json::Value;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::Ordering;

pub(crate) const CONTEXT_TOKEN_GLOBAL: &str = "$AGENTSCOMMANDER_CONTEXT";
/// Canonical Root context order. The selected file owns all instructional prose.
pub(crate) const ROOT_AGENT_DEFAULT_CONTEXT: &[&str] =
    &["../Context.root-agent.md", roles::ROLE_FILE_NAME];
/// Frozen pre-979 default, kept for exact legacy recognition during migration.
const ROOT_AGENT_PRE_979_DEFAULT_CONTEXT: &[&str] = &[
    CONTEXT_TOKEN_GLOBAL,
    "../Context.root-agent.md",
    roles::ROLE_FILE_NAME,
];
/// Older default, kept because it must still upgrade to the new default (and so
/// gain the Root supplement) rather than degrade to a bare `["Role.md"]`.
const ROOT_AGENT_OLD_DEFAULT_CONTEXT: &[&str] = &[CONTEXT_TOKEN_GLOBAL, roles::ROLE_FILE_NAME];
#[cfg(test)]
static FAIL_ROOT_ROLE_WRITE_ONCE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
pub(crate) const FAIL_ROOT_ROLE_WRITE_MARKER: &str = "FAIL_ROOT_ROLE_WRITE_ONCE";

pub(crate) fn validate_root_agent_root_path(root_dir: &Path) -> Result<(), String> {
    match agent_files::inspect_root_agent_entry(root_dir) {
        Ok(metadata) => {
            if is_link_or_reparse(&metadata) || !metadata.is_dir() {
                return Err(format!(
                    "Root agent directory {} exists but is not a regular directory",
                    root_dir.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Failed to inspect root agent directory {}: {}",
            root_dir.display(),
            e
        )),
    }
}

pub(crate) fn is_link_or_reparse(metadata: &std::fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    #[cfg(not(windows))]
    {
        false
    }
}

pub(crate) fn validate_root_agent_skills_root(skills_root: &Path) -> Result<(), String> {
    let metadata = agent_files::inspect_root_agent_entry(skills_root).map_err(|e| {
        format!(
            "Failed to inspect root agent skills directory {}: {}",
            skills_root.display(),
            e
        )
    })?;
    if is_link_or_reparse(&metadata) || !metadata.is_dir() {
        return Err(format!(
            "Root agent skills path {} exists but is not a regular directory",
            skills_root.display()
        ));
    }
    Ok(())
}

pub(crate) fn validate_default_skill_directory(skill_dir: &Path) -> Result<(), String> {
    let metadata = agent_files::inspect_root_agent_entry(skill_dir).map_err(|e| {
        format!(
            "Failed to inspect root agent default skill directory {}: {}",
            skill_dir.display(),
            e
        )
    })?;
    if is_link_or_reparse(&metadata) || !metadata.is_dir() {
        return Err(format!(
            "Root agent default skill path {} exists but is not a regular directory",
            skill_dir.display()
        ));
    }
    Ok(())
}

pub(crate) fn write_role_file(
    file: &mut agent_files::RootAgentStage,
    role_path: &Path,
    content: &str,
) -> Result<(), String> {
    #[cfg(test)]
    if content.contains(FAIL_ROOT_ROLE_WRITE_MARKER)
        && FAIL_ROOT_ROLE_WRITE_ONCE.swap(false, Ordering::SeqCst)
    {
        return Err(format!(
            "Failed to write {}: injected failure",
            role_path.display()
        ));
    }

    agent_files::write_root_agent_stage(file, content.as_bytes())
        .map_err(|e| format!("Failed to write {}: {}", role_path.display(), e))?;
    agent_files::flush_root_agent_stage(file)
        .map_err(|e| format!("Failed to flush {}: {}", role_path.display(), e))?;
    agent_files::sync_root_agent_stage(file)
        .map_err(|e| format!("Failed to sync {}: {}", role_path.display(), e))
}

pub(crate) fn unique_role_temp_path(role_path: &Path) -> std::path::PathBuf {
    let parent = role_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = role_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(roles::ROLE_FILE_NAME);
    let counter = crate::filesystem::next_temp_name_sequence();
    parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        counter
    ))
}

pub(crate) fn create_default_skill_temp_file(
    path: &Path,
) -> Result<(PathBuf, agent_files::RootAgentStage), String> {
    create_default_skill_temp_file_with(path, unique_default_skill_temp_path)
}

pub(crate) fn create_default_skill_temp_file_with<F>(
    path: &Path,
    mut next_temp_path: F,
) -> Result<(PathBuf, agent_files::RootAgentStage), String>
where
    F: FnMut(&Path) -> PathBuf,
{
    const TEMP_CREATE_ATTEMPTS: usize = 16;

    for _ in 0..TEMP_CREATE_ATTEMPTS {
        let temp_path = next_temp_path(path);
        match agent_files::create_root_agent_stage(&temp_path) {
            Ok(file) => return Ok((temp_path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(format!(
                    "Failed to create temporary root agent skill file {}: {}",
                    temp_path.display(),
                    e
                ));
            }
        }
    }

    Err(format!(
        "Failed to create temporary root agent skill file for {} after {} attempts",
        path.display(),
        TEMP_CREATE_ATTEMPTS
    ))
}

pub(crate) fn unique_default_skill_temp_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(SKILL_MD_FILENAME);
    let counter = crate::filesystem::next_temp_name_sequence();
    parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        counter
    ))
}

pub(crate) fn cleanup_temp_role(path: &Path) {
    if let Err(e) = agent_files::remove_root_agent_temp(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!(
                "Failed to remove temporary role file {}: {}",
                path.display(),
                e
            );
        }
    }
}

pub(crate) fn sync_role_dir(parent: &Path) {
    if let Ok(dir) = agent_files::open_root_agent_directory(parent) {
        if let Err(e) = agent_files::sync_root_agent_directory(&dir) {
            log::warn!(
                "Failed to sync root agent role directory {}: {}",
                parent.display(),
                e
            );
        }
    }
}

pub(crate) fn publish_missing_role_file(
    temp_path: &Path,
    role_path: &Path,
) -> Result<bool, String> {
    match agent_files::publish_root_agent_missing(temp_path, role_path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!(
            "Failed to publish missing role file {} from {}: {}",
            role_path.display(),
            temp_path.display(),
            e
        )),
    }
}

pub(crate) fn validate_default_skill_file(
    path: &Path,
    metadata: &std::fs::Metadata,
) -> Result<(), String> {
    if is_link_or_reparse(metadata) || !metadata.is_file() {
        return Err(format!(
            "Root agent default skill file {} exists but is not a regular file",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) fn publish_missing_default_skill_file(
    temp_path: &Path,
    path: &Path,
) -> Result<bool, String> {
    publish_missing_default_skill_file_with(temp_path, path, |temp_path, path| {
        agent_files::publish_root_agent_missing(temp_path, path)
    })
}

pub(crate) fn publish_missing_default_skill_file_with<F>(
    temp_path: &Path,
    path: &Path,
    publish: F,
) -> Result<bool, String>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    match publish(temp_path, path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = agent_files::inspect_root_agent_entry(path).map_err(|inspect_err| {
                format!(
                    "Root agent default skill file {} appeared during publish but could not be \
                        inspected: {}",
                    path.display(),
                    inspect_err
                )
            })?;
            validate_default_skill_file(path, &metadata)?;
            Ok(false)
        }
        Err(e) => Err(format!(
            "Failed to publish root agent default skill file {} from {}: {}",
            path.display(),
            temp_path.display(),
            e
        )),
    }
}

#[cfg(not(windows))]
pub(crate) fn replace_role_file(temp_path: &Path, role_path: &Path) -> Result<(), String> {
    agent_files::rename_root_agent_stage(temp_path, role_path).map_err(|e| {
        format!(
            "Failed to replace {} with {}: {}",
            role_path.display(),
            temp_path.display(),
            e
        )
    })
}

#[cfg(windows)]
pub(crate) fn replace_role_file(temp_path: &Path, role_path: &Path) -> Result<(), String> {
    if !agent_files::root_agent_target_exists(role_path) {
        return agent_files::rename_root_agent_stage(temp_path, role_path).map_err(|e| {
            format!(
                "Failed to publish {} from {}: {}",
                role_path.display(),
                temp_path.display(),
                e
            )
        });
    }

    replace_existing_file_windows(temp_path, role_path)
}

#[cfg(windows)]
pub(crate) fn replace_existing_file_windows(
    temp_path: &Path,
    role_path: &Path,
) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    // Normalize the parent for extended-length Windows APIs without following
    // the leaf that is about to be replaced.
    let canonical_leaf = |path: &Path| -> Result<Vec<u16>, String> {
        let leaf = path.file_name().ok_or_else(|| {
            format!(
                "Failed to normalize replacement path {}: missing file name",
                path.display()
            )
        })?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let canonical_parent = agent_files::canonical_root_agent_path(parent).map_err(|error| {
            format!(
                "Failed to normalize replacement parent for {}: {}",
                path.display(),
                error
            )
        })?;
        Ok(canonical_parent
            .join(leaf)
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect())
    };
    let role_wide = canonical_leaf(role_path)?;
    let temp_wide = canonical_leaf(temp_path)?;
    agent_files::replace_root_agent_once(&role_wide, &temp_wide).map_err(|error| {
        format!(
            "Failed to replace {} with {}: {}",
            role_path.display(),
            temp_path.display(),
            error
        )
    })
}

/// Shared atomic replace-existing primitive. Delegates to the vetted
/// role-file replace path (plain rename on Unix; rename-if-absent else
/// `ReplaceFileW(REPLACEFILE_WRITE_THROUGH)` on Windows). The CALLER is
/// responsible for creating, writing, fsyncing, dropping the temp handle, and
/// cleaning up `temp`; this only publishes `temp` -> `dest`.
pub(crate) fn atomic_replace_existing(temp: &Path, dest: &Path) -> Result<(), String> {
    replace_role_file(temp, dest)
}

pub(crate) fn normalize_role_text(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_string()
}

pub(crate) fn merge_root_agent_config(config_path: &Path) -> Result<(), String> {
    crate::config::agent_config::update_agent_config(config_path, |obj, _state| {
        obj.entry("tooling".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));

        // Strip every exact global sentinel from the Root `context[]`.
        // Compute the replacement from the immutable borrow FIRST so it ends
        // before `obj.insert`. Exact-default recognition runs before the generic
        // filter, so the oldest `[token, Role.md]` form gains the Root supplement
        // instead of degrading to `[Role.md]`.
        let context = obj.get("context").and_then(|v| v.as_array());
        let replacement = match context {
            // Missing, non-array, or empty: the existing repair for an unusable
            // canonical config.
            None => Some(serde_json::json!(ROOT_AGENT_DEFAULT_CONTEXT)),
            Some(arr) if arr.is_empty() => Some(serde_json::json!(ROOT_AGENT_DEFAULT_CONTEXT)),
            Some(arr)
                if context_array_matches(arr, ROOT_AGENT_PRE_979_DEFAULT_CONTEXT)
                    || context_array_matches(arr, ROOT_AGENT_OLD_DEFAULT_CONTEXT) =>
            {
                Some(serde_json::json!(ROOT_AGENT_DEFAULT_CONTEXT))
            }
            Some(arr) => {
                // Exact means case-sensitive and byte-for-byte: a near-token such
                // as `"$AGENTSCOMMANDER_CONTEXT "` stays an ordinary custom entry
                // and is later resolved as a path. Non-string values are preserved.
                let filtered: Vec<Value> = arr
                    .iter()
                    .filter(|value| value.as_str() != Some(CONTEXT_TOKEN_GLOBAL))
                    .cloned()
                    .collect();
                if filtered.len() == arr.len() {
                    None
                } else if filtered.is_empty() {
                    // Token-only array: converge straight to the default. Writing
                    // `[]` here would be repaired to the default on the NEXT run,
                    // which is not idempotent.
                    Some(serde_json::json!(ROOT_AGENT_DEFAULT_CONTEXT))
                } else {
                    Some(Value::Array(filtered))
                }
            }
        };
        if let Some(replacement) = replacement {
            obj.insert("context".to_string(), replacement);
        }
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn context_array_matches(arr: &[Value], expected: &[&str]) -> bool {
    arr.len() == expected.len()
        && arr
            .iter()
            .zip(expected)
            .all(|(value, expected)| value.as_str() == Some(*expected))
}

pub fn read_last_coding_agent(root_dir: &str) -> Option<String> {
    // (C1) - the raw loader with field-level extraction, as before C1:
    // an unrelated malformed field must not hide `lastCodingAgent`.
    crate::config::agent_config::read_agent_local_config_json(Path::new(root_dir))
        .ok()??
        .get("tooling")?
        .get("lastCodingAgent")?
        .as_str()
        .map(ToString::to_string)
}

pub(crate) fn paths_equivalent(left: &Path, right: &Path) -> bool {
    match (
        crate::path_identity::verify_directory(left),
        crate::path_identity::verify_directory(right),
    ) {
        (Ok(left), Ok(right)) => left.object_id == right.object_id,
        _ => false,
    }
}

pub(crate) fn display_path(path: &Path) -> String {
    crate::path_utils::path_to_string_without_windows_verbatim_prefix(path)
}
