use super::*;

#[test]
fn default_instructions_filename_maps_by_detected_kind() {
    assert_eq!(
        default_instructions_filename_for_command("claude"),
        "CLAUDE.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("claude-mb --effort max"),
        "CLAUDE.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("cmd.exe /c claude"),
        "CLAUDE.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("agy -m gpt-5"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("codex"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("pi --model claude-sonnet"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("pi --model codex-model"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("pi --provider gemini"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("cmd /C pi --model claude-sonnet"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("opencode"),
        "AGENTS.md"
    );
    assert_eq!(
        default_instructions_filename_for_command("my-custom-agent"),
        "AGENTS.md"
    );
    // Unparseable (unclosed quote) and empty both fall back to AGENTS.md.
    assert_eq!(
        default_instructions_filename_for_command("codex \"unterminated"),
        "AGENTS.md"
    );
    assert_eq!(default_instructions_filename_for_command(""), "AGENTS.md");
}

/// Direct/absolute Muse maps to AGENTS.md through the same detector
/// the launch path uses; a Codex-looking value does not change the target.
#[test]
fn muse_default_instructions_filename_is_agents_md() {
    for command in [
        "muse",
        "/opt/muse/bin/muse",
        "muse --workspace /tmp/codex resume --last",
        "muse --model claude-sonnet",
    ] {
        assert_eq!(
            default_instructions_filename_for_command(command),
            "AGENTS.md",
            "command={command:?}"
        );
        let normalized = normalize_legacy_agent_command(command).unwrap();
        assert_eq!(
            crate::session::profile::CodingAgentKind::detect(
                &normalized.shell,
                &normalized.shell_args
            ),
            Some(crate::session::profile::CodingAgentKind::Muse),
            "command={command:?}"
        );
    }
    let muse = agent("muse", "muse");
    assert_eq!(resolve_instructions_filename(&muse), "AGENTS.md");
    assert_eq!(
        resolve_target_filename(
            Some("muse"),
            &AppSettings {
                agents: vec![muse],
                ..AppSettings::default()
            },
            None,
        )
        .as_deref(),
        Some("AGENTS.md")
    );
}

/// An explicit, safe filename wins over the Muse default.
#[test]
fn muse_explicit_instructions_filename_wins() {
    let mut muse = agent("muse", "/opt/muse/bin/muse");
    muse.instructions_filename = Some("  Squad.md  ".to_string());
    assert_eq!(resolve_instructions_filename(&muse), "Squad.md");
    let settings = AppSettings {
        agents: vec![muse.clone()],
        ..AppSettings::default()
    };
    assert_eq!(
        resolve_target_filename(Some("muse"), &settings, None).as_deref(),
        Some("Squad.md")
    );
    assert_eq!(
        managed_instructions_filenames(&settings),
        vec!["Squad.md".to_string()]
    );
    // Unsafe or blank explicit values fall back to the Muse default.
    muse.instructions_filename = Some("../escape.md".to_string());
    assert_eq!(resolve_instructions_filename(&muse), "AGENTS.md");
    muse.instructions_filename = Some("   ".to_string());
    assert_eq!(resolve_instructions_filename(&muse), "AGENTS.md");
}

#[test]
fn resolve_instructions_filename_prefers_valid_explicit() {
    let mut a = agent("x", "codex");
    // No explicit value -> command-derived default.
    assert_eq!(resolve_instructions_filename(&a), "AGENTS.md");
    // Valid explicit value wins.
    a.instructions_filename = Some("Squad.md".to_string());
    assert_eq!(resolve_instructions_filename(&a), "Squad.md");
    // Surrounding whitespace is trimmed.
    a.instructions_filename = Some("  Squad.md  ".to_string());
    assert_eq!(resolve_instructions_filename(&a), "Squad.md");
    // Whitespace-only -> command default.
    a.instructions_filename = Some("   ".to_string());
    assert_eq!(resolve_instructions_filename(&a), "AGENTS.md");
    // Unsafe value (path escape) silently falls back to the default; it never
    // reaches the writer.
    a.instructions_filename = Some("../escape.md".to_string());
    assert_eq!(resolve_instructions_filename(&a), "AGENTS.md");
    // Claude command default is CLAUDE.md when no explicit value is set.
    let claude = agent("c", "claude");
    assert_eq!(resolve_instructions_filename(&claude), "CLAUDE.md");
}

