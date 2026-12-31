use super::*;
use std::sync::{mpsc, Arc, Barrier};

mod coordinator_and_seed;
mod default_context_access;
mod default_context_render;
mod host_platform;
mod integrity_rules_4752;
mod issue_2832;
mod issue_2868;
mod legacy_sections;
mod local_overlay_1737;
mod materialize;
mod root_and_git_scope;
mod root_builder_and_repos;
mod shared_locations;
mod skill_index;
mod telegram_transfer;
mod temp_room_coordinator_4780;
mod template_heal;
mod template_render;
mod token_accounting;
mod unleash_context_4752;
mod yaml_parity_4470;

fn issue_2832_fixture() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("ac-root-agent");
    std::fs::create_dir_all(&root).unwrap();
    crate::config::seeded_context_templates::ensure_root_context_template(temp.path()).unwrap();
    std::fs::write(
        root.join("Role.md"),
        "---\nname: root\n---\n# Role\nROOT ROLE\n",
    )
    .unwrap();
    (temp, root)
}

fn with_issue_2832_root_config<T>(config_dir: &Path, action: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ROOT_CONTEXT_TEST_CONFIG.with(|slot| *slot.borrow_mut() = None);
        }
    }
    ROOT_CONTEXT_TEST_CONFIG.with(|slot| {
        assert!(slot.borrow().is_none(), "nested Root fixture");
        *slot.borrow_mut() = Some(config_dir.to_path_buf());
    });
    let _reset = Reset;
    action()
}

fn issue_2832_combined(root: &Path, config_dir: &Path, auto: bool) -> String {
    with_issue_2832_root_config(config_dir, || {
        let managed = materialize_agent_context_file_with_filename(
            &path_string(root),
            "AGENTS.md",
            &[],
            true,
            auto,
            None,
        )
        .unwrap()
        .unwrap();
        std::fs::read_to_string(managed).unwrap()
    })
}

fn no_skill_section() -> String {
    render_skills_section(&discover_skill_index(None))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn fixed_publication_time() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339("2026-07-20T10:30:45.123Z")
        .expect("parse fixed publication time")
        .with_timezone(&chrono::Utc)
}

fn canonical_display_path(path: &Path) -> String {
    std::fs::canonicalize(path)
        .map_or_else(|_| display_path(path), |canonical| display_path(&canonical))
}

fn assert_contains_canonical_path(content: &str, path: &Path) {
    let expected = canonical_display_path(path);
    assert!(
        content.contains(&expected),
        "content should contain canonical path {expected}"
    );
}

fn assert_no_raw_template_placeholders(out: &str) {
    assert!(
        !out.contains("{{"),
        "raw opening placeholder marker found:\n{out}"
    );
    assert!(
        !out.contains("}}"),
        "raw closing placeholder marker found:\n{out}"
    );
}

fn assert_mandatory_sections_once(out: &str) {
    assert_eq!(count_context_occurrences(out, "## GOLDEN RULE"), 1);
    assert_eq!(
        count_context_occurrences(out, "## Delegated Task Reporting"),
        1
    );
    assert_eq!(count_context_occurrences(out, "## Skills"), 1);
    assert_eq!(count_context_occurrences(out, "# Agent Repos"), 1);
    assert_eq!(count_context_occurrences(out, "## CLI executable"), 1);
    assert_eq!(count_context_occurrences(out, "## Host Platform Rules"), 1);
    assert_eq!(count_context_occurrences(out, "## Session credentials"), 1);
    assert_eq!(
        count_context_occurrences(out, "## Inter-Agent Messaging"),
        1
    );
}

