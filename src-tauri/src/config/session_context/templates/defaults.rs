pub const GLOBAL_CONTEXT_TEMPLATE_FILENAME: &str =
    crate::config::instance_artifacts::GLOBAL_CONTEXT_TEMPLATE_FILENAME;
pub(crate) const LEGACY_AGENT_CONTEXT_TEMPLATE_FILENAME: &str = "Context.agent.md";
pub const COORDINATOR_CONTEXT_TEMPLATE_FILENAME: &str = "Context.coordinator.md";
pub const ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME: &str =
    crate::config::instance_artifacts::ROOT_AGENT_CONTEXT_TEMPLATE_FILENAME;

/// Per-platform project `.ac` files whose content IS the rendered
/// `{{HOST_PLATFORM_RULES}}` block (including its `## Host Platform Rules`
/// heading). Project-level only; never seeded in the app-config directory.
pub const HOST_PLATFORM_RULES_FILENAME_WINDOWS: &str = "Context.platform.windows.md";
pub const HOST_PLATFORM_RULES_FILENAME_LINUX: &str = "Context.platform.linux.md";
pub const HOST_PLATFORM_RULES_FILENAME_MACOS: &str = "Context.platform.macos.md";

/// Embedded default content for the `{{HOST_PLATFORM_RULES}}` block on
/// Windows host sessions. Single source for both the `.ac/Context.platform.windows.md` seed
/// and the render fallback.
pub(crate) const DEFAULT_HOST_PLATFORM_RULES_WINDOWS: &str = concat!(
    r#"## Host Platform Rules

Windows host session: invoke `C:\Program Files\Git\bin\bash.exe` directly for all shell work and "#,
    r#"every AgentsCommander CLI invocation; avoid PowerShell whenever Git Bash is available. "#,
    r#"Only if PowerShell is unavoidable, wrap with `& 'C:\Program Files\Git\bin\bash.exe' "#,
    r#"-lc '...'` and capture CLI output with `2>&1 | Out-String`."#
);

/// Embedded default content for the `{{HOST_PLATFORM_RULES}}` block on
/// Linux host sessions (106 bytes; sha256
/// 848e6bd25a001b091dd419fb665d2114abc5e5c2a19429fc820144aaa6190790 at
/// 047248bc). Single source for both the `.ac/Context.platform.linux.md` seed
/// and the render fallback.
pub(crate) const DEFAULT_HOST_PLATFORM_RULES_LINUX: &str = r#"## Host Platform Rules

This session runs on a Linux host; no platform-specific shell routing rules apply."#;

/// Embedded default content for the `{{HOST_PLATFORM_RULES}}` block on
/// macOS host sessions (106 bytes; sha256
/// a305af4fce8148ac80d8e197b02142738a6056959e9b72bee43689b3d01cdc4d at
/// 047248bc). Single source for both the `.ac/Context.platform.macos.md` seed
/// and the render fallback.
pub(crate) const DEFAULT_HOST_PLATFORM_RULES_MACOS: &str = r#"## Host Platform Rules

This session runs on a macOS host; no platform-specific shell routing rules apply."#;

/// C4: the pre-rename spelling of `{{AGENT_REPOS}}`. These bytes are on
/// users' disks: the token was written into every seeded
/// `.ac/Context.AgentsCommander.md` from its first version through v2, and a customized or
/// user-ignored template is preserved by `sync_one_template` and never
/// auto-upgraded. The alias therefore has NO expiry. Never edit.
pub(crate) const LEGACY_AGENT_REPOS_PLACEHOLDER: &str = "{{WORKSPACE_REPOS}}";

pub fn get_default_agent_template() -> &'static str {
    concat!(
        r#"# AgentsCommander Context

You are in AgentsCommander, a terminal session manager coordinating multiple AI agents.

## Core Concepts

- **Team**: the logical capability and organization. It defines membership, who coordinates, and "#,
        r#"which repos are available.
- **Room**: a runtime replica of a team for a specific task. It contains replica agents and "#,
        r#"`repo-*` working repos.

{{WRITE_RESTRICTIONS}}

{{DELEGATED_TASK_REPORTING}}

{{SKILLS_SECTION}}

{{AGENT_REPOS}}

{{CLI_CONTEXT}}

{{HOST_PLATFORM_RULES}}

{{SESSION_CREDENTIALS}}

{{INTER_AGENT_MESSAGING}}

## Answering

Draft, count words, then rewrite to half or fewer; report both counts. Paths, commands, digests, "#,
        r#"figures, and quoted evidence are exempt: not counted, not cut. Never cut a "#,
        r#"fact to reach half; stop at the smallest size that keeps every fact and "#,
        r#"say so.

Use plain, easy language.
"#
    )
}

pub fn get_default_coordinator_template() -> &'static str {
    "You are the orchestrator for your team. You must:\n\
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
     - Do not judge Greenshot screenshot relevance by filename; names can be misleading.\n"
}