#[test]
fn managed_instructions_filenames_dedupes_across_agents() {
    let settings = AppSettings {
        agents: vec![
            agent("claude", "claude"),     // CLAUDE.md
            agent("codex", "codex"),       // AGENTS.md
            agent("agy", "agy"),           // AGENTS.md
            agent("opencode", "opencode"), // AGENTS.md (dup of codex)
        ],
        ..AppSettings::default()
    };
    let mut got = managed_instructions_filenames(&settings);
    got.sort();
    assert_eq!(got, vec!["AGENTS.md".to_string(), "CLAUDE.md".to_string()]);
}

#[test]
fn resolve_target_filename_covers_all_four_branches() {
    use crate::config::session_context::ManagedContextTarget;
    let mut configured = agent("opencode", "opencode");
    configured.instructions_filename = Some("Team.md".to_string());
    let settings = AppSettings {
        agents: vec![configured, agent("codex", "codex")],
        ..AppSettings::default()
    };

    // 1. configured agent with explicit valid filename wins.
    assert_eq!(
        resolve_target_filename(Some("opencode"), &settings, None).as_deref(),
        Some("Team.md")
    );
    // 2. configured agent without explicit -> command default (overrides detection).
    assert_eq!(
        resolve_target_filename(Some("codex"), &settings, Some(ManagedContextTarget::Claude))
            .as_deref(),
        Some("AGENTS.md")
    );
    // 3. unknown id -> detection fallback.
    assert_eq!(
        resolve_target_filename(
            Some("ghost"),
            &settings,
            Some(ManagedContextTarget::Antigravity)
        )
        .as_deref(),
        Some("AGENTS.md")
    );
    // 3b. no id -> detection fallback.
    assert_eq!(
        resolve_target_filename(None, &settings, Some(ManagedContextTarget::Codex)).as_deref(),
        Some("AGENTS.md")
    );
    // 4. neither configured agent nor detection -> None.
    assert_eq!(resolve_target_filename(None, &settings, None), None);
    assert_eq!(
        resolve_target_filename(Some("ghost"), &settings, None),
        None
    );
}

#[test]
fn is_safe_instructions_filename_accepts_bare_md_names() {
    for ok in [
        "AGENTS.md",
        "CLAUDE.md",
        "GEMINI.md",
        "MyTeam.md",
        "AGENTS.MD",
        "a.md",
        "my-notes.md",
        // COM0/LPT0 are NOT reserved devices.
        "COM0.md",
        "LPT0.md",
    ] {
        assert!(is_safe_instructions_filename(ok), "should accept {ok:?}");
    }
}

