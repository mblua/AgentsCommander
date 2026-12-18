//! Root Agent directory, its default files and its default skills.
//! Defines Root Agent names (`ROOT_AGENT_SESSION_NAME`, `ROOT_AGENT_SENDER`), resolves
//! `root_agent_dir` in the app config dir, and re-exports the provisioning, file IO and
//! context-snapshot submodules that create and repair the root role and skills.
//! Keeps a process-wide set of paths already warned about failed skill repairs.
//! It does not run the Root Agent session or send messages.

mod context_snapshot_temp_rooms;
mod context_snapshots;
mod file_io;
mod legacy_contexts;
mod provisioning;
mod skill_files;
mod skill_snapshots;
pub(crate) mod startup;

use crate::config::shared_locations::SKILL_MD_FILENAME;
pub use crate::config::ROOT_AGENT_DIR_NAME;
use crate::filesystem::projects::entities::roles;
#[cfg(test)]
pub(crate) use context_snapshots::frozen_root_context_snapshots;
#[cfg(test)]
use context_snapshots::ROOT_CONTEXT_BEFORE_REPORTING_SCOPE_MD;
use context_snapshots::ROOT_CONTEXT_BEFORE_ROOM_RENAME_MD;
pub(crate) use context_snapshots::{
    default_root_context_template, is_known_generated_root_context_template,
};
pub use file_io::read_last_coding_agent;
pub(crate) use file_io::{atomic_replace_existing, merge_root_agent_config};
use file_io::{
    cleanup_temp_role, create_default_skill_temp_file, display_path, normalize_role_text,
    paths_equivalent, publish_missing_default_skill_file, publish_missing_role_file,
    replace_role_file, sync_role_dir, unique_role_temp_path, validate_default_skill_file,
    write_role_file,
};
#[cfg(test)]
use file_io::{create_default_skill_temp_file_with, publish_missing_default_skill_file_with};
#[cfg(test)]
use legacy_contexts::OLD_ROOT_CONTEXT_WITH_COORDINATION_MD;
#[cfg(test)]
use legacy_contexts::ROOT_COORDINATION_MESSAGING_PARAGRAPH_BEFORE_ROOM_RENAME;
use legacy_contexts::{
    OLD_DEFERRED_MESSAGING_PARAGRAPH, OLD_ROOT_ROLE_MD, ROOT_CONTEXT_BEFORE_AGENCY_SKILL_MD,
    ROOT_CONTEXT_BEFORE_BOUNDARY_AUDIT_MD, ROOT_CONTEXT_BEFORE_ORCHESTRATOR_RENAME_MD,
    ROOT_CONTEXT_BEFORE_TOKEN_MINIMIZATION_MD, ROOT_CONTEXT_BEFORE_WORKSPACE_PROSE_MD,
    ROOT_COORDINATION_MESSAGING_PARAGRAPH, ROOT_ROLE_MD,
};
#[cfg(test)]
pub(crate) use provisioning::is_root_agent_path_at;
pub(crate) use provisioning::root_agent_path_requires_protection;
#[cfg(test)]
use provisioning::MINIMAL_ROOT_ROLE_MD;
pub(crate) use provisioning::{ensure_default_root_agent_skills_at, verify_live_root_agent_path};
use provisioning::{
    is_link_or_reparse, validate_default_skill_directory, validate_root_agent_root_path,
    validate_root_agent_skills_root,
};
pub use provisioning::{is_root_agent_dir_name, is_root_agent_path};
#[cfg(test)]
use serde_json::Value;
use skill_files::ensure_default_skill_file;
#[cfg(test)]
use skill_files::{max_migratable_len, migrate_default_skill_file, SkillMigration, SkipReason};
#[cfg(test)]
pub(crate) use skill_snapshots::{agency_pre_yaml_fix_snapshot, default_root_skill_dir_names};
use skill_snapshots::{
    AGENCY_AGENTS_ROLES_BEFORE_TOKEN_MINIMIZATION, AGENCY_AGENTS_ROLES_SKILL_PRE_YAML_FIX,
    ROLE_SKILL_BOUNDARY_AUDIT_BEFORE_TOKEN_MINIMIZATION,
};
#[cfg(test)]
pub(crate) use startup::{ensure_root_agent_dir, ensure_root_agent_dir_at};
#[cfg(test)]
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

