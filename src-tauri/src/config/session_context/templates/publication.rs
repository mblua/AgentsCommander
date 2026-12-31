use super::defaults::{
    COORDINATOR_CONTEXT_TEMPLATE_FILENAME, GLOBAL_CONTEXT_TEMPLATE_FILENAME,
    ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME,
};
use crate::config::session_context::repos::find_ac_root;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CONTEXT_TEMPLATE_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreateOnlyPublication {
    Published {
        published_at: chrono::DateTime<chrono::Utc>,
    },
    AlreadyPresent,
}

pub(crate) fn write_template_if_missing(
    path: &Path,
    content: &str,
) -> Result<CreateOnlyPublication, String> {
    let mut clock = chrono::Utc::now;
    write_template_if_missing_with_clock(path, content, &mut clock)
}

pub(crate) fn write_template_if_missing_with_clock(
    path: &Path,
    content: &str,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
) -> Result<CreateOnlyPublication, String> {
    write_template_if_missing_with(
        path,
        content,
        |path| crate::filesystem::context_templates::create_template_stage(path),
        clock,
    )
}

pub(crate) fn write_template_if_missing_with<W, F>(
    path: &Path,
    content: &str,
    open_new: F,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
) -> Result<CreateOnlyPublication, String>
where
    W: ContextTemplateWriter,
    F: FnOnce(&Path) -> std::io::Result<W>,
{
    match crate::filesystem::context_templates::inspect_template_source(path) {
        Ok(_) => return Ok(CreateOnlyPublication::AlreadyPresent),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(format!(
                "failed to inspect context template {}: {}",
                path.display(),
                e
            ))
        }
    }

    let temp_path = unique_context_template_temp_path(path);
    let mut file = open_new(&temp_path).map_err(|e| {
        format!(
            "failed to create temporary context template {}: {}",
            temp_path.display(),
            e
        )
    })?;

    if let Err(e) = file.write_all(content.as_bytes()) {
        drop(file);
        cleanup_failed_context_template(&temp_path);
        return Err(format!(
            "failed to write context template {}: {}",
            path.display(),
            e
        ));
    }
    if let Err(e) = file.flush() {
        drop(file);
        cleanup_failed_context_template(&temp_path);
        return Err(format!(
            "failed to flush context template {}: {}",
            path.display(),
            e
        ));
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        cleanup_failed_context_template(&temp_path);
        return Err(format!(
            "failed to sync context template {}: {}",
            path.display(),
            e
        ));
    }
    drop(file);

    match crate::filesystem::context_templates::publish_template_link(&temp_path, path) {
        Ok(()) => {
            let published_at = clock();
            cleanup_failed_context_template(&temp_path);
            Ok(CreateOnlyPublication::Published { published_at })
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            cleanup_failed_context_template(&temp_path);
            Ok(CreateOnlyPublication::AlreadyPresent)
        }
        Err(e) => {
            cleanup_failed_context_template(&temp_path);
            Err(format!(
                "failed to publish context template {}: {}",
                path.display(),
                e
            ))
        }
    }
}

pub(crate) trait ContextTemplateWriter: Write {
    fn sync_all(&mut self) -> std::io::Result<()>;
}

impl ContextTemplateWriter for crate::filesystem::context_templates::TemplateFile {
    fn sync_all(&mut self) -> std::io::Result<()> {
        crate::filesystem::context_templates::TemplateFile::sync_all(self)
    }
}

pub(crate) fn unique_context_template_temp_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("Context.template.md");
    let counter = CONTEXT_TEMPLATE_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let process_id = std::process::id();
    parent.join(format!(".{file_name}.{process_id}.{counter}.tmp"))
}

pub(crate) fn cleanup_failed_context_template(path: &Path) {
    if let Err(e) = crate::filesystem::context_templates::remove_template_entry(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!(
                "failed to remove incomplete context template {} after write failure: {}",
                path.display(),
                e
            );
        }
    }
}

pub(crate) fn resolve_ac_root_context_dir(agent_root: &Path) -> Option<PathBuf> {
    // The `ac-root-agent` -> parent fallback is deleted. This is NOT
    // sufficient on its own and is NOT what protects the project global.
    // `find_ac_root` is the first branch and matches ANY `.ac` ancestor,
    // and `config_dir()` sits inside a `.ac` tree in the dev and workgroup
    // layouts, so there the deletion is a no-op. It closes the installed layout
    // (no `.ac` ancestor) and removes a misleading affordance. The load-bearing
    // defenses are the `resolve_agent_context` guard and the cache-writer branch
    // in `ensure_session_context_with_config`.
    find_ac_root(agent_root)
}

/// The single site in this file that renders an overlay
/// diagnostic. Twin of `settings.rs`'s `report_overlay_diagnostics`; the same
/// three-line match, so the "one site per source file" claim holds for both files.
pub(crate) fn report_overlay_diagnostic(
    diagnostic: &crate::config::local_overlay::OverlayDiagnostic,
) {
    use crate::config::local_overlay::OverlayDiagnosticLevel;
    match diagnostic.level() {
        OverlayDiagnosticLevel::Error => log::error!("{}", diagnostic.render()),
        OverlayDiagnosticLevel::Info => log::info!("{}", diagnostic.render()),
    }
}