#[test]
fn is_safe_instructions_filename_rejects_unsafe_names() {
    let bad = [
        "",               // empty
        "   ",            // whitespace only
        ".md",            // empty stem
        "AGENTS.txt",     // wrong extension
        "AGENTS",         // no extension
        "a/b.md",         // forward separator
        "a\\b.md",        // backslash separator
        "..\\x.md",       // traversal + separator
        "../x.md",        // traversal
        "a..md",          // contains ..
        "C:x.md",         // drive prefix (colon)
        "AGENTS.md:evil", // NTFS Alternate Data Stream (colon)
        "AGENTS.md ",     // trailing space
        "AGENTS.md.",     // trailing dot
        "AGENTS .md",     // space immediately before extension
        "a\nb.md",        // control char
        "CON.md",         // reserved device
        "con.md",         // reserved device (case-insensitive)
        "PRN.md",
        "aux.md",
        "NUL.md",
        "nul.md",
        "COM1.md",
        "com9.md",
        "LPT1.md",
        "lpt9.md",
        "CON.foo.md",         // device name resolved by the segment before the first dot
        "nul.x.md",           // device name (case-insensitive) with extra dot segment
        "last_ac_context.md", // G9 internal sentinel
        "LAST_AC_CONTEXT.md", // G9 (case-insensitive)
    ];
    for name in bad {
        assert!(
            !is_safe_instructions_filename(name),
            "should reject {name:?}"
        );
    }
    // Length cap (> 128 chars).
    let long = format!("{}.md", "a".repeat(130));
    assert!(
        !is_safe_instructions_filename(&long),
        "should reject an over-long name"
    );
}

fn size_limit(
    agent: AgentConfig,
    launched: Option<crate::session::profile::CodingAgentKind>,
) -> Option<InstructionsSizeLimit> {
    let id = agent.id.clone();
    let settings = AppSettings {
        agents: vec![agent],
        ..AppSettings::default()
    };
    resolve_instructions_size_limit(Some(&id), &settings, launched)
}

fn agent_with_max_bytes(command: &str, max_bytes: Option<u32>) -> AgentConfig {
    let mut configured = agent("configured", command);
    configured.instructions_max_bytes = max_bytes;
    configured
}

/// An `agy` agent saved before the field existed gets the verified limit, and only a
/// file larger than it warns.
#[test]
fn registered_agy_without_the_field_warns_only_above_24000_bytes() {
    let stored: AgentConfig = serde_json::from_value(serde_json::json!({
        "id": "agy",
        "label": "My Antigravity",
        "command": "agy",
        "color": "#000000",
    }))
    .expect("agent stored without instructionsMaxBytes");
    let limit = size_limit(stored, None).expect("agy has a verified limit");
    assert_eq!(limit.max_bytes, 24_000);
    assert_eq!(limit.exceeded_message("AGENTS.md", 24_000), None);
    assert_eq!(
        limit.exceeded_message("AGENTS.md", 24_001).as_deref(),
        Some(concat!(
            "AGENTS.md for My Antigravity is 24001 bytes, 1 over its 24000-byte limit. ",
            "The agent may not read the rest. Shorten its instructions, ",
            "or change the limit in Settings > Coding Agents."
        ))
    );
}

/// The configured executable decides first: detection over the whole command reads
/// `agy --model claude-x` as Claude. A wrapper falls back to the launched kind.
#[test]
fn instructions_size_limit_kind_comes_from_the_executable_then_the_launch() {
    use crate::session::profile::CodingAgentKind;
    let by_path = agent("agy", "/usr/bin/agy --model claude-x");
    let limit = size_limit(by_path, Some(CodingAgentKind::Claude));
    assert_eq!(limit.map(|limit| limit.max_bytes), Some(24_000));
    let wrapped = agent("agy", "cmd /c agy");
    let limit = size_limit(wrapped, Some(CodingAgentKind::Antigravity));
    assert_eq!(limit.map(|limit| limit.max_bytes), Some(24_000));
}

#[test]
fn instructions_size_limit_prefers_a_positive_agent_value() {
    let max_bytes = |command: &str, own: Option<u32>| {
        size_limit(agent_with_max_bytes(command, own), None).map(|limit| limit.max_bytes)
    };
    assert_eq!(max_bytes("agy", Some(30_000)), Some(30_000));
    assert_eq!(max_bytes("agy", Some(0)), Some(24_000));
    assert_eq!(max_bytes("agy", None), Some(24_000));
    for command in ["claude", "codex", "pi", "opencode", "my-custom-agent"] {
        assert_eq!(max_bytes(command, None), None, "command={command:?}");
    }
    assert_eq!(max_bytes("claude", Some(5_000)), Some(5_000));
}