fn assert_no_broad_read_grant(out: &str) {
    const EXPLICIT_BROAD_GRANTS: [&str; 13] = [
        "Read any path",
        "Read-only operations on ANY path",
        "Read operations on any path",
        "Read any file",
        "Read all paths",
        "Read anywhere",
        "Any path is readable",
        "All paths are readable",
        "Unrestricted read access",
        "Read access is unrestricted",
        "No restrictions on reading",
        "May read without restriction",
        "Read the entire filesystem",
    ];
    const EXPLICIT_PROHIBITIVE_CROSS_WORKSPACE_READ: &str =
        "Do NOT list or explore the other workspace or room, read a second external file or any \
            other file or content there";

    let normalized = normalize_read_policy(out);
    for fragment in EXPLICIT_BROAD_GRANTS {
        let fragment = normalize_read_policy(fragment);
        assert!(
            !normalized.contains(&fragment),
            "broad read grant `{fragment}` found in:\n{out}"
        );
    }

    // This explicit policy sentence is a prohibition. Its comma-separated
    // trailing clause has read-any-file wording, so scan the whole
    // prohibition as one recognized negative rather than misclassifying it.
    let detector_input = out.replace(EXPLICIT_PROHIBITIVE_CROSS_WORKSPACE_READ, "");
    for raw_clause in detector_input.split(['\n', '\r', '.', ';', ':', ',', '!', '?']) {
        let clause = normalize_read_policy(raw_clause);
        if clause.is_empty() {
            continue;
        }
        let tokens = broad_read_tokens(&clause);
        if read_quantifier_universe(&tokens) || quantifier_universe_readable(&tokens) {
            panic!("semantic broad read grant found in clause `{clause}`");
        }

        let has_read_like = tokens.iter().any(|token| is_read_like(token));
        let has_unbounded_modifier = tokens
            .iter()
            .any(|token| matches!(*token, "unrestricted" | "unlimited" | "everywhere"))
            || tokens.windows(2).any(|pair| {
                pair == ["without", "restriction"]
                    || pair == ["without", "limits"]
                    || pair == ["entire", "filesystem"]
            });
        assert!(
            !(has_read_like && has_unbounded_modifier),
            "semantic broad read grant found in clause `{clause}`"
        );
    }
}

fn is_read_like(token: &str) -> bool {
    matches!(token, "read" | "access" | "inspect" | "search")
}

fn is_quantifier(token: &str) -> bool {
    matches!(token, "any" | "all")
}

fn is_universe(token: &str) -> bool {
    matches!(token, "path" | "file" | "directory" | "location")
}

fn read_quantifier_universe(tokens: &[&str]) -> bool {
    for (read_index, token) in tokens.iter().enumerate() {
        if !is_read_like(token) {
            continue;
        }
        let quantifier_end = (read_index + 7).min(tokens.len());
        for quantifier_index in (read_index + 1)..quantifier_end {
            if !is_quantifier(tokens[quantifier_index]) {
                continue;
            }
            let universe_end = (quantifier_index + 4).min(tokens.len());
            if tokens[(quantifier_index + 1)..universe_end]
                .iter()
                .any(|token| is_universe(token))
            {
                return true;
            }
        }
    }
    false
}

fn quantifier_universe_readable(tokens: &[&str]) -> bool {
    for (quantifier_index, token) in tokens.iter().enumerate() {
        if !is_quantifier(token) {
            continue;
        }
        let universe_end = (quantifier_index + 4).min(tokens.len());
        for universe_index in (quantifier_index + 1)..universe_end {
            if !is_universe(tokens[universe_index]) {
                continue;
            }
            let readable_end = (universe_index + 7).min(tokens.len());
            for readable_index in (universe_index + 1)..readable_end {
                let directly_readable = tokens[readable_index] == "readable";
                let may_or_can_be_read = readable_index + 2 < tokens.len()
                    && matches!(tokens[readable_index], "may" | "can")
                    && tokens[readable_index + 1] == "be"
                    && tokens[readable_index + 2] == "read";
                if directly_readable || may_or_can_be_read {
                    return true;
                }
            }
        }
    }
    false
}

#[test]
#[should_panic(expected = "semantic broad read grant")]
fn broad_read_detector_flags_read_quantifier_universe() {
    assert_no_broad_read_grant("agents may inspect any directory");
}

#[test]
#[should_panic(expected = "semantic broad read grant")]
fn broad_read_detector_flags_quantifier_universe_readable() {
    assert_no_broad_read_grant("all paths can be read");
}

#[test]
#[should_panic(expected = "semantic broad read grant")]
fn broad_read_detector_flags_unbounded_read() {
    assert_no_broad_read_grant("read without restriction");
}

