//! Default agent and coordinator context templates and their rendering.
//! It owns template text only; it does not write context files.

use super::{
    classify_legacy_rendered_default_context, coarse_section_dedup_safe,
    default_context_dynamic_values, heal_stale_global_recorded, mandatory_placeholder_aliases,
    mandatory_section_present_inline, read_context_local_override, read_or_create_context_recorded,
    render_agent_repos_string, render_host_platform_rules_block,
    render_inter_agent_messaging_block, render_workspace_rules_block, LegacyRenderedDefaultContext,
    TemplateTokenSignals, WorkspaceRestrictions, DEFAULT_CLI_CONTEXT,
    DEFAULT_DELEGATED_TASK_REPORTING, DEFAULT_SESSION_CREDENTIALS,
    GLOBAL_CONTEXT_TEMPLATE_FILENAME, LEGACY_AGENT_REPOS_PLACEHOLDER,
    MANDATORY_GLOBAL_CONTEXT_PLACEHOLDERS,
};
use std::path::Path;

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

pub(crate) const PTY_INPUT_COORDINATOR_CONTEXT: &str = concat!(
    r#"## Privileged PTY Input

This capability is present only because this session is an identity-verified room orchestrator "#,
    r#"replica. You may ask AgentsCommander to submit validated text to exactly one "#,
    r#"non-orchestrator member in this same project and room. Resolve the exact target with "#,
    r#"`list-peers-lean`. This writes text into the target coding-agent PTY; it never "#,
    r#"directly executes a host or container OS shell command.

Local host session:
"<AGENTSCOMMANDER_BINARY_PATH>" send --token <AGENTSCOMMANDER_TOKEN> --root "#,
    r#""<AGENTSCOMMANDER_ROOT>" --to "<agent_name>" --pty-input-stdin --mode wake

Container session with `AGENTSCOMMANDER_TRANSPORT=api`:
"<AGENTSCOMMANDER_BINARY_PATH>" send --to "<agent_name>" --pty-input-stdin --mode wake
"<AGENTSCOMMANDER_BINARY_PATH>" pty-input-status --op-id "<operation_id>"

Prefer stdin for multiline or sensitive text. `Queued` is not `Injected`. If confirmation times "#,
    r#"out, keep the reported operation ID and inspect its status; do not "#,
    r#"create a new operation to retry it."#
);

pub(super) const TEMP_ROOM_GRANT: &str = r#"As a verified room orchestrator
  you may exchange messages with Temporary Room agents
(`agentscommander://temp-room/trNN`). This is an explicit
additional exception to the GOLDEN RULE entry ranges, the forbidden-read scope, the refusal
instruction and the Integrity Rules filename patterns above, for these files only. Those
restrictions remain in force for all other paths and files:
- When AgentsCommander gives the canonical `[Message from agentscommander://temp-room/trNN]
  Process this inter-agent message: <path>` notification, you MAY READ exactly that one file.
  It lies in that Temporary Room's `messaging` folder (`.../temp-room-trNN/messaging/`) and is
  named `YYYYMMDD-HHMMSS-temp-room-trNN-to-<roomN>-<you>-<slug>.md`. Read-only: do not list or
  explore the Temporary Room, read any other file there, or write anything there.
- To reply, write `YYYYMMDD-HHMMSS-<roomN>-<you>-to-temp-room-trNN-<slug>.md` in your own
  messaging directory."#;

pub(crate) const TEMP_ROOM_COORDINATOR_CONTEXT: &str = r#"## Temporary Rooms

Find the Temporary Room with `list-peers-lean` and send your reply with
`--to "agentscommander://temp-room/trNN"`. A send fails when the Temporary Room is not running."#;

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

