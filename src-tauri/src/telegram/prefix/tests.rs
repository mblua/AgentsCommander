use super::*;
use std::path::Path;

fn make_input<'a>(
    name: &'a str,
    working_directory: &'a str,
    is_root_agent: bool,
    context_percent: Option<u8>,
) -> OutboundPrefixInput<'a> {
    OutboundPrefixInput {
        name,
        working_directory,
        is_root_agent,
        context_percent,
    }
}

#[test]
fn root_agent_takes_highest_precedence_and_formats_ctx() {
    let cfg = Path::new("/home/user/.agentscommander");
    let temp_cwd = cfg.join("temp-room-tr01");
    let temp_cwd_str = temp_cwd.to_string_lossy();

    let with_pct = make_input("ignored", &temp_cwd_str, true, Some(42));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&with_pct, Some(cfg)),
        "Root Agent - CTX 42%: "
    );

    let without_pct = make_input(
        "ignored",
        "/repos/AgentsCommander_iac/.ac/room-28-team/__agent_a",
        true,
        None,
    );
    assert_eq!(
        format_outbound_prefix_with_config_dir(&without_pct, Some(cfg)),
        "Root Agent - CTX --%: "
    );

    let zero_and_full = make_input("", "", true, Some(0));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&zero_and_full, None),
        "Root Agent - CTX 0%: "
    );
    let hundred = make_input("", "", true, Some(100));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&hundred, None),
        "Root Agent - CTX 100%: "
    );
}

#[test]
fn temp_room_under_config_dir_uses_short_tr_id() {
    let cfg = std::env::temp_dir().join("ac-prefix-test-cfg");
    let other = std::env::temp_dir().join("ac-prefix-test-other");

    for (folder, expected, pct) in [
        ("temp-room-tr01", "tr01 - CTX 42%: ", Some(42)),
        ("temp-room-tr12", "tr12 - CTX --%: ", None),
        ("temp-room-tr100", "tr100 - CTX 99%: ", Some(99)),
    ] {
        let cwd = cfg.join(folder).to_string_lossy().into_owned();
        let input = make_input("Custom Name", &cwd, false, pct);
        assert_eq!(
            format_outbound_prefix_with_config_dir(&input, Some(&cfg)),
            expected
        );
    }

    // Outside configured dir: must not match temp room.
    let outside = other.join("temp-room-tr01").to_string_lossy().into_owned();
    let input = make_input("Session 1", &outside, false, Some(15));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&input, Some(&cfg)),
        "Session 1 - CTX 15%: "
    );

    // No config_dir resolved: falls back to session name.
    let in_cfg = cfg.join("temp-room-tr01").to_string_lossy().into_owned();
    let no_cfg = make_input("Session 2", &in_cfg, false, None);
    assert_eq!(
        format_outbound_prefix_with_config_dir(&no_cfg, None),
        "Session 2 - CTX --%: "
    );

    // Non-canonical temp-room names and descendants must not match.
    for invalid in [
        cfg.join("temp-room-tr00"),
        cfg.join("temp-room-tr1"),
        cfg.join("temp-room-tr01-extra"),
        cfg.join("temp-room-tr01").join("sub"),
    ] {
        let cwd = invalid.to_string_lossy().into_owned();
        let input = make_input("Fallback", &cwd, false, Some(7));
        assert_eq!(
            format_outbound_prefix_with_config_dir(&input, Some(&cfg)),
            "Fallback - CTX 7%: ",
            "unexpected temp-room match for {cwd}"
        );
    }
}

#[cfg(windows)]
#[test]
fn temp_room_short_id_strips_windows_verbatim_prefix() {
    let base = Path::new(r"C:\Users\dev\.agentscommander");
    let verbatim_base = Path::new(r"\\?\C:\Users\dev\.agentscommander");
    let cwd = r"C:\Users\dev\.agentscommander\temp-room-tr07";
    let verbatim_cwd = r"\\?\C:\Users\dev\.agentscommander\temp-room-tr07";

    let input_verbatim_cwd = make_input("Shell", verbatim_cwd, false, Some(33));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&input_verbatim_cwd, Some(base)),
        "tr07 - CTX 33%: "
    );

    let input_verbatim_base = make_input("Shell", cwd, false, Some(34));
    assert_eq!(
        format_outbound_prefix_with_config_dir(&input_verbatim_base, Some(verbatim_base)),
        "tr07 - CTX 34%: "
    );
}