#[test]
fn broad_read_detector_flags_each_explicit_grant() {
    let grants = [
        "Read any path",
        "Read-only operations on ANY path",
        "Read operations on any path",
        "Read any file",
        "Read all paths",
        "Read anywhere",
        "Any path is readable",
        "All paths are readable",
        "Unrestricted read access",
        "Read access is unrestricted",
        "No restrictions on reading",
        "May read without restriction",
        "Read the entire filesystem",
    ];
    for grant in grants {
        let err = std::panic::catch_unwind(|| assert_no_broad_read_grant(grant)).expect_err(grant);
        let message = err.downcast_ref::<String>().expect(grant);
        assert!(message.contains("broad read grant `"), "{grant}: {message}");
    }
}

#[test]
fn broad_read_detector_accepts_prohibition_and_task_read() {
    assert_no_broad_read_grant(
        "Do NOT list or explore the other workspace or room, read a second external file or any \
            other file or content there. Agents read the task file.",
    );
}

fn broad_read_tokens(clause: &str) -> Vec<&str> {
    clause
        .split_whitespace()
        .map(|token| match token {
            "reads" | "reading" => "read",
            "accesses" | "accessing" => "access",
            "inspects" | "inspecting" => "inspect",
            "searches" | "searching" => "search",
            "paths" => "path",
            "files" => "file",
            "directories" => "directory",
            "locations" => "location",
            other => other,
        })
        .collect()
}

// ---- presence-aware append-fallback tests ----------------------------

/// Compact mirror of the real stale-hybrid `Context.AgentsCommander.md`: the
/// governance sections written INLINE with fine-grained tokens, but WITHOUT
/// the coarse `{{...}}` tokens the current renderer expects, and without an
/// inline `# Agent Repos` section. The Golden Rule heading carries a
/// trailing descriptor (exercises the prefix match) and the Self-discovery
/// prose carries the realistic backtick reference to `## Inter-Agent
/// Messaging` (exercises line-anchoring over `contains`).
const STALE_HYBRID_TEMPLATE: &str = concat!(
    r#"# AgentsCommander Context

You are running inside an AgentsCommander session.

## GOLDEN RULE - Repository Write Restrictions

You may ONLY modify files in the entries listed below:

1. Repositories whose root folder name starts with `repo-`.
2. Your own agent replica directory:
   ```
   {{AGENT_ROOT}}
   ```

{{MATRIX_SECTION}}{{MESSAGING_EXCEPTION}}Anything outside the allowed entries is READ-ONLY.

- **Allowed**: Read-only operations on ANY path
- **Allowed**: Full read/write inside your own replica root ({{AGENT_ROOT}})
{{MATRIX_ALLOWED}}{{MESSAGING_ALLOWED}}- **FORBIDDEN**: Any write operation outside "#,
    r#"{{FORBIDDEN_SCOPE}}.

**Clarification on git operations:** {{GIT_SCOPE}}

## Delegated Task Reporting

When finishing a delegated task or getting blocked, reply with a concrete artifact.

{{SKILLS_SECTION}}

## CLI executable

Your AgentsCommander credentials are in environment variables.

## Self-discovery via --help

For peer discovery, the sections below (`## Inter-Agent Messaging` and `### List available "#,
    r#"peers`) are the authoritative reference.

## Session credentials

Your session credentials are delivered only through the `AGENTSCOMMANDER_*` environment variables.

## Inter-Agent Messaging

### Send a message to another agent

Resolve the exact agent name via `list-peers-lean`.

**Peer name format**:

{{PEER_NAME_FORMAT}}

{{SEND_MESSAGE_INSTRUCTIONS}}

### List available peers

Run list-peers-lean.
"#
);

/// Render a raw global-context template through the function under change,
/// with an explicit `is_root_agent` flag. A temp-dir round trip cannot force
/// `is_root_agent` (it keys on `is_root_agent_path` vs the real config dir),
/// so the behavior is tested by calling the renderer directly (mirrors the
/// existing `default_context_as_root` helper).
fn render_global_template_for_test(
    template: &str,
    agent_root: &str,
    is_root_agent: bool,
) -> String {
    render_agent_context_template_inner(
        template,
        agent_root,
        None,
        &no_skill_section(),
        Path::new(agent_root),
        None,
        None,
        is_root_agent,
        WorkspaceRestrictions::Enforced,
    )
}