#[allow(
    clippy::too_many_arguments,
    reason = "template render needs roots, skills, cwd, config, mounts, policy"
)]
#[cfg(test)]
pub(crate) fn render_agent_context_template(
    template: &str,
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    restrictions: WorkspaceRestrictions,
) -> String {
    let is_root_agent = super::super::root_agent::is_root_agent_path(agent_root);
    render_captured_template(
        template,
        agent_root,
        matrix_root,
        skills_section,
        cwd_path,
        config,
        repo_mounts,
        is_root_agent,
        restrictions,
        None,
        false,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "inner render adds the root-agent flag to the template inputs"
)]
#[cfg(test)]
pub(crate) fn render_agent_context_template_inner(
    template: &str,
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    is_root_agent: bool,
    restrictions: WorkspaceRestrictions,
) -> String {
    render_captured_template(
        template,
        agent_root,
        matrix_root,
        skills_section,
        cwd_path,
        config,
        repo_mounts,
        is_root_agent,
        restrictions,
        None,
        false,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "same rendering inputs with per-session capture"
)]
fn render_captured_template(
    template: &str,
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    is_root_agent: bool,
    restrictions: WorkspaceRestrictions,
    parts: Option<&mut SessionParts>,
    local: bool,
) -> String {
    let restrictions = if is_root_agent {
        WorkspaceRestrictions::Enforced
    } else {
        restrictions
    };
    let rendered =
        default_context_dynamic_values(agent_root, matrix_root, skills_section, is_root_agent);
    let mut template = template.to_string();
    let signals = TemplateTokenSignals::capture(&template);
    for placeholder in MANDATORY_GLOBAL_CONTEXT_PLACEHOLDERS {
        if template.contains(placeholder)
            || mandatory_placeholder_aliases(placeholder)
                .iter()
                .any(|alias| template.contains(alias))
        {
            // Token (or a frozen legacy spelling of it) present: the replace
            // chain below fills it in place.
            continue;
        }
        // A legacy template wrote this section's prose without its coarse
        // token. Skip the append (dedup) only when the inline heading is present
        // AND deduping is SAFE for this agent/template shape (the per-token
        // dedup-safety invariant). coarse_section_dedup_safe is false for the
        // Root Golden Rule (HIGH-1), for a baked legacy inline copy (stale
        // foreign paths), and for skills/workspace lists; in those cases we fall
        // through and append the CURRENT block instead of trusting the inline.
        if mandatory_section_present_inline(&template, placeholder)
            && coarse_section_dedup_safe(placeholder, is_root_agent, &signals)
        {
            log::debug!(
                "Global context template lacks placeholder {placeholder} but its section is \
                    present inline and safe to dedup; skipping fallback append to avoid duplication"
            );
            continue;
        }
        // Genuinely-absent section, OR an inline copy that is not safe to trust
        // (Root Golden Rule / baked legacy / dynamic list): append the fallback
        // so the agent receives this mandatory governance with current content.
        log::warn!(
            "Global context template is missing mandatory placeholder {placeholder}; \
                appending fallback block"
        );
        template.push_str("\n\n");
        template.push_str(placeholder);
    }

    let agent_repos = render_agent_repos_string(cwd_path, config, repo_mounts, is_root_agent);
    // Computed BEFORE the replace chain (like `agent_repos`): the value
    // feeds the `{{HOST_PLATFORM_RULES}}` replace between `{{CLI_CONTEXT}}` and
    // `{{SESSION_CREDENTIALS}}`. Container sessions (repo_mounts.is_some())
    // render nothing.
    let host_platform_rules = render_host_platform_rules_block(agent_root, repo_mounts);
    // A template may carry the current token, the frozen legacy
    // alias, or - pathologically, if a user pasted both - the two of them.
    // Exactly one block must be emitted, so the alias renders the block only
    // when the current token is absent. Computed AFTER the mandatory loop,
    // because that loop may have appended the current token.
    //
    // This guard is LOAD-BEARING and must never be deleted as dead defensive
    // code: it is the single reason the both-tokens case cannot emit two
    // blocks. Removing it while keeping the `mandatory_placeholder_aliases`
    // arm renders TWO `# Agent Repos` blocks with no raw placeholder left, so
    // `assert_no_raw_template_placeholders` stays green and the only test in
    // the suite that notices is
    // `agent_repos_both_tokens_render_exactly_one_block` (AC-2.3).
    let legacy_repos_replacement = if template.contains("{{AGENT_REPOS}}") {
        ""
    } else {
        agent_repos.as_str()
    };

    let fine = |text: &str| {
        text.replace("{{AGENT_ROOT}}", agent_root)
            .replace("{{MATRIX_SECTION}}", &rendered.matrix_section)
            // The Allowed-bullet family is gone; a legacy hybrid template
            // carrying this fine-grained token renders nothing there (the grant's
            // single carrier is entry 3 inside {{MATRIX_SECTION}}).
            .replace("{{MATRIX_ALLOWED}}", "")
            .replace("{{MESSAGING_EXCEPTION}}", &rendered.messaging_exception)
            .replace("{{MESSAGING_ALLOWED}}", &rendered.messaging_allowed)
            .replace("{{FORBIDDEN_SCOPE}}", &rendered.forbidden_scope)
            .replace("{{GIT_SCOPE}}", &rendered.git_scope)
            .replace("{{PEER_NAME_FORMAT}}", &rendered.peer_name_format)
            .replace(
                "{{SEND_MESSAGE_INSTRUCTIONS}}",
                &rendered.send_message_instructions,
            )
    };
    let rules = render_workspace_rules_block(agent_root, &rendered, restrictions);
    let messaging = render_inter_agent_messaging_block(&rendered);
    let values: [(&str, &str); 9] = [
        ("{{SKILLS_SECTION}}", skills_section),
        ("{{WRITE_RESTRICTIONS}}", &rules),
        ("{{CLI_CONTEXT}}", DEFAULT_CLI_CONTEXT),
        ("{{HOST_PLATFORM_RULES}}", &host_platform_rules),
        ("{{SESSION_CREDENTIALS}}", DEFAULT_SESSION_CREDENTIALS),
        ("{{INTER_AGENT_MESSAGING}}", &messaging),
        (LEGACY_AGENT_REPOS_PLACEHOLDER, legacy_repos_replacement),
        ("{{AGENT_REPOS}}", &agent_repos),
        (
            "{{DELEGATED_TASK_REPORTING}}",
            DEFAULT_DELEGATED_TASK_REPORTING,
        ),
    ];
    if let Some(parts) = parts {
        *parts = SessionParts::partition(&template, &values, fine, agent_root, local);
    }
    values
        .into_iter()
        .fold(fine(&template), |text, (token, value)| {
            text.replace(token, value)
        })
}

