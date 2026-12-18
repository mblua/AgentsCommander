//! Default context templates seeded into project `.ac` roots and the root config dir.
//! `ensure_project_context_templates`, `ensure_platform_context_templates` and
//! `ensure_root_context_template` create missing templates and auto-update untouched defaults,
//! tracking hashes in a state file (`SEEDED_CONTEXT_TEMPLATE_STATE_FILENAME`).
//! `scan_project_context_template_updates` reports user-edited templates with a newer default
//! (`ContextTemplateUpdate`). Project setup also creates the shared dirs and project skills.
//! User-edited files are replaced only by an explicit overwrite, which first makes a backup.

mod legacy_templates;
mod overwrite;
mod retire;
mod specs;
mod state;
mod sync;

#[cfg(test)]
use self::legacy_templates::{
    COORDINATOR_CONTEXT_TEMPLATE_BEFORE_CROSS_WORKGROUP_RULE,
    COORDINATOR_CONTEXT_TEMPLATE_BEFORE_ORCHESTRATOR_RENAME,
    COORDINATOR_CONTEXT_TEMPLATE_BEFORE_ROOM_RENAME,
    COORDINATOR_CONTEXT_TEMPLATE_BEFORE_TOKEN_MINIMIZATION,
    GLOBAL_CONTEXT_TEMPLATE_BEFORE_AGENT_REPOS, GLOBAL_CONTEXT_TEMPLATE_BEFORE_ANSWERING_SECTION,
    GLOBAL_CONTEXT_TEMPLATE_BEFORE_HOST_PLATFORM_RULES, GLOBAL_CONTEXT_TEMPLATE_BEFORE_ROOM_RENAME,
    GLOBAL_CONTEXT_TEMPLATE_BEFORE_SUMMARIZATION,
    GLOBAL_CONTEXT_TEMPLATE_BEFORE_TOKEN_MINIMIZATION,
    OLD_COORDINATOR_CONTEXT_TEMPLATE_BEFORE_RAISE_HAND,
    STANDALONE_GLOBAL_CONTEXT_BEFORE_CORE_CONCEPTS,
};
#[cfg(test)]
use self::overwrite::overwrite_context_template_with_default_with;
pub(crate) use self::overwrite::overwrite_context_template_with_default_with_publications;
pub use self::overwrite::{
    dedupe_context_template_updates, dismiss_context_template_update,
    overwrite_context_template_with_default,
};
pub(crate) use self::retire::retire_standalone_global_context;
#[cfg(test)]
use self::retire::retire_standalone_global_context_with;
#[cfg(test)]
use self::specs::{
    is_known_generated_coordinator_template, is_known_generated_platform_windows,
    is_known_generated_standalone_global_template,
    HOST_PLATFORM_RULES_WINDOWS_BEFORE_GIT_BASH_DIRECT,
};
use self::specs::{platform_specs, project_spec_by_filename, project_specs, root_spec};
#[cfg(test)]
use self::state::{
    display_path, local_override_filename, persist_state, sha256_hex, SeededContextTemplateEntry,
    SeededContextTemplateState, CONTEXT_TEMPLATE_CHANGED, STATE_SCHEMA_VERSION,
};
use self::state::{load_state, persist_state_best_effort, validate_existing_dir};
pub(crate) use self::state::{
    ContextPublication, ContextTemplateExecution, ContextTemplateSkipReason, TemplatePublication,
};
pub use self::state::{
    ContextTemplateOverwriteResult, ContextTemplateReplacement, ContextTemplateUpdate,
    SEEDED_CONTEXT_TEMPLATE_STATE_FILENAME,
};
#[cfg(test)]
use self::sync::{
    auto_update_generated_template, auto_update_generated_template_with,
    auto_update_generated_template_with_backup, create_backup, create_missing_template,
};
use self::sync::{
    consume_template_execution, sync_one_template, validate_project_ac_root_for_scan,
};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