#[test]
fn numbered_room_and_legacy_wg_paths_format_project_and_short_room() {
    let cases = [
        (
            "/home/u/0_repos/AgentsCommander_iac/.ac/room-28-ac-dev-team/__agent_coord",
            Some(42),
            "AgentsCommander_iac - room-28 - CTX 42%: ",
        ),
        (
            "/home/u/0_repos/AgentsCommander_iac/.ac/room-28-ac-dev-team",
            None,
            "AgentsCommander_iac - room-28 - CTX --%: ",
        ),
        (
            "/home/u/0_repos/AgentsCommander_iac/.ac/room-28",
            Some(8),
            "AgentsCommander_iac - room-28 - CTX 8%: ",
        ),
        (
            r"D:\0_repos\AgentsCommander_iac\.ac\room-28-team\repo-AgentsCommander\src",
            Some(55),
            "AgentsCommander_iac - room-28 - CTX 55%: ",
        ),
        (
            r"\\?\D:\0_repos\AgentsCommander_iac\.ac\room-28-team\__agent_a",
            Some(61),
            "AgentsCommander_iac - room-28 - CTX 61%: ",
        ),
        (
            "/home/u/AgentsCommander_iac/.ac/wg-5-legacy-team/__agent_dev",
            Some(42),
            "AgentsCommander_iac - wg-5 - CTX 42%: ",
        ),
        (
            r"D:\AgentsCommander_iac\.ac\wg-5",
            None,
            "AgentsCommander_iac - wg-5 - CTX --%: ",
        ),
        (
            "/repos/CaseProj/.AC/room-3-team/sub",
            Some(12),
            "CaseProj - room-3 - CTX 12%: ",
        ),
        (
            "/outer/.ac/room-1-a/inner/.ac/room-9-b/__agent_x",
            Some(77),
            "inner - room-9 - CTX 77%: ",
        ),
    ];

    for (cwd, pct, expected) in cases {
        let input = make_input("Ignored Name", cwd, false, pct);
        assert_eq!(
            format_outbound_prefix_with_config_dir(&input, None),
            expected,
            "cwd={cwd}"
        );
    }
}

#[test]
fn non_numbered_ac_segments_fall_back_to_project_and_session_name() {
    for segment in [
        "room-notes",
        "room-",
        "room-28-",
        "room-28abc",
        "room-28abc-team",
        "wg-notes",
        "wg-",
        "wg-5-",
        "wg-5abc",
        "_agent_dev",
        "plans",
        "project-shared",
    ] {
        let cwd = format!("/repos/AgentsCommander_iac/.ac/{segment}");
        let input = make_input("My Custom", &cwd, false, Some(25));
        assert_eq!(
            format_outbound_prefix_with_config_dir(&input, None),
            "AgentsCommander_iac - My Custom - CTX 25%: ",
            "segment={segment}"
        );
    }

    // Directly inside `.ac` with empty/whitespace session name omits name segment.
    let direct_ac = make_input(" \r\n\t ", "/repos/MyProj/.ac", false, None);
    assert_eq!(
        format_outbound_prefix_with_config_dir(&direct_ac, None),
        "MyProj - CTX --%: "
    );

    // Control characters inside name are replaced by spaces and trimmed.
    let ctrl_name = make_input(
        "  foo\tbar\nbaz\r ",
        "/repos/MyProj/.ac/plans",
        false,
        Some(9),
    );
    assert_eq!(
        format_outbound_prefix_with_config_dir(&ctrl_name, None),
        "MyProj - foo bar baz - CTX 9%: "
    );
}

#[test]
fn sessions_without_valid_ac_project_parent_fall_back_to_name_or_ctx() {
    let invalid_cwds = [
        "/tmp/plain-workspace",
        "/.ac/room-1-team",
        "./.ac/room-1-team",
        "../.ac/room-1-team",
        r"C:\.ac\room-1-team",
        r"\\?\C:\.ac\room-1-team",
        r".\.ac\room-1-team",
        r"..\.ac\room-1-team",
        "/   /.ac/room-1-team",
    ];

    for cwd in invalid_cwds {
        let named = make_input("Shell 1", cwd, false, Some(19));
        assert_eq!(
            format_outbound_prefix_with_config_dir(&named, None),
            "Shell 1 - CTX 19%: ",
            "named cwd={cwd}"
        );

        let unnamed = make_input("\r\n\t  ", cwd, false, None);
        assert_eq!(
            format_outbound_prefix_with_config_dir(&unnamed, None),
            "CTX --%: ",
            "unnamed cwd={cwd}"
        );
    }
}