/// Render a rejected `.local.md` override through its typed diagnostic
/// (D9, D22) and fall back to the base content.
pub(crate) fn context_local_override(base: &Path) -> Option<String> {
    let override_value = crate::config::local_overlay::read_markdown_override(base);
    if let Some(diagnostic) = override_value.diagnostic() {
        report_overlay_diagnostic(&diagnostic);
    }
    match override_value {
        crate::config::local_overlay::MarkdownOverride::Present(content) => Some(content),
        _ => None,
    }
}

/// The operator's `.local.md` override for a managed context template read
/// from `agent_root`'s context directory, or `None`.
pub(crate) fn read_context_local_override(agent_root: &str, filename: &str) -> Option<String> {
    let context_dir = resolve_ac_root_context_dir(Path::new(agent_root))?;
    context_local_override(&context_dir.join(filename))
}

/// The `.local.md` override for a resolved context file, but only for the
/// three managed context templates. Every other context file is read verbatim.
pub(crate) fn managed_template_local_override(base: &Path) -> Option<String> {
    let name = base.file_name()?.to_str()?;
    if name != COORDINATOR_CONTEXT_TEMPLATE_FILENAME
        && name != GLOBAL_CONTEXT_TEMPLATE_FILENAME
        && name != ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME
    {
        return None;
    }
    context_local_override(base)
}

pub(crate) fn read_context_template(
    agent_root: &str,
    filename: &str,
) -> Result<Option<String>, String> {
    let Some(context_dir) = resolve_ac_root_context_dir(Path::new(agent_root)) else {
        return Ok(None);
    };
    let path = context_dir.join(filename);
    let metadata = match crate::filesystem::context_templates::inspect_template_source(&path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "Failed to inspect context template {}: {}",
                path.display(),
                e
            ))
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!(
            "Context template {} exists but is not a regular file",
            path.display()
        ));
    }
    let bytes = crate::filesystem::context_templates::read_template_bytes(&path)
        .map_err(|e| format!("Failed to read context template {}: {}", path.display(), e))?;
    String::from_utf8(bytes).map(Some).map_err(|e| {
        format!(
            "Context template {} is not valid UTF-8: {}",
            path.display(),
            e
        )
    })
}

/// Atomically replace `path` with `content`: write a unique temp file in the
/// SAME directory, fsync it, drop the handle, then publish via the shared
/// `root_agent::atomic_replace_existing` primitive (plain rename on Unix;
/// rename-if-absent else `ReplaceFileW(REPLACEFILE_WRITE_THROUGH)` on Windows).
/// The temp file is cleaned up on every failure path.
pub(crate) fn atomically_replace_context_template(
    path: &Path,
    content: &str,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
) -> Result<chrono::DateTime<chrono::Utc>, String> {
    atomically_replace_context_template_with(path, content, clock, sync_context_template_parent)
}

pub(crate) fn atomically_replace_context_template_with<S>(
    path: &Path,
    content: &str,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    sync_parent: S,
) -> Result<chrono::DateTime<chrono::Utc>, String>
where
    S: FnOnce(&Path),
{
    let temp = unique_context_template_temp_path(path);
    let mut file =
        crate::filesystem::context_templates::create_template_stage(&temp).map_err(|e| {
            format!(
                "Failed to create temporary context template {}: {}",
                temp.display(),
                e
            )
        })?;

    if let Err(e) = file.write_all(content.as_bytes()) {
        drop(file);
        cleanup_failed_context_template(&temp);
        return Err(format!(
            "Failed to write temporary context template {}: {}",
            temp.display(),
            e
        ));
    }
    if let Err(e) = file.flush() {
        drop(file);
        cleanup_failed_context_template(&temp);
        return Err(format!(
            "Failed to flush temporary context template {}: {}",
            temp.display(),
            e
        ));
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        cleanup_failed_context_template(&temp);
        return Err(format!(
            "Failed to sync temporary context template {}: {}",
            temp.display(),
            e
        ));
    }
    // CRITICAL (G1): drop the temp handle on the SUCCESS path BEFORE the publish.
    // On Windows, ReplaceFileW (and std::fs::rename) over a still-open source
    // fails with a sharing violation, so the heal would return Err on every
    // attempt and silently never converge on the primary platform. Mirrors
    // `root_agent::atomic_write_role`, which drops at root_agent.rs:696 before
    // `replace_role_file`.
    drop(file);

    if let Err(e) = crate::config::root_agent::atomic_replace_existing(&temp, path) {
        cleanup_failed_context_template(&temp);
        return Err(e);
    }
    let published_at = clock();

    if let Some(parent) = path.parent() {
        sync_parent(parent);
    }

    Ok(published_at)
}

pub(crate) fn sync_context_template_parent(parent: &Path) {
    if let Ok(dir) = crate::filesystem::context_templates::open_template_directory(parent) {
        if let Err(e) = dir.sync_all() {
            log::warn!(
                "#664 self-heal: failed to sync context template directory {}: {}",
                parent.display(),
                e
            );
        }
    }
}

impl ContextTemplateWriter for std::fs::File {
    fn sync_all(&mut self) -> std::io::Result<()> {
        crate::filesystem::context_templates::sync_template_test_writer(self)
    }
}