#[cfg(test)]
pub(crate) fn render_default_agent_context(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    restrictions: WorkspaceRestrictions,
) -> String {
    render_agent_context_template(
        get_default_agent_template(),
        agent_root,
        matrix_root,
        skills_section,
        cwd_path,
        config,
        repo_mounts,
        restrictions,
    )
}

#[cfg(test)]
pub(crate) fn resolve_agent_context(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
) -> Result<String, String> {
    resolve_agent_context_with_activation(
        agent_root,
        matrix_root,
        skills_section,
        cwd_path,
        config,
        repo_mounts,
        None,
        WorkspaceRestrictions::Enforced,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "resolution adds the manifest activation token to render inputs"
)]
#[cfg(test)]
pub(crate) fn resolve_agent_context_with_activation(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    activation: Option<&crate::config::seed_manifest::ManifestActivationToken>,
    restrictions: WorkspaceRestrictions,
) -> Result<String, String> {
    resolve_captured_context(
        agent_root,
        matrix_root,
        skills_section,
        cwd_path,
        config,
        repo_mounts,
        activation,
        restrictions,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "resolver inputs with per-session capture"
)]
pub(super) fn resolve_captured_context(
    agent_root: &str,
    matrix_root: Option<&str>,
    skills_section: &str,
    cwd_path: &Path,
    config: Option<&serde_json::Value>,
    repo_mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
    activation: Option<&crate::config::seed_manifest::ManifestActivationToken>,
    restrictions: WorkspaceRestrictions,
    mut parts: Option<&mut SessionParts>,
) -> Result<String, String> {
    // Load-bearing guard 2 of 2. This MUST remain the FIRST executable
    // statement of this function. It sits ahead of `read_or_create_context_template`
    // below, which SYNCS (`sync_project_context_template_for_read`) and CREATES
    // (`write_template_if_missing`) the resolved global, and ahead of the
    // `StaleGenerated` arm, which atomically REWRITES it through
    // `heal_stale_global_context_template`.
    //
    // In the dev and workgroup layouts `config_dir()` sits INSIDE a `.ac` tree, so
    // `find_ac_root` resolves the *project's* `Context.AgentsCommander.md`
    // for a Root-named path: moving this guard below the template read "where it
    // reads better" silently reopens a project-file create-and-rewrite. Root's
    // context comes from `render_root_runtime_prologue` instead. In production this
    // function is only ever called with `canonical_root` (:58-59), and the
    // cache-writer branch tests both basenames, so the two guards cannot disagree.
    if super::super::root_agent::is_root_agent_dir_name(agent_root) {
        return Err(format!(
            "Root agent directory {agent_root} must not resolve the global context template; \
                use the dedicated Root builder"
        ));
    }

    let template = read_or_create_context_recorded(
        agent_root,
        GLOBAL_CONTEXT_TEMPLATE_FILENAME,
        get_default_agent_template(),
        activation,
    )?
    .unwrap_or_else(|| get_default_agent_template().to_string());

    // (D1, D3): the classification runs on the BASE template and keeps every
    // one of its side effects, including the `StaleGenerated` self-heal of the base
    // file. Its value is bound rather than returned, and an override then decides the
    // content handed to the session, always as a NON-legacy template: an
    // operator-authored file is by definition not a generated legacy default, and
    // making the outcome independent of the base file's classification is what makes
    // the override behave the same on every machine.
    let render = |template: &str, parts: Option<&mut SessionParts>, local| {
        render_captured_template(
            template,
            agent_root,
            matrix_root,
            skills_section,
            cwd_path,
            config,
            repo_mounts,
            super::super::root_agent::is_root_agent_path(agent_root),
            restrictions,
            parts,
            local,
        )
    };
    let base_result = match classify_legacy_rendered_default_context(
        &template,
        agent_root,
        matrix_root,
        skills_section,
    ) {
        LegacyRenderedDefaultContext::Current => {
            if let Some(parts) = parts.as_deref_mut() {
                *parts = SessionParts::current(&template, skills_section);
            }
            template
        }
        LegacyRenderedDefaultContext::StaleGenerated => {
            let execution =
                heal_stale_global_recorded(agent_root, matrix_root, skills_section, activation);
            if let Some(publication) = execution.published {
                log::debug!(
                    "#664 self-heal: {} published at {}",
                    GLOBAL_CONTEXT_TEMPLATE_FILENAME,
                    publication.published_at
                );
            }
            if let Err(error) = &execution.completion {
                log::warn!("#664 self-heal: {error}");
            }
            render(get_default_agent_template(), parts.as_deref_mut(), false)
        }
        LegacyRenderedDefaultContext::NotLegacy => render(&template, parts.as_deref_mut(), false),
    };
    Ok(
        match read_context_local_override(agent_root, GLOBAL_CONTEXT_TEMPLATE_FILENAME) {
            Some(local) => render(&local, parts, true),
            None => base_result,
        },
    )
}