/// Count real section HEADING LINES (a trimmed line, prefix-matched for the
/// Golden Rule descriptor, exact for the rest), NOT raw substrings. A raw
/// substring count over-counts the legitimate mid-line backtick reference
/// `` `## Inter-Agent Messaging` `` in the Self-discovery prose; this counts
/// only true headings, mirroring `mandatory_section_present_inline`.
fn count_section_headings(out: &str, heading: &str) -> usize {
    out.lines()
        .map(str::trim)
        .filter(|line| {
            if heading == "## GOLDEN RULE" {
                line.starts_with(heading)
            } else {
                *line == heading
            }
        })
        .count()
}

fn seed_stale_managed_context_files(agent_root: &Path) {
    for filename in MANAGED_CONTEXT_FILENAMES {
        let filename = *filename;
        std::fs::write(agent_root.join(filename), "STALE_MANAGED_CONTEXT")
            .expect("write stale managed context");
    }
}

fn assert_only_selected_managed_context_file_exists(agent_root: &Path, expected_filename: &str) {
    for filename in MANAGED_CONTEXT_FILENAMES {
        let filename = *filename;
        assert_eq!(
            agent_root.join(filename).exists(),
            filename == expected_filename,
            "managed context file presence mismatch for {filename}"
        );
    }
}

struct PartialFailWriter {
    file: std::fs::File,
    bytes_written: usize,
    fail_after_bytes: usize,
}

