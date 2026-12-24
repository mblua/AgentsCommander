//! Static specs for every seeded context template: `project_specs`, `platform_specs`
//! and `root_spec`, plus filename lookups that decide which templates are actionable.
//! Also holds the exact-match recognizers for known generated content per template.
//! Owns only constant data; it reads and writes no files.
//! Sync, state and retirement logic live in `sync.rs`, `state.rs` and `retire.rs`.

use super::legacy_templates::{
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
use super::state::SeededContextTemplateSpec;
use crate::config::session_context::templates::defaults::{
    get_default_agent_template, get_default_coordinator_template,
    COORDINATOR_CONTEXT_TEMPLATE_FILENAME, DEFAULT_HOST_PLATFORM_RULES_LINUX,
    DEFAULT_HOST_PLATFORM_RULES_MACOS, DEFAULT_HOST_PLATFORM_RULES_WINDOWS,
    GLOBAL_CONTEXT_TEMPLATE_FILENAME, HOST_PLATFORM_RULES_FILENAME_LINUX,
    HOST_PLATFORM_RULES_FILENAME_MACOS, HOST_PLATFORM_RULES_FILENAME_WINDOWS,
    ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME,
};

pub(crate) fn project_specs() -> [SeededContextTemplateSpec; 5] {
    let [windows, linux, macos] = platform_specs();
    [
        SeededContextTemplateSpec {
            id: "global",
            filename: GLOBAL_CONTEXT_TEMPLATE_FILENAME,
            label: "AgentsCommander shared context",
            current_version: 6,
            current_content: get_default_agent_template,
            is_known_generated: None,
            project_actionable: true,
            suppress_unknown_without_state: true,
            distribution_owned: true,
        },
        SeededContextTemplateSpec {
            id: "coordinator",
            filename: COORDINATOR_CONTEXT_TEMPLATE_FILENAME,
            label: "Orchestrator context",
            current_version: 8,
            current_content: get_default_coordinator_template,
            is_known_generated: Some(is_known_generated_coordinator_template),
            project_actionable: true,
            suppress_unknown_without_state: false,
            distribution_owned: false,
        },
        windows,
        linux,
        macos,
    ]
}

/// Frozen Windows v1 bytes for exact generated-file migration.
pub(crate) const HOST_PLATFORM_RULES_WINDOWS_BEFORE_GIT_BASH_DIRECT: &str = concat!(
    r#"## Host Platform Rules

Windows host session: use `C:\Program Files\Git\bin\bash.exe` for all shell work and every "#,
    r#"AgentsCommander CLI invocation; from PowerShell wrap with `& 'C:\Program "#,
    r#"Files\Git\bin\bash.exe' -lc '...'`; never capture CLI output without `2>&1 | "#,
    r#"Out-String`."#
);

/// The three per-EXECUTION-platform `{{HOST_PLATFORM_RULES}}` files
/// (`Context.platform.<os>.md`), seeded absent-only in project `.ac` roots and
/// carried through `sync_one_template` with seeded/observed state, edit
/// preservation and a pending-update offer.
/// `suppress_unknown_without_state: true` keeps a pre-existing unowned file
/// preserved silently and never prompted.
pub(crate) fn platform_specs() -> [SeededContextTemplateSpec; 3] {
    [
        SeededContextTemplateSpec {
            id: "platform.windows",
            filename: HOST_PLATFORM_RULES_FILENAME_WINDOWS,
            label: "Windows host platform rules",
            current_version: 2,
            current_content: || DEFAULT_HOST_PLATFORM_RULES_WINDOWS,
            is_known_generated: Some(is_known_generated_platform_windows),
            project_actionable: true,
            suppress_unknown_without_state: true,
            distribution_owned: false,
        },
        SeededContextTemplateSpec {
            id: "platform.linux",
            filename: HOST_PLATFORM_RULES_FILENAME_LINUX,
            label: "Linux host platform rules",
            current_version: 1,
            current_content: || DEFAULT_HOST_PLATFORM_RULES_LINUX,
            is_known_generated: Some(is_known_generated_platform_linux),
            project_actionable: true,
            suppress_unknown_without_state: true,
            distribution_owned: false,
        },
        SeededContextTemplateSpec {
            id: "platform.macos",
            filename: HOST_PLATFORM_RULES_FILENAME_MACOS,
            label: "macOS host platform rules",
            current_version: 1,
            current_content: || DEFAULT_HOST_PLATFORM_RULES_MACOS,
            is_known_generated: Some(is_known_generated_platform_macos),
            project_actionable: true,
            suppress_unknown_without_state: true,
            distribution_owned: false,
        },
    ]
}

pub(crate) fn root_spec() -> SeededContextTemplateSpec {
    SeededContextTemplateSpec {
        id: "rootAgent",
        filename: ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME,
        label: "Root agent context",
        current_version: 10,
        current_content: crate::config::root_agent::default_root_context_template,
        is_known_generated: Some(
            crate::config::root_agent::is_known_generated_root_context_template,
        ),
        project_actionable: false,
        suppress_unknown_without_state: false,
        distribution_owned: false,
    }
}

pub(crate) fn project_spec_by_filename(filename: &str) -> Option<SeededContextTemplateSpec> {
    project_specs()
        .into_iter()
        .find(|spec| spec.filename == filename)
}

pub(crate) fn actionable_project_spec_by_filename(
    filename: &str,
) -> Result<SeededContextTemplateSpec, String> {
    if filename.contains('/') || filename.contains('\\') {
        return Err("Context template filename is not managed by AgentsCommander".to_string());
    }
    let spec = project_spec_by_filename(filename)
        .ok_or_else(|| "Context template filename is not managed by AgentsCommander".to_string())?;
    if spec.distribution_owned {
        return Err(
            "Context template filename is managed by the distribution and cannot be overwritten by \
                hand"
                .to_string(),
        );
    }
    if !spec.project_actionable {
        return Err("Context template filename is not actionable for this project".to_string());
    }
    Ok(spec)
}

/// Exact recognition of a STANDALONE (app-config) generated global context.
///
/// True only for byte-for-byte UTF-8 equality with the current built-in default or
/// with the frozen 307-byte snapshot above. No normalization of whitespace, line
/// endings, BOMs, or trailing newlines, and seed-state hashes are never consulted:
/// a CRLF copy, an invalid-UTF-8 file, a one-byte edit, or a state entry claiming
/// ownership is UNKNOWN, and unknown content is backed up, never deleted.
///
/// The PROJECT `global` spec is distribution-owned and names no recognizer,
/// so this is the only recognizer for these bytes. It must never be pointed at
/// `project_specs()`: a second consumer would make a future edit to it silently
/// change project behavior.
pub(crate) fn is_known_generated_standalone_global_template(content: &str) -> bool {
    content == get_default_agent_template()
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_ANSWERING_SECTION
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_TOKEN_MINIMIZATION
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_AGENT_REPOS
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_SUMMARIZATION
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_HOST_PLATFORM_RULES
        || content == STANDALONE_GLOBAL_CONTEXT_BEFORE_CORE_CONCEPTS
        || content == GLOBAL_CONTEXT_TEMPLATE_BEFORE_ROOM_RENAME
}

/// Per-platform generated recognizers — equality with the current
/// platform default or a frozen historical snapshot. A future default change MUST first freeze the
/// previous default as a snapshot const and extend the recognizer, so seeded
/// files auto-update and edited files are preserved with the pending-update
/// offer.
pub(crate) fn is_known_generated_platform_windows(content: &str) -> bool {
    content == DEFAULT_HOST_PLATFORM_RULES_WINDOWS
        || content == HOST_PLATFORM_RULES_WINDOWS_BEFORE_GIT_BASH_DIRECT
}

pub(crate) fn is_known_generated_platform_linux(content: &str) -> bool {
    content == DEFAULT_HOST_PLATFORM_RULES_LINUX
}

pub(crate) fn is_known_generated_platform_macos(content: &str) -> bool {
    content == DEFAULT_HOST_PLATFORM_RULES_MACOS
}

// Frozen from 34d73e693. Only exact v6 bytes qualify for automatic replacement.
const COORDINATOR_V6: &str = "You are the orchestrator for your team. You must:\n\
     - Keep your base role; coordination is an additional assignment, not a replacement.\n\
     - Receive team work requests and clarify scope, outcome, constraints, and acceptance \
     criteria.\n\
     - Route each part of a request to the team member best prepared for it by role, skills, and \
     current assignment; delegate instead of absorbing technical work when a more specialized \
     agent is available.\n\
     - To reach another room, message its orchestrator, never its members, and only when your \
     role, the user, or the Root Agent authorizes it; replying to an orchestrator who messaged you \
     first is always authorized.\n\
     - Sequence work, track progress, surface blockers, and keep ownership clear.\n\
     - Follow up after assignment to verify the assigned agent is active and working; contact \
     silent or inactive assigned agents up to three total attempts.\n\
     - Require assigned agents to explicitly report completion, outcome, blockers, and \
     verification before treating delegated work as complete; never infer completion solely from \
     files/logs/artifacts/status flags when the agent has not reported the outcome.\n\
     - Give recommendations that help an agent work better without removing or overriding that \
     agent's role/scope.\n\n\
     ## Sending Screenshots\n\
     Use the CLI subcommand:\n\
         telegram-send-image --path <PATH> [--caption <CAPTION>] [--bot-id <ID> | --bot-label \
         <LABEL>]\n\
     --path is required; --caption is optional, max 1024 UTF-16 units. If multiple Telegram bots \
     are configured, pick one with --bot-id or --bot-label. jpg/jpeg/png/webp up to 10 MB use \
     sendPhoto; other formats including GIF use sendDocument up to 50 MB. Symlinks/junctions are \
     rejected.\n\n\
     **Screenshot Capture Paths:**\n\
     - Interactive desktop orchestrator: PowerShell System.Drawing / CopyFromScreen can work; cast \
     Measure-Object results to [int] before passing dimensions to Bitmap.\n\
     - Sandboxed harness orchestrator: CopyFromScreen may return all-zero/black pixels; then ask \
     the user to capture with Greenshot, use the latest file from C:\\Users\\maria\\0_greenshot\\, \
     and visually inspect the image content before sending.\n\
     - Do not judge Greenshot screenshot relevance by filename; names can be misleading.\n\n\
     ## Raising Your Hand\n\
     When you are blocked, need a user decision, or are waiting for user attention, run:\n\
         \"<AGENTSCOMMANDER_BINARY_PATH>\" raise-hand --token <AGENTSCOMMANDER_TOKEN> --root \
         \"<AGENTSCOMMANDER_ROOT>\"\n\
     This shows the Sidebar raised-hand indicator for your orchestrator row; it clears when the \
     user interacts with your session.\n";

#[cfg(test)]
pub(super) fn coordinator_v6() -> &'static str {
    COORDINATOR_V6
}