#[derive(Default)]
pub(super) struct SessionParts {
    title: String,
    rules: String,
    limits: String,
    grants: String,
    intro: String,
    repos: String,
    cli: String,
    platform: String,
    credentials: String,
    messaging: String,
    reporting: String,
    answering: String,
    pub(super) extras: String,
    pub(super) roles: String,
    skills: String,
    #[cfg(test)]
    pub(super) live_render: bool,
}

impl SessionParts {
    pub(super) fn add_index(&mut self, indexes: &str, grants: Vec<std::ops::Range<usize>>) {
        let mut cursor = 0;
        for range in grants {
            self.skills.push_str(&indexes[cursor..range.start]);
            self.grants.push_str(&indexes[range.clone()]);
            cursor = range.end;
        }
        self.skills.push_str(&indexes[cursor..]);
    }

    pub(super) fn join(
        &self,
        temp: bool,
        pty: bool,
        manual: &str,
        auto: &str,
        coordinator: &str,
    ) -> String {
        let mut out = String::new();
        for section in [
            self.title.as_str(),
            &self.rules,
            &self.limits,
            &self.grants,
            if temp { TEMP_ROOM_GRANT } else { "" },
            &self.intro,
            &self.repos,
            &self.cli,
            &self.platform,
            &self.credentials,
            &self.messaging,
            &self.reporting,
            if pty {
                PTY_INPUT_COORDINATOR_CONTEXT
            } else {
                ""
            },
            if temp {
                TEMP_ROOM_COORDINATOR_CONTEXT
            } else {
                ""
            },
            manual,
            auto,
            &self.answering,
            &self.extras,
            &self.roles,
            coordinator,
            &self.skills,
        ] {
            if section.trim().is_empty() {
                continue;
            }
            if !out.is_empty() {
                let n = out.chars().rev().take_while(|c| *c == '\n').count()
                    + section.chars().take_while(|c| *c == '\n').count();
                for _ in n..2 {
                    out.push('\n');
                }
            }
            out.push_str(section);
        }
        out
    }

