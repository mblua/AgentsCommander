//! Detects and reconstructs legacy generated default contexts so they can
//! be replaced. It reads text only; it does not write files.

use super::default_context::DIRECT_MATRIX_GIT_SCOPE;
use super::default_context_values::root_agency_cache_guidance;
use super::repos::display_path;
use super::skill_index::{
    discover_skill_index, resolve_skill_owner_root, GENERATED_SKILLS_SECTION_INTRO,
    GENERATED_SKILLS_SECTION_REPLICA_LINE,
    GENERATED_SKILLS_SECTION_REPLICA_LINE_BEFORE_ROOM_RENAME,
    LEGACY_GENERATED_SKILLS_SECTION_INTRO,
};
use super::skill_sections::render_skills_section;
pub(crate) enum LegacyRenderedDefaultContext {
    Current,
    StaleGenerated,
    NotLegacy,
}

pub(crate) fn classify_legacy_rendered_default_context(
    template: &str,
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
) -> LegacyRenderedDefaultContext {
    let normalized = normalize_context_for_compat(template);
    let current = normalize_context_for_compat(&current_legacy_rendered_default_context(
        agent_root,
        matrix_root,
        skills_section,
    ));

    if normalized == current {
        return LegacyRenderedDefaultContext::Current;
    }

    if looks_like_generated_legacy_default_context(&normalized) {
        return LegacyRenderedDefaultContext::StaleGenerated;
    }

    LegacyRenderedDefaultContext::NotLegacy
}

pub(crate) fn current_legacy_rendered_default_context(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
) -> String {
    legacy_rendered_default_context_for_compat(agent_root, matrix_root, skills_section)
}

pub(crate) fn looks_like_generated_legacy_default_context(normalized: &str) -> bool {
    if normalized.contains("{{") || normalized.contains("}}") {
        return false;
    }
    // Both spellings. `# Workspace Repos` is frozen: it is what
    // contexts rendered by v1/v2 builds carry on disk. `# Agent Repos` is what
    // this build renders. Neither is in `is_known_legacy_default_heading`, so
    // this guard is a fast path, not the only rejection - AC-3 pins that.
    if normalized.contains("## Core Concepts")
        || normalized.contains("# Workspace Repos")
        || normalized.contains("# Agent Repos")
    {
        return false;
    }

    let Some(expected_candidates) = reconstruct_legacy_rendered_default_context(normalized) else {
        return false;
    };

    expected_candidates
        .iter()
        .any(|expected| normalize_context_for_compat(expected) == normalized)
}

pub(crate) fn reconstruct_legacy_rendered_default_context(normalized: &str) -> Option<[String; 2]> {
    let required_once = [
        "# AgentsCommander Context",
        "## GOLDEN RULE",
        "## Delegated Task Reporting",
        "## CLI executable",
        "## Self-discovery via --help",
        "## Session credentials",
        "### Send a message to another agent",
    ];
    if required_once
        .iter()
        .any(|marker| count_context_occurrences(normalized, marker) != 1)
    {
        return None;
    }
    if !normalized.contains("## Inter-Agent Messaging")
        || !normalized.contains("### List available peers")
        || !has_legacy_default_tail(normalized)
        || has_unknown_legacy_default_heading(normalized)
    {
        return None;
    }

    if !context_markers_in_order(
        normalized,
        &[
            "# AgentsCommander Context",
            "## GOLDEN RULE",
            "## Delegated Task Reporting",
            "## CLI executable",
            "## Self-discovery via --help",
            "## Session credentials",
            "## Inter-Agent Messaging",
            "### List available peers",
        ],
    ) {
        return None;
    }
    if !normalized.contains("The CLI `--help` output documents every subcommand")
        || !normalized.contains("The filesystem directory name is NEVER a valid `--to` value")
        || !normalized.contains(
            "\"<AGENTSCOMMANDER_BINARY_PATH>\" list-peers-lean --token <AGENTSCOMMANDER_TOKEN> \
                --root \"<AGENTSCOMMANDER_ROOT>\"",
        )
    {
        return None;
    }

    let agent_root = extract_legacy_code_block_after(normalized, "assigned root:")?;
    let matrix_root = if normalized.contains("3. **Your origin Agent Matrix") {
        Some(extract_legacy_code_block_after(
            normalized,
            "3. **Your origin Agent Matrix",
        )?)
    } else {
        None
    };
    let skills_section = extract_legacy_skills_section(normalized)?;
    let skill_owner_root = resolve_skill_owner_root(&agent_root, matrix_root.as_deref());
    if !is_provably_generated_legacy_skills_section(&skills_section, skill_owner_root.as_deref()) {
        return None;
    }

    Some([
        legacy_rendered_default_context_for_compat(
            &agent_root,
            matrix_root.as_deref(),
            &skills_section,
        ),
        pre_1072_legacy_rendered_default_context_for_compat(
            &agent_root,
            matrix_root.as_deref(),
            &skills_section,
        ),
    ])
}