pub(crate) const CONTEXT_TOKEN_GLOBAL: &str = "$AGENTSCOMMANDER_CONTEXT";

pub const ROOT_AGENT_SESSION_NAME: &str = "Root Agent";
pub const ROOT_AGENT_SENDER: &str = "agentscommander://root-agent";
pub const ROOT_AGENT_SHORT_NAME: &str = "root";
/// Canonical Root context order. The selected file owns all instructional prose.
const ROOT_AGENT_DEFAULT_CONTEXT: &[&str] = &["../Context.root-agent.md", roles::ROLE_FILE_NAME];
/// Frozen pre-979 default, kept for exact legacy recognition during migration.
const ROOT_AGENT_PRE_979_DEFAULT_CONTEXT: &[&str] = &[
    CONTEXT_TOKEN_GLOBAL,
    "../Context.root-agent.md",
    roles::ROLE_FILE_NAME,
];
/// Older default, kept because it must still upgrade to the new default (and so
/// gain the Root supplement) rather than degrade to a bare `["Role.md"]`.
const ROOT_AGENT_OLD_DEFAULT_CONTEXT: &[&str] = &[CONTEXT_TOKEN_GLOBAL, roles::ROLE_FILE_NAME];
const ROOT_AGENT_SKILLS_DIR: &str = "skills";
/// Slack added to the cap in `max_migratable_len`, covering the leading and trailing
/// whitespace that `normalize_role_text` trims away.
const MAX_DEFAULT_SKILL_TRIM_SLACK_BYTES: u64 = 4096;
#[cfg(test)]
static FAIL_ROOT_ROLE_WRITE_ONCE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
const FAIL_ROOT_ROLE_WRITE_MARKER: &str = "FAIL_ROOT_ROLE_WRITE_ONCE";

struct DefaultRootSkill {
    dir_name: &'static str,
    file_name: &'static str,
    content: &'static str,
    /// Frozen, full-text snapshots of versions of this file that we previously shipped and
    /// now consider defective. An on-disk file whose normalized text equals one of these is a
    /// pristine stale default, safe to rewrite. Anything else is a user edit and is never touched.
    ///
    /// An empty list means "never repair this skill", which is today's behavior exactly.
    legacy_snapshots: &'static [&'static str],
}

pub(crate) const SELF_HANDOFF_SKILL_CONTENT: &str =
    include_str!("default_skills/self-handoff/SKILL.md");

const SELF_HANDOFF_DEFAULT_SKILL: DefaultRootSkill = DefaultRootSkill {
    dir_name: "self-handoff",
    file_name: SKILL_MD_FILENAME,
    content: SELF_HANDOFF_SKILL_CONTENT,
    // First shipped version: future versions freeze their predecessors here.
    legacy_snapshots: &[],
};

/// Reuse the existing create-only publisher and pristine-version repair for projects.
pub(crate) fn ensure_project_self_handoff_skill_at(ac_root: &Path) -> Result<(), String> {
    let skills_root = ac_root.join(crate::config::shared_locations::PROJECT_SKILLS_DIR);
    provisioning::ensure_default_root_skill_file(ac_root, &skills_root, &SELF_HANDOFF_DEFAULT_SKILL)
}

pub(crate) const QUESTION_BOARD_SKILL_CONTENT: &str =
    include_str!("default_skills/question-board/SKILL.md");

const QUESTION_BOARD_DEFAULT_SKILL: DefaultRootSkill = DefaultRootSkill {
    dir_name: "question-board",
    file_name: SKILL_MD_FILENAME,
    content: QUESTION_BOARD_SKILL_CONTENT,
    // First shipped version: future versions freeze their predecessors here.
    legacy_snapshots: &[],
};

/// Same create-only publisher and pristine-version repair as the self-handoff skill.
pub(crate) fn ensure_project_question_board_skill_at(ac_root: &Path) -> Result<(), String> {
    let skills_root = ac_root.join(crate::config::shared_locations::PROJECT_SKILLS_DIR);
    provisioning::ensure_default_root_skill_file(
        ac_root,
        &skills_root,
        &QUESTION_BOARD_DEFAULT_SKILL,
    )
}