#[test]
fn instructions_size_limit_without_a_registered_agent_uses_the_launched_kind() {
    use crate::session::profile::CodingAgentKind;
    let launched = Some(CodingAgentKind::Antigravity);
    assert_eq!(
        resolve_instructions_size_limit(None, &AppSettings::default(), launched),
        Some(InstructionsSizeLimit {
            agent_label: "agy".to_string(),
            max_bytes: 24_000,
            antigravity: true,
            splits: true,
        })
    );
}

#[test]
fn only_antigravity_splits_its_context() {
    let split_bytes = |command: &str, own: Option<u32>| {
        size_limit(agent_with_max_bytes(command, own), None).and_then(|limit| limit.split_bytes())
    };
    for command in ["agy", "/usr/bin/agy --model claude-x"] {
        assert_eq!(split_bytes(command, None), Some(24_000), "{command}");
        assert_eq!(
            split_bytes(command, Some(30_000)),
            Some(30_000),
            "{command}"
        );
    }
    for command in ["codex", "claude"] {
        assert_eq!(split_bytes(command, Some(30_000)), None, "{command}");
    }
}

/// An active seed into `.agents` may replace the folder that holds the parts.
#[test]
fn antigravity_keeps_one_file_when_a_seed_owns_the_agents_folder() {
    let split_bytes = |enabled: bool, dest: &str| {
        let mut seeded = agent("agy", "agy");
        seeded.config_seed = Some(ConfigSeedConfig {
            enabled,
            dest: dest.to_string(),
        });
        size_limit(seeded, None)
            .expect("agy has a verified limit")
            .split_bytes()
    };
    assert_eq!(split_bytes(true, ".agents"), None);
    assert_eq!(split_bytes(false, ".agents"), Some(24_000));
    assert_eq!(split_bytes(true, ".gemini"), Some(24_000));
}

#[test]
fn launch_notice_joins_everything_the_user_must_know() {
    let agy = size_limit(agent("Agy", "agy"), None).expect("agy has a verified limit");
    let label = agy.agent_label.clone();
    let notice = |files: &[(&str, u64)]| agy.launch_notice(files, None, false);
    let part_2 = ".agents/rules/agentscommander-part-02.md";
    let part_3 = ".agents/rules/agentscommander-part-03.md";

    assert_eq!(notice(&[("AGENTS.md", 24_000), (part_2, 24_000)]), None);
    let full = [("AGENTS.md", 24_000), (part_2, 24_000), (part_3, 6_000)];
    assert_eq!(notice(&full), None);
    let over = [("AGENTS.md", 24_000), (part_2, 24_000), (part_3, 6_001)];
    let budget = format!(
        "The generated instructions for {label} add up to 54001 bytes. Antigravity gives all \
         always-on and global rules one shared budget of 20000 tokens and shows the largest \
         files only as paths when it is exceeded. Shorten its instructions."
    );
    assert_eq!(notice(&over), Some(budget));

    let one_file = [("AGENTS.md", 24_001)];
    let exceeded = agy.exceeded_message("AGENTS.md", 24_001).unwrap();
    assert_eq!(
        agy.launch_notice(&one_file, Some("it is a single line"), false),
        Some(format!(
            "{exceeded} AgentsCommander could not split it: it is a single line."
        ))
    );

    let includes = "Its instructions contain `@[label](path)` includes. Antigravity expands \
        them after AgentsCommander measures the files, and looks for relative paths from the \
        folder of each file, so some content may be cut or missing.";
    assert_eq!(
        agy.launch_notice(&[("AGENTS.md", 100)], None, true),
        Some(includes.to_string())
    );

    let claude = size_limit(agent_with_max_bytes("claude", Some(30_000)), None).unwrap();
    assert_eq!(claude.launch_notice(&over, None, true), None);
}

// Auto-create OPENCODE_CONFIG_DIR before spawn.