pub fn ensure_project_context_templates(ac_root: &Path) -> Result<(), String> {
    let mut on_publication = |_: &'static str, _: ContextPublication| {};
    ensure_project_context_templates_with_publications(
        ac_root,
        Some(&crate::config::settings::ProjectSkillSeeding::default()),
        &mut on_publication,
    )
}

pub(crate) fn ensure_project_context_templates_with_publications(
    ac_root: &Path,
    seeding: Option<&crate::config::settings::ProjectSkillSeeding>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    let mut clock = chrono::Utc::now;
    ensure_project_context_templates_with_clock(ac_root, &mut clock, on_publication)?;
    crate::config::root_agent::ensure_default_project_skills(ac_root, seeding);
    Ok(())
}

fn ensure_project_context_templates_with_clock(
    ac_root: &Path,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    crate::filesystem::context_templates::ensure_template_directory(ac_root).map_err(|e| {
        format!(
            "failed to create context templates directory {}: {}",
            ac_root.display(),
            e
        )
    })?;
    validate_existing_dir(ac_root, "Context template directory")?;
    // The four project-level shared directories are created when a
    // project's `.ac` root is bootstrapped. Hard error, like the
    // `create_dir_all(ac_root)` two lines above and on the same root: an `.ac`
    // root that cannot take a subdirectory is already a broken bootstrap.
    crate::config::shared_locations::create_project_shared_dirs(ac_root).map_err(|e| {
        format!(
            "failed to create project shared directories under {}: {}",
            ac_root.display(),
            e
        )
    })?;
    if let Err(error) = crate::config::shared_locations::ensure_project_skills_dir(ac_root) {
        log::warn!(
            "[project-skills] unavailable at {}: {}; continuing without default project skills",
            ac_root
                .join(crate::config::shared_locations::PROJECT_SKILLS_DIR)
                .display(),
            error
        );
    }
    let mut loaded = load_state(ac_root, false)?;
    for spec in project_specs() {
        let execution =
            sync_one_template(None, ac_root, spec, &mut loaded, true, false, false, clock);
        let _ = consume_template_execution(spec, execution, on_publication)?;
    }
    persist_state_best_effort(ac_root, &loaded);
    Ok(())
}

/// Absent-only seed of the three per-execution-platform rule files at
/// render time for an already-known project. Mirrors
/// `ensure_project_context_templates_with_clock` but ONLY for `platform_specs()`
/// (global/coordinator are never touched here; their read-sync stays the
/// managed-filename path in `session_context`).
pub fn ensure_platform_context_templates(context_dir: &Path) -> Result<(), String> {
    let mut on_publication = |_: &'static str, _: ContextPublication| {};
    ensure_platform_context_templates_with_publications(context_dir, &mut on_publication)
}

pub(crate) fn ensure_platform_context_templates_with_publications(
    context_dir: &Path,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    let mut clock = chrono::Utc::now;
    ensure_platform_context_templates_with_clock(context_dir, &mut clock, on_publication)
}

fn ensure_platform_context_templates_with_clock(
    context_dir: &Path,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    validate_existing_dir(context_dir, "Context template directory")?;
    let mut loaded = load_state(context_dir, false)?;
    for spec in platform_specs() {
        let execution = sync_one_template(
            None,
            context_dir,
            spec,
            &mut loaded,
            true,
            false,
            false,
            clock,
        );
        let _ = consume_template_execution(spec, execution, on_publication)?;
    }
    persist_state_best_effort(context_dir, &loaded);
    Ok(())
}

pub fn scan_project_context_template_updates(
    project_dir: &Path,
    ac_root: &Path,
) -> Result<Vec<ContextTemplateUpdate>, String> {
    let mut on_publication = |_: &'static str, _: ContextPublication| {};
    scan_project_context_template_updates_with_publications(
        project_dir,
        ac_root,
        &mut on_publication,
    )
}