    // Current equality guarantees the frozen suffix. Dynamic paths and metadata
    // may contain any heading, so work backwards from the last fixed CLI prefix.
    pub(super) fn current(text: &str, skills: &str) -> Self {
        const CLI: &str = concat!(
            "## CLI executable\n\n",
            "Your AgentsCommander session credentials are available as environment variables:"
        );
        const REPORT: &str = concat!(
            "## Delegated Task Reporting\n\n",
            "When finishing a delegated task or getting blocked, you must explicitly reply ",
            "to the coordinator or peer with a concrete artifact or message. Do not just ",
            "remain idle, waiting, or set working to false."
        );
        let (title, rest) = text.split_at(text.find('\n').unwrap_or(text.len()));
        let (intro, rest) = rest.split_at(rest.find("## GOLDEN RULE").unwrap_or(rest.len()));
        let normalized = rest.replace("\r\n", "\n");
        let (before_cli, _) = normalized.rsplit_once(CLI).expect("Current CLI");
        let payload = format!("\n\n{}\n\n", skills.replace("\r\n", "\n"));
        let before_payload = before_cli.strip_suffix(&payload).expect("Current skills");
        let before_report = before_payload
            .strip_suffix(REPORT)
            .expect("Current reporting");

        // Each CRLF contributes one extra byte before the normalized cut.
        let original_offset = |prefix: &str| {
            let lines = prefix.matches('\n').count();
            rest.split_inclusive('\n')
                .take(lines)
                .map(str::len)
                .sum::<usize>()
                + prefix.rsplit('\n').next().unwrap_or("").len()
        };
        let (rules, _) = rest.split_at(original_offset(before_report));
        let (before_payload, _) = rest.split_at(original_offset(before_payload));
        let (before_cli, cli) = rest.split_at(original_offset(before_cli));
        let reporting = &before_payload[rules.len()..];
        let payload = &before_cli[before_payload.len()..];
        Self {
            title: title.into(),
            intro: intro.into(),
            rules: rules.into(),
            reporting: reporting.into(),
            skills: payload.into(),
            cli: cli.into(),
            ..Self::default()
        }
    }

    fn slot(&mut self, token: &str) -> &mut String {
        match token {
            "{{WRITE_RESTRICTIONS}}" => &mut self.rules,
            "{{AGENT_REPOS}}" => &mut self.repos,
            "{{CLI_CONTEXT}}" => &mut self.cli,
            "{{HOST_PLATFORM_RULES}}" => &mut self.platform,
            "{{SESSION_CREDENTIALS}}" => &mut self.credentials,
            "{{INTER_AGENT_MESSAGING}}" => &mut self.messaging,
            "{{DELEGATED_TASK_REPORTING}}" => &mut self.reporting,
            "{{SKILLS_SECTION}}" => &mut self.skills,
            "## Answering" => &mut self.answering,
            _ => &mut self.limits,
        }
    }

    fn from_slots(template: &str, values: &[(&str, &str)]) -> Self {
        let mut parts = Self::default();
        #[cfg(test)]
        {
            parts.live_render = true;
        }
        for &(token, value) in values {
            if template.contains(token) && token != LEGACY_AGENT_REPOS_PLACEHOLDER {
                parts.slot(token).push_str(value);
            }
        }
        if !template.contains("{{AGENT_REPOS}}")
            && template.contains(LEGACY_AGENT_REPOS_PLACEHOLDER)
        {
            parts.repos = values
                .iter()
                .find(|v| v.0 == LEGACY_AGENT_REPOS_PLACEHOLDER)
                .map_or("", |v| v.1)
                .into();
        }
        parts
    }

    fn is_token(line: &str, values: &[(&str, &str)]) -> bool {
        values.iter().any(|v| v.0 == line.trim())
    }