impl Write for PartialFailWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes_written >= self.fail_after_bytes {
            return Err(std::io::Error::other("injected write failure"));
        }

        let remaining = self.fail_after_bytes - self.bytes_written;
        let write_len = remaining.min(buf.len());
        let written = self.file.write(&buf[..write_len])?;
        self.bytes_written += written;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl ContextTemplateWriter for PartialFailWriter {
    fn sync_all(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct BlockingPartialWriter {
    file: std::fs::File,
    bytes_written: usize,
    first_chunk_len: usize,
    partial_written_tx: Option<mpsc::Sender<()>>,
    release_barrier: Arc<Barrier>,
}

impl Write for BlockingPartialWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes_written == 0 {
            let write_len = self.first_chunk_len.min(buf.len());
            let written = self.file.write(&buf[..write_len])?;
            self.bytes_written += written;
            if let Some(tx) = self.partial_written_tx.take() {
                tx.send(()).expect("notify partial write");
            }
            self.release_barrier.wait();
            return Ok(written);
        }

        let written = self.file.write(buf)?;
        self.bytes_written += written;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl ContextTemplateWriter for BlockingPartialWriter {
    fn sync_all(&mut self) -> std::io::Result<()> {
        self.file.sync_all()
    }
}

fn write_skill(matrix_root: &Path, folder: &str, content: &str) -> PathBuf {
    let skill_dir = matrix_root.join(SKILLS_DIR_NAME).join(folder);
    std::fs::create_dir_all(&skill_dir).expect("create skill dir");
    let skill_path = skill_dir.join(SKILL_MD_FILENAME);
    std::fs::write(&skill_path, content).expect("write SKILL.md");
    skill_path
}

fn assert_global_context_before_one_role(content: &str, role_marker: &str) {
    assert!(content.contains("# AgentsCommander Context"));
    assert!(content.contains("# Context: Role.md"));
    assert_eq!(
        content.matches(role_marker).count(),
        1,
        "Role.md content should be included exactly once"
    );
    let global_index = content
        .find("# AgentsCommander Context")
        .expect("global context present");
    let role_index = content.find(role_marker).expect("role content present");
    assert!(
        global_index < role_index,
        "Role.md should be appended after the global context"
    );
}

// Self-heal tests --------------------------------------------------

/// Assert no `.Context.AgentsCommander.md.<pid>.<n>.tmp` scratch file was
/// left behind by an atomic replace in `dir`.
fn assert_no_context_template_temp_leftover(dir: &Path) {
    for entry in std::fs::read_dir(dir).expect("read context dir") {
        let name = entry.expect("dir entry").file_name();
        let name = name.to_string_lossy();
        assert!(
            !(name.starts_with(".Context.AgentsCommander.md") && name.ends_with(".tmp")),
            "stray temp template left behind: {name}"
        );
    }
}

fn issue_2868_cache(root: &Path) -> String {
    let cache = ensure_session_context(&display_path(root)).expect("publish session cache");
    std::fs::read_to_string(cache).unwrap()
}

// Deliberately independent of renderer constants: removing or weakening the
// authorization while leaving catalog entries must fail these cache tests.
fn issue_2868_assert_permission(content: &str, root: &Path) {
    // Canonicalize the authoritative parent, not an occupied source that
    // might be a rejected junction/link to an external target.
    let root = display_path(
        &canonical_or_original(root.parent().expect("project .ac parent"))
            .join(root.file_name().expect("project skills basename")),
    );
    let paragraph = format!(
        "Filesystem authorization amendment: You MAY READ {root} and its \
        descendants, including skill bodies and supporting resources. This is an explicit \
        additional exception to every preceding filesystem restriction in this context, including \
        the GOLDEN RULE absolute/exclusive entry ranges, the forbidden-read scope, the refusal \
        instruction, and any statement that nothing else under .ac is readable. Those restrictions \
        remain in force for all other paths. This amendment grants no write permission and no \
        access to external link/reference targets; those require an existing independent \
        permission. Private agent state and TASK.md write protection remain unchanged. This read \
        authorization also applies when no preceding filesystem rule exists."
    );
    assert_eq!(content.matches(&paragraph).count(), 1, "{content}");
    assert_eq!(content.matches("## Project Skills").count(), 1);
}

fn make_valid_replica(temp: &std::path::Path) -> (PathBuf, PathBuf, PathBuf, String) {
    let ac_root = temp.join(".ac");
    let room_root = ac_root.join("room-19-dev-team");
    let replica_root = room_root.join("__agent_dev-rust");
    let matrix_dir = ac_root.join("_agent_dev-rust");
    std::fs::create_dir_all(&replica_root).expect("replica dir");
    std::fs::create_dir_all(&matrix_dir).expect("matrix dir");
    std::fs::write(
        replica_root.join("config.json"),
        "{\"identity\": \"../../_agent_dev-rust\"}",
    )
    .expect("replica config");
    (
        canonical_or_original(&ac_root),
        canonical_or_original(&room_root),
        canonical_or_original(&replica_root),
        display_path(&canonical_or_original(&matrix_dir)),
    )
}

fn normalize_read_policy(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut pending_space = false;
    for ch in text.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            if pending_space && !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push(ch);
            pending_space = false;
        } else {
            // This deliberately treats backticks, ASCII/Unicode hyphens,
            // punctuation, and repeated whitespace as the same separator.
            pending_space = true;
        }
    }
    normalized
}

fn assert_session_order(text: &str, sections: &[&str]) {
    let mut offset = 0;
    for &section in sections {
        assert_eq!(text.matches(section).count(), 1, "expected one {section:?}");
        offset += text[offset..]
            .find(section)
            .unwrap_or_else(|| panic!("out of order {section:?}"))
            + section.len();
    }
}

fn ordered_replica(ac: &Path, matrix: &str) {
    let team = ac.join("_team_dev-team");
    std::fs::create_dir_all(&team).unwrap();
    std::fs::write(
        team.join("config.json"),
        r#"{"agents":["../_agent_dev-rust"]}"#,
    )
    .unwrap();
    std::fs::write(
        Path::new(matrix).join("Role.md"),
        "ROLE_5991\n## Answering\nROLE_END",
    )
    .unwrap();
    write_skill(
        Path::new(matrix),
        "agent",
        "---\nname: agent\ndescription: Agent\n---\n",
    );
}

fn managed_session(
    root: &str,
    coordinator: bool,
    auto: bool,
    mounts: Option<&crate::pty::container_repos::RepoMountResolution>,
) -> String {
    let name = if auto {
        CLAUDE_MD_FILE_NAME
    } else {
        AGENTS_MD_FILE_NAME
    };
    let path =
        materialize_agent_context_file_with_filename(root, name, &[], coordinator, auto, mounts)
            .unwrap()
            .unwrap();
    std::fs::read_to_string(path).unwrap()
}