pub(crate) fn scan_project_context_template_updates_with_publications(
    project_dir: &Path,
    ac_root: &Path,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<Vec<ContextTemplateUpdate>, String> {
    let mut clock = chrono::Utc::now;
    scan_project_context_template_updates_with_clock(
        project_dir,
        ac_root,
        &mut clock,
        on_publication,
    )
}

fn scan_project_context_template_updates_with_clock(
    project_dir: &Path,
    ac_root: &Path,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<Vec<ContextTemplateUpdate>, String> {
    scan_project_context_templates_with_clock(project_dir, ac_root, clock, on_publication)
        .map(|(updates, _replacements)| updates)
}

/// The scan is the only sync path whose return value reaches the UI, so it
/// is the only one that repairs a distribution-owned template (D2). Phase 02 turns
/// the returned replacements into a surfaced value; here they are logged.
fn scan_project_context_templates_with_clock(
    project_dir: &Path,
    ac_root: &Path,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(Vec<ContextTemplateUpdate>, Vec<ContextTemplateReplacement>), String> {
    validate_project_ac_root_for_scan(project_dir, ac_root)?;
    let mut loaded = load_state(ac_root, false)?;
    let mut updates = Vec::new();
    let mut replacements = Vec::new();
    for spec in project_specs() {
        let execution = sync_one_template(
            Some(project_dir),
            ac_root,
            spec,
            &mut loaded,
            false,
            true,
            true,
            clock,
        );
        let outcome = consume_template_execution(spec, execution, on_publication)?;
        if let Some(replacement) = outcome.replacement {
            log::info!(
                "[context-templates] {} was replaced with the current default; the previous bytes \
                    are in {}",
                replacement.file_path,
                replacement.backup_path
            );
            replacements.push(replacement);
        }
        if let Some(update) = outcome.pending_update {
            updates.push(update);
        }
    }
    persist_state_best_effort(ac_root, &loaded);
    dedupe_context_template_updates(&mut updates);
    Ok((updates, replacements))
}

pub fn sync_project_context_template_for_read(
    context_dir: &Path,
    filename: &str,
) -> Result<(), String> {
    let mut on_publication = |_: &'static str, _: ContextPublication| {};
    sync_project_context_template_for_read_with_publications(
        context_dir,
        filename,
        &mut on_publication,
    )
}

pub(crate) fn sync_project_context_template_for_read_with_publications(
    context_dir: &Path,
    filename: &str,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    let mut clock = chrono::Utc::now;
    sync_project_context_template_for_read_with_clock(
        context_dir,
        filename,
        &mut clock,
        on_publication,
    )
}

fn sync_project_context_template_for_read_with_clock(
    context_dir: &Path,
    filename: &str,
    clock: &mut dyn FnMut() -> chrono::DateTime<chrono::Utc>,
    on_publication: &mut dyn FnMut(&'static str, ContextPublication),
) -> Result<(), String> {
    let Some(spec) = project_spec_by_filename(filename) else {
        return Ok(());
    };
    validate_existing_dir(context_dir, "Context template directory")?;
    let mut loaded = load_state(context_dir, false)?;
    let execution = sync_one_template(
        None,
        context_dir,
        spec,
        &mut loaded,
        true,
        false,
        false,
        clock,
    );
    let result = consume_template_execution(spec, execution, on_publication).map(|_| ());
    persist_state_best_effort(context_dir, &loaded);
    result
}

pub fn ensure_root_context_template(config_dir: &Path) -> Result<(), String> {
    crate::filesystem::context_templates::ensure_template_directory(config_dir).map_err(|e| {
        format!(
            "Failed to create root agent config directory {}: {}",
            config_dir.display(),
            e
        )
    })?;
    validate_existing_dir(config_dir, "Root agent config directory")?;
    let mut loaded = load_state(config_dir, false)?;
    let mut clock = chrono::Utc::now;
    let execution = sync_one_template(
        None,
        config_dir,
        root_spec(),
        &mut loaded,
        true,
        false,
        false,
        &mut clock,
    );
    execution.completion?;
    persist_state_best_effort(config_dir, &loaded);
    Ok(())
}

#[cfg(test)]
mod tests;