    fn clean_template(template: &str, values: &[(&str, &str)]) -> String {
        let mut clean = String::with_capacity(template.len());
        let mut span = template;
        let mut len = 0;
        for line in template.split_inclusive('\n') {
            if Self::is_token(line, values) {
                clean.push_str(&super::strip_legacy_self_maintenance(&span[..len]));
                clean.push_str(line);
                span = &span[len + line.len()..];
                len = 0;
            } else {
                len += line.len();
            }
        }
        clean.push_str(&super::strip_legacy_self_maintenance(span));
        clean
    }

    fn update_fence(fence: &mut Option<(char, usize)>, trimmed: &str) {
        let marker = trimmed.chars().next().filter(|c| matches!(c, '~' | '`'));
        if let Some(c) = marker {
            let width = trimmed.chars().take_while(|v| *v == c).count();
            if width >= 3 {
                match *fence {
                    None => *fence = Some((c, width)),
                    Some((ch, n)) if c == ch && width >= n && width == trimmed.len() => {
                        *fence = None;
                    }
                    _ => {}
                }
            }
        }
    }

    fn warn_duplicate(root: &str, local: bool) {
        let base = Path::new(GLOBAL_CONTEXT_TEMPLATE_FILENAME);
        let name = if local {
            crate::config::local_overlay::markdown_override_path(base).map_or_else(
                || format!("{} (local)", base.display()),
                |path| path.display().to_string(),
            )
        } else {
            base.display().to_string()
        };
        log::warn!("Ambiguous section in {root}/{name}");
    }

    fn partition(
        template: &str,
        values: &[(&str, &str)],
        fine: impl Fn(&str) -> String,
        root: &str,
        local: bool,
    ) -> Self {
        let mut parts = Self::from_slots(template, values);
        let default = get_default_agent_template();
        let (title, body) = default.split_once('\n').unwrap_or((default, ""));
        let intro = body
            .split("{{WRITE_RESTRICTIONS}}")
            .next()
            .unwrap_or("")
            .trim();
        let clean = Self::clean_template(template, values);
        let mut source = clean.as_str();
        let mut section = "";
        let mut fence = None;
        let mut leading = true;
        let mut seen = Vec::new();
        while !source.is_empty() {
            let line = source.split_inclusive('\n').next().unwrap_or(source);
            source = &source[line.len()..];
            let trimmed = line.trim();
            let standalone = Self::is_token(line, values);
            let top_level = line.len() - line.trim_start_matches(' ').len() <= 3
                && !line.trim_start_matches(' ').starts_with('\t');
            let mut literal = line.to_owned();
            for &(token, _) in values {
                literal = literal.replace(token, "");
            }
            if standalone && fence.is_none() {
                section = "";
                continue;
            }
            if top_level && leading && trimmed.starts_with("# ") && trimmed != "# Agent Repos" {
                parts.title = fine(&literal);
                leading = false;
                continue;
            }
            leading &= trimmed.is_empty();
            if top_level {
                Self::update_fence(&mut fence, trimmed);
            }
            if top_level && fence.is_none() {
                let discovery =
                    section == "{{CLI_CONTEXT}}" && trimmed == "## Self-discovery via --help";
                if !discovery && (trimmed.starts_with("## ") || trimmed.starts_with("# ")) {
                    section = "";
                    if trimmed == "## Answering" {
                        section = "## Answering";
                    } else if let Some(&(token, _)) = values.iter().find(|v| {
                        !template.contains(v.0) && mandatory_section_present_inline(line, v.0)
                    }) {
                        section = token;
                    }
                    if !section.is_empty() {
                        if seen.contains(&section) {
                            Self::warn_duplicate(root, local);
                        }
                        seen.push(section);
                    }
                }
                if section.is_empty() && trimmed == intro.lines().next().unwrap_or("") {
                    let block = &clean[clean.len() - source.len() - line.len()..];
                    let size = block
                        .split_inclusive('\n')
                        .take(intro.lines().count())
                        .map(str::len)
                        .sum::<usize>();
                    if block[..size].trim_end().replace("\r\n", "\n") == intro {
                        parts.intro.push_str(&block[..size]);
                        source = &block[size..];
                        continue;
                    }
                }
            }
            let dest = if literal != line && section != "## Answering" {
                ""
            } else {
                section
            };
            parts.slot(dest).push_str(&fine(&literal));
        }
        if parts.title.is_empty() {
            parts.title = title.into();
        }
        parts
    }
}