/// #5914 Seeds each default project skill whose switch is on. `None` (saved switch unknown) and a
/// skill switched off leave the skill exactly as it is: never created, repaired or deleted.
pub(crate) fn ensure_default_project_skills(
    ac_root: &Path,
    seeding: Option<&crate::config::settings::project_skill_seeding::ProjectSkillSeeding>,
) {
    let Some(seeding) = seeding else {
        log::warn!(
            "[project-skills] saved per-skill switch unknown (settings could not be read); \
             default project skills left unchanged under {}",
            ac_root.display()
        );
        return;
    };
    type Ensure = fn(&Path) -> Result<(), String>; // keeps clippy::type_complexity < 250
    let skills: [(&str, bool, Ensure); 2] = [
        (
            "self-handoff",
            seeding.self_handoff,
            ensure_project_self_handoff_skill_at,
        ),
        (
            "question-board",
            seeding.question_board,
            ensure_project_question_board_skill_at,
        ),
    ];
    for (name, enabled, ensure) in skills {
        if enabled {
            if let Err(error) = ensure(ac_root) {
                log::warn!(
                    "[project-skills] default skill {name} unavailable under {}: {error}",
                    ac_root.display()
                );
            }
        }
    }
}

/// #5914 Boot backfill for one project's `.ac`: ensures `project-skills/`, then runs the gate.
pub(crate) fn backfill_default_project_skills(
    ac_root: &Path,
    seeding: &crate::config::settings::project_skill_seeding::ProjectSkillSeeding,
) {
    if let Err(error) = crate::config::shared_locations::ensure_project_skills_dir(ac_root) {
        log::warn!(
            "[project-skills] unavailable under {}: {error}; skipping",
            ac_root.display()
        );
        return;
    }
    ensure_default_project_skills(ac_root, Some(seeding));
}

const DEFAULT_ROOT_SKILLS: &[DefaultRootSkill] = &[
    DefaultRootSkill {
        dir_name: "role-skill-boundary-audit",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/role-skill-boundary-audit/SKILL.md"),
        legacy_snapshots: &[ROLE_SKILL_BOUNDARY_AUDIT_BEFORE_TOKEN_MINIMIZATION],
    },
    DefaultRootSkill {
        dir_name: "agency-agents-roles",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/agency-agents-roles/SKILL.md"),
        legacy_snapshots: &[
            AGENCY_AGENTS_ROLES_SKILL_PRE_YAML_FIX,
            AGENCY_AGENTS_ROLES_BEFORE_TOKEN_MINIMIZATION,
        ],
    },
    #[cfg(windows)]
    DefaultRootSkill {
        dir_name: "rtk-install-windows",
        file_name: SKILL_MD_FILENAME,
        content: include_str!("root_agent_defaults/rtk-install-windows/SKILL.md"),
        legacy_snapshots: &[],
    },
    SELF_HANDOFF_DEFAULT_SKILL,
];

/// Returns `true` iff `target` is the canonical Root Agent reply name.
///
/// Symmetric with `ROOT_AGENT_SENDER` (the `msg.from` value the Root Agent
/// writes when it sends): any peer that received that value as `from` MUST
/// be able to round-trip it back as `--to`.
pub fn is_root_agent_target(target: &str) -> bool {
    target == ROOT_AGENT_SENDER
}

pub fn root_agent_dir() -> Result<String, String> {
    let config_dir =
        super::config_dir().ok_or_else(|| "Could not resolve app config directory".to_string())?;
    Ok(display_path(&config_dir.join(ROOT_AGENT_DIR_NAME)))
}