pub(crate) fn extract_legacy_code_block_after(value: &str, marker: &str) -> Option<String> {
    let marker_pos = value.find(marker)? + marker.len();
    let after_marker = &value[marker_pos..];
    let fence_pos = after_marker.find("```")? + 3;
    let after_fence = after_marker[fence_pos..].strip_prefix('\n')?;
    let fence_end = after_fence.find("```")?;
    Some(after_fence[..fence_end].trim().to_string())
}

pub(crate) fn extract_legacy_skills_section(value: &str) -> Option<String> {
    let delegated = "## Delegated Task Reporting\n\nWhen finishing a delegated task or getting \
        blocked, you must explicitly reply to the coordinator or peer with a concrete artifact or \
        message. Do not just remain idle, waiting, or set working to false.\n\n";
    let start = value.find(delegated)? + delegated.len();
    let rest = &value[start..];
    let end = rest.find("\n\n## CLI executable")?;
    Some(rest[..end].to_string())
}

pub(crate) fn is_provably_generated_legacy_skills_section(
    section: &str,
    skill_owner_root: Option<&str>,
) -> bool {
    let expected = normalize_context_for_compat(&render_skills_section(&discover_skill_index(
        skill_owner_root,
    )));
    // A section generated before the Room rename carries the frozen
    // pre-rename replica line while `render_skills_section` now emits the
    // current one. CRLF-normalize first as defence in depth, since the byte-
    // pinned constant carries LF; swap while the line still carries its
    // terminating newline; then finish normalizing. Both halves of the swap
    // are constants, so the two sides cannot drift apart.
    let normalized = normalize_context_for_compat(&section.replace("\r\n", "\n").replace(
        GENERATED_SKILLS_SECTION_REPLICA_LINE_BEFORE_ROOM_RENAME,
        GENERATED_SKILLS_SECTION_REPLICA_LINE,
    ));
    if normalized == expected {
        return true;
    }
    // Two byte-pinned swaps now feed this compare. The first swaps the legacy
    // intro: a legacy context rendered before the intro rewrite embeds the
    // frozen OLD intro while `render_skills_section` now emits the current one.
    // The second swaps the byte-pinned pre-Room-rename replica line, above, for the
    // same reason. Either one left un-swapped flips every such file to NotLegacy
    // and kills healing. Every other literal in `render_skills_section` is
    // frozen for this project; if one ever changes, this compare must extend
    // with it or healing dies silently.
    let Some(rest) = normalized.strip_prefix(LEGACY_GENERATED_SKILLS_SECTION_INTRO) else {
        return false;
    };
    let mut swapped = String::with_capacity(GENERATED_SKILLS_SECTION_INTRO.len() + rest.len());
    swapped.push_str(GENERATED_SKILLS_SECTION_INTRO);
    swapped.push_str(rest);
    normalize_context_for_compat(&swapped) == expected
}

pub(crate) fn has_legacy_default_tail(normalized: &str) -> bool {
    normalized.ends_with(
        "\"<AGENTSCOMMANDER_BINARY_PATH>\" list-peers-lean --token <AGENTSCOMMANDER_TOKEN> --root \
            \"<AGENTSCOMMANDER_ROOT>\"\n```",
    )
}

pub(crate) fn has_unknown_legacy_default_heading(normalized: &str) -> bool {
    normalized
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### ")
        })
        .any(|line| !is_known_legacy_default_heading(line))
}