fn platform_versions(ac: &Path) -> [serde_json::Value; 3] {
    let path =
        ac.join(crate::config::seeded_context_templates::SEEDED_CONTEXT_TEMPLATE_STATE_FILENAME);
    let state: serde_json::Value = std::fs::read(path)
        .ok()
        .map(|data| serde_json::from_slice(&data).unwrap())
        .unwrap_or_default();
    ["platform.windows", "platform.linux", "platform.macos"].map(|k| state["templates"][k].clone())
}

#[test]
fn direct_session_keeps_selected_supplements_before_role_and_skills() {
    let temp = tempfile::tempdir().unwrap();
    let (ac, _, _, matrix) = make_valid_replica(temp.path());
    ordered_replica(&ac, &matrix);
    let dir = Path::new(&matrix);
    let second = ac.join("_team_z-team");
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(
        second.join("config.json"),
        r#"{"agents":["../_agent_dev-rust"]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("a.md"),
        "A_EXTRA\n## Self-Maintenance\nREMOVE_EXTRA",
    )
    .unwrap();
    std::fs::write(dir.join("b.md"), "B_EXTRA\n## Project Skills (custom)").unwrap();
    std::fs::write(
        dir.join("config.json"),
        r#"{"context":["Role.md","b.md","a.md","Role.md"]}"#,
    )
    .unwrap();
    std::fs::write(ac.join("Context.coordinator.local.md"), "  \n").unwrap();
    let out = managed_session(&matrix, true, false, None);
    assert_session_order(
        &out.replace('\\', "/"),
        &[
            "## GOLDEN RULE",
            "_team_dev-team/team-skills and its",
            "_team_z-team/team-skills and its",
            "## Core Concepts",
            "## CLI executable",
            "## Host Platform Rules",
            "## Manual context clear",
            "Use plain, easy language.",
            "B_EXTRA",
            "A_EXTRA",
            "ROLE_5991",
            "## Project Skills\n",
            "## Team Skills",
            "## Skills\n",
        ],
    );
    assert!(!out.contains("REMOVE_EXTRA"));
    assert!(!out.contains("# Orchestrator Context"));
    assert!(!out.contains("## Temporary Rooms"));
    std::fs::write(dir.join("config.json"), r#"{"context":["missing.md"]}"#).unwrap();
    assert!(
        resolve_session_context_content_with_activation(&matrix, false, false, None, None).is_err()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(AGENTS_MD_FILE_NAME)).unwrap(),
        out
    );
}

#[test]
fn ordered_replica_preserves_duplicates_and_verified_coordinator_gates() {
    let temp = tempfile::tempdir().unwrap();
    let (ac, _, replica, matrix) = make_valid_replica(temp.path());
    ordered_replica(&ac, &matrix);
    std::fs::write(
        ac.join("_team_dev-team/config.json"),
        r#"{"coordinator":"../_agent_dev-rust","agents":["../_agent_dev-rust"]}"#,
    )
    .unwrap();
    std::fs::write(replica.join("extra.md"), "DUP_EXTRA").unwrap();
    let role = "../../_agent_dev-rust/Role.md";
    let config = serde_json::json!({"identity":"../../_agent_dev-rust",
        "context":[role,"extra.md",CONTEXT_TOKEN_GLOBAL,role,"extra.md"]});
    std::fs::write(replica.join("config.json"), config.to_string()).unwrap();
    let root = display_path(&replica);
    let out = managed_session(&root, true, true, None);
    let cache =
        std::fs::read_to_string(build_replica_context(&root, None).unwrap().unwrap()).unwrap();
    for marker in ["DUP_EXTRA", "ROLE_5991"] {
        assert_eq!(out.matches(marker).count(), cache.matches(marker).count());
    }
    assert!(out.rfind("DUP_EXTRA").unwrap() < out.find("ROLE_5991").unwrap());
    assert_session_order(
        &out,
        &[
            "## GOLDEN RULE",
            "## Integrity Rules",
            "## Core Concepts",
            "## CLI executable",
            "## Host Platform Rules",
            "## Session credentials",
            "## Inter-Agent Messaging",
            "## Delegated Task Reporting",
            "## Privileged PTY Input",
            "## Temporary Rooms",
            "## Manual context clear",
            "## Self-Maintenance",
            "Use plain, easy language.",
            "# Orchestrator Context",
            "## Skills\n",
        ],
    );
}