/// One WARN per path per process; `debug!` thereafter.
///
/// We cannot enumerate the sticky failures. The `ReadOnly` classification catches the one we
/// measured, but a parent directory that denies `FILE_DELETE_CHILD` alongside a deny-`Delete` DACL
/// would fail `ReplaceFileW` forever and is invisible to the attribute check. So the memo lives at
/// the swallow point, not only at the read-only branch, and it closes the whole class rather than
/// one instance.
///
/// No information is lost: `discover_skill_index` keeps emitting its own per-build warning for any
/// skill it still cannot parse (`session_context.rs:45-47`). The user always learns the skill was
/// skipped; they learn our detailed cause once.
///
/// Keyed by path, not a global `AtomicBool`: `session_context.rs:38` gates on
/// `is_root_agent_dir_name`, a BASENAME comparison, so one process can seed several distinct roots.
///
/// **Suppressible at exactly one runtime level, and not the one you would guess.** Measured against
/// `LevelGateLogger` (`logging.rs:80-97`), which gates our own `agentscommander*` targets on
/// `(record.level() as u8) <= runtime_level`:
///
/// | runtime level | this `warn!` is logged | the repair's `info!` is logged |
/// |---|---|---|
/// | Error | **no** | no |
/// | Warn | yes | no |
/// | Info or lower | yes | yes |
///
/// `max_filter_for` (`logging.rs:66`) clamps the global max level to at least Warn, so the `warn!`
/// macro never short-circuits. That clamp exists to keep **third-party** warnings visible, and
/// those
/// take the `self.inner.enabled(..)` branch. Ours do not: at runtime level Error the gate rejects
/// them. A user who has selected Error learns nothing from a failed repair, not even from
/// `discover_skill_index`'s own per-build warning, which is a `warn!` on the same target and is
/// suppressed identically.
///
/// **This set is append-only, and two tests depend on that.** `warn_once_for_path` is its only
/// writer; there is no `remove`, `clear`, `drain`, or `retain` anywhere. That is what lets
/// `migration_skips_non_utf8_file` and the healthy branch of
/// `migration_skips_read_only_destination`
/// assert `!warned_for_path(..)` *after* the act without also asserting it before: a passing
/// post-condition implies the pre-condition only while the set never shrinks. Adding a
/// `#[cfg(test)]`
/// reset helper is a tempting and otherwise reasonable thing to want; it would silently weaken both
/// assertions, and both would then need an explicit pre-assertion, as the positive sites already
/// have.
static SKILL_REPAIR_WARNED: LazyLock<Mutex<HashSet<PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[cfg(test)]
pub(crate) type PrePublishHook = Box<dyn Fn(&Path) -> Result<(), String> + Send>;

/// A MAP keyed by path, not a single slot. `cargo test` runs tests as parallel threads in one
/// process, so with one slot test B's arming overwrites test A's, A finds a path that does not
/// match, skips its hook, and publishes. Intermittent red, and intermittent reds get silenced. The
/// unique *path* never made the single *slot* safe.
///
/// `FAIL_ROOT_ROLE_WRITE_ONCE` is a global `AtomicBool` that is safe only because it is
/// additionally content-gated by a marker inside the content string. That gate is the whole of its
/// safety, and it does not generalize.
///
/// `Send` on `PrePublishHook` is mandatory: a `static` must be `Sync`, and `Mutex<T>: Sync`
/// requires
/// `T: Send`. Omitting it is E0277.
#[cfg(test)]
static PRE_PUBLISH_HOOKS: LazyLock<Mutex<HashMap<PathBuf, PrePublishHook>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(test)]
fn run_pre_publish_hook(path: &Path) -> Result<(), String> {
    // Take the closure OUT of the map before calling it, so a panicking hook cannot poison the lock
    // for every later test and a re-entrant hook cannot deadlock.
    let hook = {
        let mut guard = PRE_PUBLISH_HOOKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(path)
    };
    match hook {
        Some(hook) => hook(path),
        None => Ok(()),
    }
}

/// RAII: a panicking test must not leave a closure armed for whatever test reuses the path.
#[cfg(test)]
pub(crate) struct ArmedHook(PathBuf);

#[cfg(test)]
impl ArmedHook {
    pub(crate) fn new(path: &Path, hook: PrePublishHook) -> Self {
        PRE_PUBLISH_HOOKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(path.to_path_buf(), hook);
        ArmedHook(path.to_path_buf())
    }
}

#[cfg(test)]
impl Drop for ArmedHook {
    fn drop(&mut self) {
        PRE_PUBLISH_HOOKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.0);
    }
}

#[cfg(test)]
mod tests;