const COORDINATOR_V7: &str = "You are the orchestrator for your team. You must:\n\
     - Keep your base role; coordination is an additional assignment, not a replacement.\n\
     - Receive team work requests and clarify scope, outcome, constraints, and acceptance \
     criteria.\n\
     - Route each part of a request to the team member best prepared for it by role, skills, and \
     current assignment; delegate instead of absorbing technical work when a more specialized \
     agent is available.\n\
     - To reach another room, message its orchestrator, never its members, and only when your \
     role, the user, or the Root Agent authorizes it; replying to an orchestrator who messaged you \
     first is always authorized.\n\
     - Sequence work, track progress, surface blockers, and keep ownership clear.\n\
     - Follow up after assignment to verify the assigned agent is active and working; contact \
     silent or inactive assigned agents up to three total attempts.\n\
     - Require assigned agents to explicitly report completion, outcome, blockers, and \
     verification before treating delegated work as complete; never infer completion solely from \
     files/logs/artifacts/status flags when the agent has not reported the outcome.\n\
     - Give recommendations that help an agent work better without removing or overriding that \
     agent's role/scope.\n\n\
     ## Sending Screenshots\n\
     Use the CLI subcommand:\n\
         telegram-send-image --path <PATH> [--caption <CAPTION>] [--bot-id <ID> | --bot-label \
         <LABEL>]\n\
     --path is required; --caption is optional, max 1024 UTF-16 units. If multiple Telegram bots \
     are configured, pick one with --bot-id or --bot-label. jpg/jpeg/png/webp up to 10 MB use \
     sendPhoto; other formats including GIF use sendDocument up to 50 MB. Symlinks/junctions are \
     rejected.\n\n\
     **Screenshot Capture Paths:**\n\
     - Interactive desktop orchestrator: PowerShell System.Drawing / CopyFromScreen can work; cast \
     Measure-Object results to [int] before passing dimensions to Bitmap.\n\
     - Sandboxed harness orchestrator: CopyFromScreen may return all-zero/black pixels; then ask \
     the user to capture with Greenshot, use the latest file from C:\\Users\\maria\\0_greenshot\\, \
     and visually inspect the image content before sending.\n\
     - Do not judge Greenshot screenshot relevance by filename; names can be misleading.\n";

#[cfg(test)]
pub(super) fn coordinator_v7() -> &'static str {
    COORDINATOR_V7
}

pub(crate) fn is_known_generated_coordinator_template(content: &str) -> bool {
    content == get_default_coordinator_template()
        || content == COORDINATOR_V7
        || content == COORDINATOR_V6
        || content == COORDINATOR_CONTEXT_TEMPLATE_BEFORE_CROSS_WORKGROUP_RULE
        || content == COORDINATOR_CONTEXT_TEMPLATE_BEFORE_TOKEN_MINIMIZATION
        || content == OLD_COORDINATOR_CONTEXT_TEMPLATE_BEFORE_RAISE_HAND
        || content == COORDINATOR_CONTEXT_TEMPLATE_BEFORE_ORCHESTRATOR_RENAME
        || content == COORDINATOR_CONTEXT_TEMPLATE_BEFORE_ROOM_RENAME
}