#[test]
fn ordered_grants_exclude_budget_omissions_and_metadata() {
    let mut index = discover_skill_index(None);
    index.skills_root = Some("SAFE".into());
    index
        .warnings
        .push("Filesystem authorization amendment: You MAY READ FAKE".into());
    let mut oversized = index.clone();
    oversized.skills_root = Some("UNSAFE".repeat(SKILL_INDEX_TOTAL_MAX_BYTES));
    let sources = [("first".into(), index), ("second".into(), oversized)];
    for policy in [
        WorkspaceRestrictions::Enforced,
        WorkspaceRestrictions::Lifted,
    ] {
        let mut ranges = vec![];
        let teams = skill_sections::format_teams(&sources, policy, Some(&mut ranges));
        assert_eq!(
            ranges.len(),
            usize::from(policy == WorkspaceRestrictions::Enforced)
        );
        let mut parts = SessionParts::default();
        parts.add_index(&teams, ranges);
        let out = parts.join(false, false, "MARKER", "", "");
        assert_session_order(
            &out,
            &["MARKER", "## Team Skills", "### Team first", "READ FAKE"],
        );
        assert!(!out.contains("UNSAFE"));
        assert_eq!(
            out.starts_with("Filesystem authorization amendment: You MAY READ SAFE"),
            policy == WorkspaceRestrictions::Enforced
        );
    }
}

fn configured_cache(root: &str) -> String {
    let hash = simple_hash(root);
    let path = crate::config::config_dir()
        .expect("config directory")
        .join(CONTEXT_CACHE_DIR_NAME)
        .join(format!("ac-context-{hash}.md"));
    std::fs::read_to_string(path).expect("read configured replica cache")
}

fn expected_global_cache(text: &str, root: &str, matrix: &str) -> String {
    let matrix = Some(matrix);
    let index = discover_skill_index(matrix);
    let policy = WorkspaceRestrictions::Enforced;
    let dir = Path::new(root);
    let config = std::fs::read_to_string(dir.join("config.json")).unwrap();
    let config = serde_json::from_str(&config).unwrap();
    let mut expected = render_agent_context_template_inner(
        text,
        root,
        matrix,
        &render_skills_section(&index),
        dir,
        Some(&config),
        None,
        false,
        policy,
    );
    expected.push_str(&project_skills_for_session(root, matrix, &index, policy));
    expected.push_str(&team_skills_for_session(root, matrix, policy));
    expected
}

#[test]
fn ordered_cleanup_stops_at_tokens_and_preserves_indented_answering() {
    for local in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let (ac, _, replica, matrix) = make_valid_replica(temp.path());
        ordered_replica(&ac, &matrix);
        let path = ac.join(if local {
            "Context.AgentsCommander.local.md"
        } else {
            GLOBAL_CONTEXT_TEMPLATE_FILENAME
        });
        for indent in ["    ", "\t"] {
            let answer =
                format!("## Answering\n\n{indent}## Example\nOpaque Answer\n{indent}~~~\n");
            let prefix = "## Self-Maintenance\nOLD\n{{WRITE_RESTRICTIONS}}\nOPERATOR_LIMIT\n";
            let text = format!("{prefix}{answer}   ## Next\nNEXT_LIMIT\n");
            std::fs::write(&path, text).unwrap();
            for auto in [false, true] {
                let out = managed_session(&display_path(&replica), false, auto, None);
                assert!(!out.contains("\nOLD\n"));
                assert_session_order(
                    &out,
                    &[
                        "## GOLDEN RULE",
                        "OPERATOR_LIMIT",
                        "NEXT_LIMIT",
                        "## Manual context clear",
                        &answer,
                        "ROLE_5991",
                    ],
                );
            }
        }
    }
}