pub(crate) fn is_known_legacy_default_heading(line: &str) -> bool {
    line == "# AgentsCommander Context"
        || line.starts_with("## GOLDEN RULE")
        || matches!(
            line,
            "## Delegated Task Reporting"
                | "## Skills"
                | "### Available Skills"
                | "### Skill Discovery Warnings"
                | "## CLI executable"
                | "## Self-discovery via --help"
                | "## Session credentials"
                | "## Inter-Agent Messaging"
                | "### Send a message to another agent"
                | "### List available peers"
        )
}

pub(crate) fn context_markers_in_order(value: &str, markers: &[&str]) -> bool {
    let mut offset = 0;
    for marker in markers {
        let Some(found) = value[offset..].find(marker) else {
            return false;
        };
        offset += found + marker.len();
    }
    true
}

pub(crate) fn count_context_occurrences(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

pub(crate) fn normalize_context_for_compat(value: &str) -> String {
    value.replace("\r\n", "\n").trim_end().to_string()
}

/// The exact legacy `WORKGROUP_GIT_SCOPE` bytes shipped at d7008b34.
/// Read only by `legacy_rendered_default_context_for_generation`, which
/// reconstructs an older `Context.AgentsCommander.md` for byte
/// comparison. Never used for current runtime output. 220 bytes, sha256
/// A386B52D...566D (plan section 3.12 Table B); pinned by
/// `workgroup_git_scope_split_is_correct`. Never edit.
pub(crate) const WORKGROUP_GIT_SCOPE_BEFORE_ROOM_RENAME: &str =
    "`wg-*/` workgroups are gitignored; origin \
    Agent Matrices are not and can be tracked. Git discovery above replica and Matrix roots is \
    blocked. State-changing Git belongs in `repo-*`; read-only Git is allowed within scope.";

// Frozen warning bytes shipped by older builds. These constants are only for
// compatibility recognition and must never be used for current runtime output.
pub(crate) const LEGACY_GIT_SCOPE_WITH_MATRIX_BEFORE_1072: &str =
    "Your replica directory and origin Agent \
    Matrix are typically inside a parent repository's `.ac/` folder, which is `.gitignore`d. Do \
    NOT run `git` commands that alter state (commit, branch, reset, etc.) from inside either \
    location, because that would affect the parent repo unintentionally. AgentsCommander blocks \
    Git repository discovery above these Project AC Root directories for agent sessions, but you \
    must still switch into the appropriate `repo-*` directory before running Git operations that \
    change repository state. `git status`, `git log`, and `git diff` are fine inside the allowed \
    roots.";
pub(crate) const LEGACY_GIT_SCOPE_WITHOUT_MATRIX_BEFORE_1072: &str =
    "Your agent directory is typically \
    inside a parent repository's `.ac/` folder, which is `.gitignore`d. Do NOT run `git` commands \
    that alter state (commit, branch, reset, etc.) from inside that directory, because that would \
    affect the parent repo unintentionally. AgentsCommander blocks Git repository discovery above \
    these Project AC Root directories for agent sessions, but you must still switch into the \
    appropriate `repo-*` directory before running Git operations that change repository state. \
    `git status`, `git log`, and `git diff` are fine inside the allowed roots.";

enum LegacyGitScopeGeneration {
    Current,
    Before1072,
}

pub(crate) fn legacy_rendered_default_context_for_compat(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
) -> String {
    legacy_rendered_default_context_for_generation(
        agent_root,
        matrix_root,
        skills_section,
        LegacyGitScopeGeneration::Current,
    )
}

pub(crate) fn pre_1072_legacy_rendered_default_context_for_compat(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
) -> String {
    legacy_rendered_default_context_for_generation(
        agent_root,
        matrix_root,
        skills_section,
        LegacyGitScopeGeneration::Before1072,
    )
}

// Keep the legacy format literal outside the renderer so prose wrapping does
// not grow the function. format! expands this macro as a literal at compile time.
macro_rules! legacy_default_context_prose {
    () => {
        concat!(
            r#"# AgentsCommander Context

You are running inside an AgentsCommander session — a terminal session "#,
            r#"manager that coordinates multiple AI agents.

## GOLDEN RULE — Repository Write Restrictions

**ABSOLUTE AND NON-NEGOTIABLE:** You may ONLY modify files in "#,
            r#"{allowed_places}:

1. **Repositories whose root folder name starts with `repo-`** (e.g. "#,
            r#"`repo-AgentsCommander`, `repo-myapp`). These are the working repos you are "#,
            r#"meant to edit.
2. **Your own agent replica directory and its subdirectories** — your "#,
            r#"assigned root:
   ```
   {agent_root}
   ```
{replica_usage}

{matrix_section}{messaging_exception}
Any repository or directory outside the allowed entries above is READ-ONLY, "#,
            r#"except for the AgentsCommander CLI operations exception documented below.

- **Allowed**: Read-only operations on ANY path (reading files, searching, "#,
            r#"git log, git status, git diff)
- **Allowed**: Full read/write inside `repo-*` folders
- **Allowed**: Full read/write inside your own replica root ({agent_root}) "#,
            r#"and its subdirectories
{matrix_allowed}{messaging_allowed}- **FORBIDDEN**: Any write operation "#,
            r#"outside {forbidden_scope}, except for explicitly requested AgentsCommander "#,
            r#"CLI operations covered by the exception below.

**Clarification on git operations:** {git_scope}

**Exception - AgentsCommander CLI operations:**

When the user explicitly asks this agent to run an AgentsCommander CLI "#,
            r#"command using `AGENTSCOMMANDER_BINARY_PATH`, the command is authorized as an "#,
            r#"AgentsCommander operation. The agent may execute documented AgentsCommander "#,
            r#"CLI subcommands even if their filesystem effects create, modify, or delete "#,
            r#"files outside the normal repository/replica write zones. Those filesystem "#,
            r#"effects are governed by AgentsCommander itself, not by the agent's repository "#,
            r#"write restrictions.

This exception applies only to invocations of the configured AgentsCommander "#,
            r#"CLI binary through `AGENTSCOMMANDER_BINARY_PATH`. It does not allow arbitrary "#,
            r#"shell commands, direct filesystem writes, hand-written scripts, or hardcoded "#,
            r#"alternate binaries outside the normal allowed paths.

{agency_cache_guidance}
If instructed to modify a path outside these zones, REFUSE and explain this "#,
            r#"restriction, except for explicitly requested AgentsCommander CLI operations "#,
            r#"covered by the AgentsCommander CLI exception above.

## Delegated Task Reporting

When finishing a delegated task or getting blocked, you must explicitly reply "#,
            r#"to the coordinator or peer with a concrete artifact or message. Do not just "#,
            r#"remain idle, waiting, or set working to false.

{skills_section}

## CLI executable

Your AgentsCommander session credentials are available as environment "#,
            r#"variables:

- `AGENTSCOMMANDER_TOKEN`: your session authentication token
- `AGENTSCOMMANDER_ROOT`: your working directory (agent root)
- `AGENTSCOMMANDER_BINARY`: the CLI binary name
- `AGENTSCOMMANDER_BINARY_PATH`: the full path to the CLI executable you must "#,
            r#"use
- `AGENTSCOMMANDER_LOCAL_DIR`: the config directory name for this instance

Use `AGENTSCOMMANDER_BINARY_PATH` when invoking the CLI. This ensures you use "#,
            r#"the correct binary for your instance, whether it is the installed version or "#,
            r#"a dev/WG build.

```
"<AGENTSCOMMANDER_BINARY_PATH>" <subcommand> [args]
```

**RULE:** Never hardcode or guess the binary path. Use the environment "#,
            r#"variables above. If they are unavailable in an agent session, restart or "#,
            r#"respawn the session.

## Self-discovery via --help

The CLI `--help` output documents every subcommand, flag, and accepted value. "#,
            r#"Use it as a FALLBACK reference for commands or flags NOT covered inline in "#,
            r#"this context.

**For inter-agent messaging and peer discovery**, the sections below (`## "#,
            r#"Inter-Agent Messaging` and `### List available peers`) are the authoritative "#,
            r#"reference. Use the commands in those sections directly — you do NOT need to "#,
            r#"consult `--help` to confirm their syntax.

```
"<AGENTSCOMMANDER_BINARY_PATH>" --help                  # List all subcommands
"<AGENTSCOMMANDER_BINARY_PATH>" send --help             # Full docs for "#,
            r#"sending messages
"<AGENTSCOMMANDER_BINARY_PATH>" list-peers-lean --help  # Full docs for "#,
            r#"discovering peers
```

**RULE:** Only run `--help` if you need a subcommand or flag not documented "#,
            r#"in the sections below, or if a documented command fails unexpectedly.

## Session credentials

Your session credentials are delivered only through the `AGENTSCOMMANDER_*` "#,
            r#"environment variables listed above.

Live token refresh without respawn is not supported, because a parent process "#,
            r#"cannot portably mutate an already-running child process environment. If "#,
            r#"credential validation fails, restart or respawn the session so "#,
            r#"AgentsCommander can create a new child process with fresh env values.

Your agent root is your current working directory.

## Inter-Agent Messaging

### Send a message to another agent

**MANDATORY**: Before sending any message, resolve the exact agent name via "#,
            r#"`list-peers-lean`. Never guess agent names.

**Peer name format** (canonical FQN, exactly what `list-peers-lean` emits in "#,
            r#"the `name` field):

{peer_name_format}

**The filesystem directory name is NEVER a valid `--to` value.** Replica dirs "#,
            r#"like `__agent_shipper` and matrix dirs like `_agent_architect` are on-disk "#,
            r#"paths only — they are not peer names. The `list-peers-lean` JSON `name` field "#,
            r#"is the only authoritative source. If `list-peers-lean` returns an empty "#,
            r#"array, do NOT fall back to scanning `__agent_*` siblings on disk — that "#,
            r#"produces invalid `--to` values. Stop and report the empty result instead.

{send_message_instructions}

The recipient receives a short notification pointing to your file's absolute
path and reads the content via filesystem. Do NOT use `--get-output` — it
blocks and is only for non-interactive sessions. After sending, stay idle and
wait for the reply.

### List available peers

```
"<AGENTSCOMMANDER_BINARY_PATH>" list-peers-lean --token "#,
            r#"<AGENTSCOMMANDER_TOKEN> --root "<AGENTSCOMMANDER_ROOT>"
```
"#,
        )
    };
}

enum MessagingContextMode {
    None,
    Workgroup(String),
    Root(String),
}

fn legacy_rendered_default_context_for_generation(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    git_scope_generation: LegacyGitScopeGeneration,
) -> String {
    let allowed_places = "the entries listed below";
    let replica_usage =
        "   Use this for replica-local scratch, personal notes, inbox/outbox, role drafts, and \
            session artifacts. Do NOT store canonical memory, plans, or skills here. Do NOT \
            write into other agents' replica directories.";
    let (matrix_section, matrix_allowed) = legacy_matrix_sections(matrix_root);
    let messaging_mode = if crate::config::root_agent::is_root_agent_dir_name(agent_root) {
        MessagingContextMode::Root(display_path(
            &std::path::Path::new(agent_root).join(crate::phone::messaging::MESSAGING_DIR_NAME),
        ))
    } else {
        match crate::phone::messaging::workgroup_root(std::path::Path::new(agent_root)) {
            Ok(wg) => MessagingContextMode::Workgroup(display_path(
                &wg.join(crate::phone::messaging::MESSAGING_DIR_NAME),
            )),
            Err(_) => MessagingContextMode::None,
        }
    };
    let (messaging_exception, messaging_allowed) = legacy_messaging_access(&messaging_mode);
    let has_messaging_exception = !matches!(messaging_mode, MessagingContextMode::None);
    let ac_root_phrase = if has_messaging_exception {
        "the workspace root (other than the narrow messaging exception above)"
    } else {
        "the workspace root"
    };
    let forbidden_scope = if matrix_root.is_some() {
        format!(
            "the entries listed above — including other agents' replica directories, any other \
                files inside the Agent Matrix, {ws}, parent project dirs, user home files, or \
                arbitrary paths on disk",
            ws = ac_root_phrase,
        )
    } else {
        format!(
            "the entries listed above — including other agents' replica directories, {ws}, \
                parent project dirs, user home files, or arbitrary paths on disk",
            ws = ac_root_phrase,
        )
    };
    let git_scope = match (git_scope_generation, matrix_root.is_some()) {
        (LegacyGitScopeGeneration::Current, true) => WORKGROUP_GIT_SCOPE_BEFORE_ROOM_RENAME,
        (LegacyGitScopeGeneration::Current, false) => DIRECT_MATRIX_GIT_SCOPE,
        (LegacyGitScopeGeneration::Before1072, true) => LEGACY_GIT_SCOPE_WITH_MATRIX_BEFORE_1072,
        (LegacyGitScopeGeneration::Before1072, false) => {
            LEGACY_GIT_SCOPE_WITHOUT_MATRIX_BEFORE_1072
        }
    };
    let agency_cache_guidance = root_agency_cache_guidance(agent_root);
    let (peer_name_format, send_message_instructions) =
        legacy_messaging_instructions(&messaging_mode);
    format!(
        legacy_default_context_prose!(),
        agent_root = agent_root,
        allowed_places = allowed_places,
        replica_usage = replica_usage,
        matrix_section = matrix_section,
        matrix_allowed = matrix_allowed,
        messaging_exception = messaging_exception,
        messaging_allowed = messaging_allowed,
        forbidden_scope = forbidden_scope,
        git_scope = git_scope,
        agency_cache_guidance = agency_cache_guidance,
        skills_section = skills_section,
        peer_name_format = peer_name_format,
        send_message_instructions = send_message_instructions,
    )
}

fn legacy_matrix_sections(matrix_root: Option<&str>) -> (String, String) {
    let matrix_section = match matrix_root {
        Some(matrix_root) => format!(
            "3. **Your origin Agent Matrix, but only for the canonical agent state listed \
                below:**\n   ```\n   {matrix_root}\n   ```\n   Allowed there:\n   - \
                `memory/`\n   - `plans/`\n   - `skills/`\n   - `Role.md`\n\n",
            matrix_root = matrix_root,
        ),
        None => String::new(),
    };
    let matrix_allowed = match matrix_root {
        Some(matrix_root) => format!(
            "- **Allowed**: Full read/write inside your origin Agent Matrix's `memory/`, \
                `plans/`, `skills/`, and `Role.md` ({matrix_root})\n",
            matrix_root = matrix_root,
        ),
        None => String::new(),
    };
    (matrix_section, matrix_allowed)
}

fn legacy_messaging_access(mode: &MessagingContextMode) -> (String, String) {
    let messaging_exception = match mode {
        MessagingContextMode::Workgroup(path) => format!(
            "**Narrow exception — workgroup messaging directory:**\n\n\
             You MAY create message files inside this directory:\n\n\
             ```\n\
             {path}\n\
             ```\n\n\
             Strictly limited to canonical inter-agent message files whose name matches the \
                 pattern `YYYYMMDD-HHMMSS-<wgN>-<you>-to-<wgN>-<peer>-<slug>.md` (the CLI \
                 rejects any other shape). Used by the two-step protocol described in the \
                 **Inter-Agent Messaging** section below: write the file, then call `send \
                 --send <filename>`. Do NOT modify or delete any message file once written. Do \
                 NOT write any other kind of file here.\n\n",
            path = path,
        ),
        MessagingContextMode::Root(path) => format!(
            "**Narrow exception — Root Agent messaging directory:**\n\n\
             You MAY create message files inside this directory:\n\n\
             ```\n\
             {path}\n\
             ```\n\n\
             Strictly limited to canonical Root Agent inter-agent message files whose name \
                 matches the pattern `YYYYMMDD-HHMMSS-root-to-<wgN>-<coordinator>-<slug>.md` \
                 (the CLI rejects any other shape). Used by the Root Agent coordinator-only \
                 protocol described in the **Inter-Agent Messaging** section below: write the \
                 file, then call `send --send <filename>`. Do NOT modify or delete any message \
                 file once written. Do NOT write any other kind of file here.\n\n",
            path = path,
        ),
        MessagingContextMode::None => String::new(),
    };
    let messaging_allowed = match mode {
        MessagingContextMode::Workgroup(path) => format!(
            "- **Allowed (narrow)**: Create canonical inter-agent message files in your \
                workgroup messaging directory ({path}). No other writes there.\n",
            path = path,
        ),
        MessagingContextMode::Root(path) => format!(
            "- **Allowed (narrow)**: Create canonical Root Agent inter-agent message files in \
                your Root Agent messaging directory ({path}). No other writes there.\n",
            path = path,
        ),
        MessagingContextMode::None => String::new(),
    };
    (messaging_exception, messaging_allowed)
}

fn legacy_messaging_instructions(mode: &MessagingContextMode) -> (String, String) {
    let peer_name_format = match mode {
        MessagingContextMode::Root(_) => "- **Root Agent sessions**: verified WG coordinator \
            replicas only, shaped `<project>:<workgroup>/<agent>` — e.g. \
            `agentscommander:wg-15-dev-team/tech-lead`.\n\nOrigin coordinators and \
            non-coordinator WG replicas are not valid Root Agent targets in #277."
            .to_string(),
        _ => "- **WG replicas** (the common case): `<project>:<workgroup>/<agent>` — e.g. \
            `agentscommander:wg-15-dev-team/dev-rust`.\n- **Origin agents**: \
            `<project>/<agent>` — e.g. `agentscommander/architect`."
            .to_string(),
    };
    let send_message_instructions = match mode {
        MessagingContextMode::Root(path) => format!(
            "Before sending, run `list-peers-lean`; in Root Agent sessions it returns verified \
                WG coordinator replicas only. Use only the JSON `name` values returned by \
                `list-peers-lean`.\n\n\
             Root messaging is **file-based** to avoid PTY truncation. Two steps:\n\n\
             1. Write your message to a new file in the Root Agent messaging directory:\n\n\
             ```\n\
             {path}\n\
             ```\n\n\
             Filename must follow the pattern \
                 `YYYYMMDD-HHMMSS-root-to-<wgN>-<coordinator>-<slug>.md` (UTC timestamp, \
                 sanitized kebab-case slug ≤50 chars).\n\
             2. Fire the send:\n\n\
             ```\n\
             \"<AGENTSCOMMANDER_BINARY_PATH>\" send --token <AGENTSCOMMANDER_TOKEN> --root \
                 \"<AGENTSCOMMANDER_ROOT>\" --to \"<coordinator_name>\" --send <filename> \
                 --mode wake\n\
             ```\n\n\
             **IMPORTANT: `--send` takes the filename ONLY — never a path.**\n\n\
             Origin coordinators and non-coordinator WG replicas are not valid Root Agent \
                 targets in #277.\n",
            path = path,
        ),
        _ => "Messaging is **file-based** to avoid PTY truncation. Two steps:\n\n\
             1. Write your message to a new file in the workgroup messaging directory. The\n\
                directory lives at `<workgroup-root>/messaging/` (walk up from your root\n\
                until you find the parent `wg-<N>-*` folder). Filename must follow the\n\
                pattern `YYYYMMDD-HHMMSS-<wgN>-<you>-to-<wgN>-<peer>-<slug>.md` (UTC\n\
                timestamp, sanitized kebab-case slug ≤50 chars).\n\
             2. Fire the send:\n\n\
             ```\n\
             \"<AGENTSCOMMANDER_BINARY_PATH>\" send --token <AGENTSCOMMANDER_TOKEN> --root \
                 \"<AGENTSCOMMANDER_ROOT>\" --to \"<agent_name>\" --send <filename> --mode wake\n\
             ```\n\n\
             **IMPORTANT: `--send` takes the filename ONLY — never a path.**\n\n\
             - BAD:  `--send \
                 \"C:\\...\\messaging\\20260419-143052-wg3-you-to-wg3-peer-hello.md\"`\n\
             - GOOD: `--send \"20260419-143052-wg3-you-to-wg3-peer-hello.md\"`\n\n\
             The CLI resolves the filename against `<workgroup-root>/messaging/` \
                 automatically. Passing a path triggers `filename '...' contains path \
                 separators or traversal`.\n"
            .to_string(),
    };
    (peer_name_format, send_message_instructions)
}