#[test]
fn ordered_current_ignores_reporting_in_paths_and_metadata() {
    let root = "/work/## Delegated Task Reporting/project";
    for skills in [
        "",
        "## Skills\n## Delegated Task Reporting\n## CLI executable\n  ",
    ] {
        for newline in ["\n", "\r\n"] {
            let raw = current_legacy_rendered_default_context(root, None, skills);
            let raw = raw.replace('\n', newline) + "  ";
            let parts = SessionParts::current(&raw, skills);
            let out = parts.join(false, false, "", "", "");
            let start = raw.find("## GOLDEN RULE").unwrap();
            let end = raw
                .find(&format!(
                    "{newline}## Delegated Task Reporting{newline}{newline}When"
                ))
                .unwrap();
            let rules = &raw[start..=end];
            assert!(rules.contains(root));
            assert!(rules.contains("Read-only operations on ANY path"));
            assert_session_order(
                &out,
                &[
                    rules,
                    "\n## Inter-Agent Messaging",
                    &format!("## Delegated Task Reporting{newline}{newline}When finishing"),
                ],
            );
            let cli = raw
                .rfind(&format!("## CLI executable{newline}{newline}Your"))
                .unwrap();
            assert!(out.contains(&raw[cli..]));
        }
    }
}

#[test]
fn ordered_hybrid_keeps_discovery_with_inline_cli() {
    let temp = tempfile::tempdir().unwrap();
    let (ac, room, replica, matrix) = make_valid_replica(temp.path());
    ordered_replica(&ac, &matrix);
    std::fs::create_dir(room.join("repo-Example")).unwrap();
    std::fs::write(
        replica.join("config.json"),
        r#"{"identity":"../../_agent_dev-rust","repos":["../repo-Example"]}"#,
    )
    .unwrap();
    std::fs::write(
        ac.join(GLOBAL_CONTEXT_TEMPLATE_FILENAME),
        STALE_HYBRID_TEMPLATE,
    )
    .unwrap();
    let out = managed_session(&display_path(&replica), false, false, None);
    assert_session_order(
        &out,
        &[
            "## GOLDEN RULE",
            "# Agent Repos",
            "## CLI executable",
            "## Self-discovery via --help",
            "For peer discovery, the sections below",
            "## Session credentials",
            "\n## Inter-Agent Messaging",
        ],
    );
}

#[test]
fn session_parts_order_all_skill_combinations() {
    let report = concat!(
        "## Delegated Task Reporting\n\n",
        "When finishing a delegated task or getting blocked, you must explicitly reply ",
        "to the coordinator or peer with a concrete artifact or message. Do not just ",
        "remain idle, waiting, or set working to false."
    );
    let cli = concat!(
        "## CLI executable\n\n",
        "Your AgentsCommander session credentials are available as environment variables:"
    );
    for nl in ["\n", "\r\n"] {
        let report = report.replace('\n', nl);
        let cli = cli.replace('\n', nl);
        for mask in 0..8 {
            let project = mask & 1 != 0;
            let team = mask & 2 != 0;
            let agent = mask & 4 != 0;
            let skills = if agent { "Agent" } else { "" };
            let raw = format!("Title{nl}## GOLDEN RULE{report}{nl}{nl}{skills}{nl}{nl}{cli}");
            let mut parts = SessionParts::current(&raw, skills);
            parts.roles = "Role".into();
            let grant = if project { "\n\nGRANT" } else { "" };
            let mut shared = String::new();
            if project {
                parts.add_index(
                    &format!("ProGRANTject{nl}Body"),
                    std::iter::once(3..8).collect(),
                );
                shared.push_str(&format!("Project{nl}Body"));
            }
            if team {
                parts.add_index("\n\nTeam", vec![]);
                shared.push_str(if project { "\n\nTeam" } else { "Team" });
            }
            let mut want =
                format!("Title{nl}\n## GOLDEN RULE{grant}\n\n{cli}\n\n{report}\n\nRole\n\nCoord");
            if !shared.is_empty() {
                want.push_str(&format!("\n\n{shared}"));
            }
            if agent {
                let pad = if nl == "\r\n" { "\n\n" } else { "" };
                want.push_str(&format!("{pad}{nl}{nl}Agent{nl}{nl}"));
            }
            assert_eq!(parts.join(false, false, "", "", "Coord"), want);
        }
    }
}
