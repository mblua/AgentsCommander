use super::*;
use serde_json::json;

#[test]
fn id_hash_activation_cli_custom_and_catalog_flags_print_written_metadata() {
    for catalog_seed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        write_cli_catalog(
            dir.path(),
            concat!(
                r##"[{"key":"sentinel","label":"Seed","description":"d","color":"#111","##,
                r##""command":"seed-command","envs":[{"key":"SEED","value":"old"}],"##,
                r##""isolatedHome":false,"removable":true}]"##,
            ),
        );
        let catalog_settings = settings_for(dir.path());
        let mut args = add_args();
        args.from_catalog = catalog_seed.then(|| "sentinel".into());
        args.id = catalog_seed.then(|| "supplied-stable".into());
        args.label = Some("Final label".into());
        args.command = Some("final-command".into());
        args.env = vec!["MODE=final-value".into()];
        let mut printed = None;
        cmd_add_with_io(
            args,
            false,
            || resolve_catalog_for_cli(&catalog_settings),
            |op, _, _| {
                let input_id = match &op {
                    CodingAgentOp::Add { agent } => agent.id.clone(),
                    _ => unreachable!(),
                };
                let outcome = apply_and_save_direct(AppSettings::default(), &op, |candidate| {
                    assert_eq!(candidate.agents[0].command, "final-command");
                    assert_eq!(
                        candidate.agents[0].envs,
                        parse_env_flags(&["MODE=final-value".into()]).unwrap()
                    );
                    let mut physical = candidate.clone();
                    physical.agents[0].command = "published-command".into();
                    physical.agents[0].id_hash = Some("forged-before-publish".into());
                    save_at(&physical, &path)
                })?;
                assert_eq!(outcome.agent.as_ref().unwrap().id, input_id);
                printed = Some(outcome_json(&outcome));
                Ok(())
            },
        )
        .unwrap();
        let payload = printed.unwrap();
        let reload = crate::config::settings::load_settings_from_path(&path);
        let row = &reload.agents[0];
        assert_eq!(payload["agent"], serde_json::to_value(row).unwrap());
        assert_eq!(row.command, "published-command");
        assert_eq!(
            row.envs,
            parse_env_flags(&["MODE=final-value".into()]).unwrap()
        );
        assert_eq!(
            row.id_hash,
            Some(crate::config::settings::configuration_identity(
                &row.command,
                &row.envs
            ))
        );
        if catalog_seed {
            assert_eq!(row.id, "supplied-stable");
        } else {
            assert!(ops::validate_custom_agent_id(&row.id).is_ok());
        }
        assert!(payload["agent"].get("idHash").is_none());
        let disk: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                dir.path()
                    .join(crate::config::instance_artifacts::AGENTS_INSTANCE_FILE_NAME),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(disk["agents"][0]["id_hash"], payload["agent"]["id_hash"]);
        let expected_debug = serde_json::json!(["published-command", "MODE", "final-value"]);
        assert_eq!(payload["agent"]["id_hash_debug"], expected_debug);
        assert_eq!(disk["agents"][0]["id_hash_debug"], expected_debug);
        let removed_id = row.id.clone();
        let removed = apply_and_save_direct(
            reload,
            &CodingAgentOp::Remove { id: removed_id },
            |candidate| save_at(candidate, &path),
        )
        .unwrap();
        assert_eq!(outcome_json(&removed)["id"], payload["agent"]["id"]);
    }
}

fn save_at(settings: &AppSettings, path: &Path) -> Result<AppSettings, String> {
    crate::config::settings::save_settings_to_path_preserving_project_paths(settings, path)
}

fn add_args() -> AddArgs {
    AddArgs {
        from_catalog: None,
        id: None,
        label: None,
        command: None,
        color: None,
        env: Vec::new(),
        isolated_home: None,
        instructions_filename: None,
        config_seed_dest: None,
        config_seed_enabled: None,
        backend: None,
        container_image: None,
        confirm_timeout: 0,
    }
}

fn update_args(id: &str) -> UpdateArgs {
    UpdateArgs {
        id: id.to_string(),
        label: None,
        command: None,
        color: None,
        env: Vec::new(),
        clear_envs: false,
        isolated_home: None,
        instructions_filename: None,
        clear_instructions_filename: false,
        config_seed_dest: None,
        config_seed_enabled: None,
        clear_config_seed: false,
        backend: None,
        container_image: None,
        clear_container_image: false,
        confirm_timeout: 0,
    }
}

// ---- flag-conflict / early errors (return before touching disk) --------

#[test]
fn add_custom_requires_label_and_command() {
    // No from-catalog, no label/command -> error before minting/dispatch.
    let code = run(
        CodingAgentArgs {
            cmd: CodingAgentCmd::Add(add_args()),
        },
        false,
    );
    assert_eq!(code, 1);
}

#[test]
fn add_rejects_bad_color_flag() {
    let mut a = add_args();
    a.label = Some("L".into());
    a.command = Some("claude".into());
    a.color = Some("#fff".into());
    assert!(cmd_add(a, false).is_err());
}

#[test]
fn update_clear_envs_conflicts_with_env() {
    let mut a = update_args("x");
    a.clear_envs = true;
    a.env = vec!["FOO=bar".into()];
    assert!(cmd_update(a, false).is_err());
}

#[test]
fn update_clear_instructions_conflicts() {
    let mut a = update_args("x");
    a.clear_instructions_filename = true;
    a.instructions_filename = Some("AGENTS.md".into());
    assert!(cmd_update(a, false).is_err());
}

#[test]
fn update_clear_seed_conflicts() {
    let mut a = update_args("x");
    a.clear_config_seed = true;
    a.config_seed_dest = Some(".claude".into());
    assert!(cmd_update(a, false).is_err());
}

#[test]
fn update_clear_container_image_conflicts() {
    let mut a = update_args("x");
    a.clear_container_image = true;
    a.container_image = Some("image:tag".into());
    assert!(cmd_update(a, false).is_err());
}

#[test]
fn backend_flags_apply_container_semantics() {
    let mut agent = blank_agent();
    apply_backend_flags(
        &mut agent,
        None,
        Some(" agentscommander/ac-claude:latest ".into()),
    )
    .unwrap();
    assert_eq!(agent.backend.kind, SessionBackendKind::ContainerTransport);
    assert_eq!(
        agent.backend.image.as_deref(),
        Some("agentscommander/ac-claude:latest")
    );

    let mut local = blank_agent();
    assert!(apply_backend_flags(
        &mut local,
        Some(CliBackendKind::Local),
        Some("image:tag".into())
    )
    .is_err());

    let mut bad = blank_agent();
    assert!(apply_backend_flags(&mut bad, None, Some("--privileged".into())).is_err());
    assert!(apply_backend_flags(&mut bad, None, Some("   ".into())).is_err());
}

#[test]
fn backend_patch_fields_follow_update_semantics() {
    let (kind, image, clear) =
        backend_patch_fields(None, Some(" image:tag ".into()), false).unwrap();
    assert_eq!(kind, Some(SessionBackendKind::ContainerTransport));
    assert_eq!(image.as_deref(), Some("image:tag"));
    assert!(!clear);

    let (kind, image, clear) =
        backend_patch_fields(Some(CliBackendKind::Local), None, false).unwrap();
    assert_eq!(kind, Some(SessionBackendKind::LocalProcess));
    assert!(image.is_none());
    assert!(clear);

    assert!(
        backend_patch_fields(Some(CliBackendKind::Local), Some("image:tag".into()), false).is_err()
    );
    assert!(backend_patch_fields(None, Some("image:tag".into()), true).is_err());
    assert!(backend_patch_fields(None, Some("--volume=/:/host".into()), false).is_err());
}

#[test]
fn env_parse_first_equals_and_missing() {
    let envs = parse_env_flags(&["FOO=a=b".to_string()]).unwrap();
    assert_eq!(envs[0].key, "FOO");
    assert_eq!(envs[0].value, "a=b");
    assert!(parse_env_flags(&["NOEQUALS".to_string()]).is_err());
}

// ---- branch seam: daemon path writes a request and NEVER saves ---------

#[test]
fn daemon_path_queues_request_and_never_saves() {
    let dir = tempfile::tempdir().unwrap();
    let op = CodingAgentOp::Remove {
        id: "whatever".into(),
    };
    // confirm_timeout 0 -> one non-blocking result check, then cancel.
    let res = dispatch_via_daemon(dir.path(), op, 0);
    assert!(res.is_err(), "no poller -> timeout/cancel");
    // A request was written under coding-agent-requests/ (then cancelled),
    // and settings.json was NEVER written by the daemon path.
    assert!(dir.path().join(ops::CODING_AGENT_REQUESTS_DIR).is_dir());
    assert!(!dir.path().join("settings.json").exists());
}

// ---- P4: persisted-only catalog resolution -----------------------

fn write_cli_catalog(project: &Path, agents_json: &str) {
    let dir = project.join(".ac").join("coding-agents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("agents.10.default.json"),
        format!("{{\"schemaVersion\":1,\"agents\":{agents_json}}}"),
    )
    .unwrap();
}

fn settings_for(project: &Path) -> AppSettings {
    AppSettings {
        project_paths: vec![project.to_string_lossy().to_string()],
        ..AppSettings::default()
    }
}

#[test]
fn resolve_catalog_for_cli_serves_persisted_entries() {
    let dir = tempfile::tempdir().unwrap();
    write_cli_catalog(
        dir.path(),
        concat!(
            r##"[{"key":"sentinel","label":"Sentinel","description":"d","color":"#111","##,
            r##""command":"sentinel","envs":[],"isolatedHome":false,"removable":true,"##,
            r##""updateCommands":["sentinel update"]}]"##,
        ),
    );
    let catalog = resolve_catalog_for_cli(&settings_for(dir.path())).expect("persisted catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].key, "sentinel");
    assert_eq!(
        catalog[0].update_commands,
        vec!["sentinel update".to_string()]
    );
}

#[test]
fn resolve_catalog_for_cli_unavailable_is_an_error_with_code_path_and_reason() {
    let dir = tempfile::tempdir().unwrap();
    let error = resolve_catalog_for_cli(&settings_for(dir.path())).expect_err("absent catalog");
    assert!(error.contains("baseUnavailable"), "{error}");
    assert!(error.contains("agents.10.default.json"), "{error}");
    assert!(error.contains("no persisted catalog"), "{error}");
}

#[test]
fn resolve_catalog_for_cli_never_invents_update_commands() {
    let dir = tempfile::tempdir().unwrap();
    write_cli_catalog(
        dir.path(),
        concat!(
            r##"[{"key":"legacy","label":"Legacy","description":"d","color":"#111","##,
            r##""command":"legacy","envs":[],"isolatedHome":false,"removable":true}]"##,
        ),
    );
    let catalog = resolve_catalog_for_cli(&settings_for(dir.path())).expect("persisted catalog");
    assert!(catalog[0].update_commands.is_empty());
}

// ---- help text ---------------------------------------------------------

#[test]
fn help_text_documents_coding_agent() {
    use clap::CommandFactory;
    let help = crate::cli::Cli::command().render_help().to_string();
    assert!(help.contains("coding-agent"), "help missing verb: {help}");
}

/// E37: `list` and `show` report an unreadable agents
/// layer, naming the path, instead of an empty list or an unknown id.
#[test]
fn an_unreadable_layer_is_not_an_empty_list() {
    let path = std::path::Path::new("C:/cfg/agents.30.instance.no-git.json");
    let mut settings = AppSettings {
        agents_layer: crate::config::settings::AgentsLayerState::Unreadable {
            path: path.to_path_buf(),
            reason: "test".to_string(),
        },
        ..Default::default()
    };
    settings.agents.clear();
    let refused = refuse_unreadable_agents_layer(&settings).unwrap_err();
    assert_eq!(
        refused,
        crate::config::settings::agents_unreadable_cli_error(path)
    );
    assert!(refused.contains(&path.display().to_string()));

    settings.agents_layer = crate::config::settings::AgentsLayerState::Readable;
    assert!(refuse_unreadable_agents_layer(&settings).is_ok());
    assert_eq!(
        ops::unknown_agent_id_error("alpha", &settings.agents),
        "agent id 'alpha' not found. Available ids: (none)"
    );
}

#[test]
fn p02_direct_and_queued_updates_share_canonical_serializer_and_effect() {
    let settings = AppSettings {
        agents: vec![serde_json::from_value(
            json!({"id":"own","label":"Own","color":"#123456","command":"tool --before"}),
        )
        .unwrap()],
        ..AppSettings::default()
    };
    let op: CodingAgentOp = serde_json::from_value(
        json!({"kind":"update","id":"own","patch":{"command":"tool --after"}}),
    )
    .unwrap();
    let request = CodingAgentRequest {
        request_id: "p02".into(),
        created_at_ms: 1,
        op: op.clone(),
    };
    let wire = serde_json::to_value(&request).unwrap();
    assert_eq!(wire["op"]["patch"]["baseCommand"], "tool --after");
    assert!(wire["op"]["patch"].get("command").is_none());
    let queued: CodingAgentRequest = serde_json::from_value(wire).unwrap();
    let direct =
        apply_and_save_direct(settings.clone(), &op, |settings| Ok(settings.clone())).unwrap();
    let queued =
        apply_and_save_direct(settings, &queued.op, |settings| Ok(settings.clone())).unwrap();
    assert_eq!(direct.agent.as_ref().unwrap().command, "tool --after");
    assert_eq!(
        serde_json::to_value(direct.agent).unwrap(),
        serde_json::to_value(queued.agent).unwrap()
    );
}

// ---- #5288: no new shared configuration identity -------------------------

fn identity_seed(dir: &Path) -> (std::path::PathBuf, AppSettings) {
    let path = dir.join("settings.json");
    let settings = AppSettings {
        agents: vec![serde_json::from_value(
            json!({"id":"alpha","label":"Incumbent","color":"#123456","command":"claude"}),
        )
        .unwrap()],
        ..AppSettings::default()
    };
    save_at(&settings, &path).unwrap();
    let loaded = crate::config::settings::load_settings_from_path(&path);
    (path, loaded)
}

fn identity_add(id: &str, command: &str, env: &[&str]) -> CodingAgentOp {
    let mut agent: crate::config::settings::AgentConfig =
        serde_json::from_value(json!({"id":id,"label":id,"color":"#654321","command":command}))
            .unwrap();
    let env: Vec<String> = env.iter().map(ToString::to_string).collect();
    agent.envs = parse_env_flags(&env).unwrap();
    CodingAgentOp::Add { agent }
}

const SHARED_IDENTITY_TEXT: &str = "DuplicateConfigurationIdentity: Coding Agent 'Incumbent' has \
    the same command and envs (ignoring order, case and spaces), so both would share the same \
    profiles. Change the command or the envs.";

#[test]
fn cli_add_refuses_existing_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (path, settings) = identity_seed(dir.path());
    let before = std::fs::read(&path).unwrap();
    let op = identity_add("beta", "claude", &[]);
    let error = apply_and_save_direct(settings, &op, |s| save_at(s, &path)).unwrap_err();
    assert!(error.contains(SHARED_IDENTITY_TEXT), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn cli_update_refuses_existing_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (path, settings) = identity_seed(dir.path());
    let op = identity_add("beta", "codex", &[]);
    let settings = apply_and_save_direct(settings, &op, |s| save_at(s, &path)).unwrap();
    assert_eq!(settings.agent.unwrap().id, "beta");
    let settings = crate::config::settings::load_settings_from_path(&path);
    let before = std::fs::read(&path).unwrap();
    let op: CodingAgentOp =
        serde_json::from_value(json!({"kind":"update","id":"beta","patch":{"command":"claude"}}))
            .unwrap();
    let error = apply_and_save_direct(settings, &op, |s| save_at(s, &path)).unwrap_err();
    assert!(error.contains(SHARED_IDENTITY_TEXT), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn cli_add_same_command_other_envs_ok() {
    let dir = tempfile::tempdir().unwrap();
    let (path, settings) = identity_seed(dir.path());
    let op = identity_add("beta", "claude", &["RTK_DB_PATH=x"]);
    apply_and_save_direct(settings, &op, |s| save_at(s, &path)).unwrap();
    let reload = crate::config::settings::load_settings_from_path(&path);
    assert_eq!(reload.agents.len(), 2);
    assert_ne!(reload.agents[0].id_hash, reload.agents[1].id_hash);
}

// ---- #5794 P02: `coding-agent profile` ------------------------------------

#[derive(clap::Parser)]
struct ProfileTestCli {
    #[command(subcommand)]
    cmd: CodingAgentCmd,
}

fn parse_profile(argv: &[&str]) -> ProfileCmd {
    use clap::Parser;
    let full = ["coding-agent", "profile"]
        .into_iter()
        .chain(argv.iter().copied());
    match ProfileTestCli::try_parse_from(full).unwrap().cmd {
        CodingAgentCmd::Profile(a) => a.cmd,
        _ => unreachable!(),
    }
}

type Dispatched = Option<(CodingAgentOp, bool, u64)>;

/// Run a mutating profile handler with a capturing dispatch instead of `dispatch_mutation`.
fn run_profile(argv: &[&str], gui_running: bool) -> (Result<(), String>, Dispatched) {
    let mut seen = None;
    let dispatch = |op: CodingAgentOp, gui: bool, timeout: u64| {
        seen = Some((op, gui, timeout));
        Ok(())
    };
    let result = match parse_profile(argv) {
        ProfileCmd::Add(a) => cmd_profile_edit_with(a, true, gui_running, dispatch),
        ProfileCmd::Update(a) => cmd_profile_edit_with(a, false, gui_running, dispatch),
        ProfileCmd::Clear(a) => cmd_profile_clear_with(a, gui_running, dispatch),
        ProfileCmd::Remove(a) => cmd_profile_remove_with(a, gui_running, dispatch),
        ProfileCmd::List(_) => unreachable!(),
    };
    (result, seen)
}

fn dispatched_patch(seen: Dispatched, add: bool) -> ProfilePatch {
    match seen.unwrap().0 {
        CodingAgentOp::ProfileAdd {
            agent_id,
            letter,
            patch,
        } if add => {
            assert_eq!((agent_id.as_str(), letter.as_str()), ("a1", "B"));
            patch
        }
        CodingAgentOp::ProfileUpdate {
            agent_id,
            letter,
            patch,
        } if !add => {
            assert_eq!((agent_id.as_str(), letter.as_str()), ("a1", "B"));
            patch
        }
        other => panic!("unexpected op {other:?}"),
    }
}

#[test]
fn profile_add_builds_op() {
    let (result, seen) = run_profile(
        &[
            "add",
            "--id",
            "a1",
            "--letter",
            "b",
            "--args",
            "--model x --effort high",
            "--env",
            "K=v",
            "--notes",
            "n",
            "--label",
            "Fast",
        ],
        false,
    );
    result.unwrap();
    let expected = ProfilePatch {
        additional_arguments: Some("--model x --effort high".into()),
        env: Some(BTreeMap::from([("K".to_string(), "v".to_string())])),
        notes: Some("n".into()),
        enabled: None,
        label: Some("Fast".into()),
    };
    assert_eq!(dispatched_patch(seen, true), expected);
}

#[test]
fn profile_update_enable_flag() {
    let argv = [
        "update",
        "--id",
        "a1",
        "--letter",
        "B",
        "--enabled",
        "false",
    ];
    let (result, seen) = run_profile(&argv, false);
    result.unwrap();
    let expected = ProfilePatch {
        enabled: Some(false),
        ..ProfilePatch::default()
    };
    assert_eq!(dispatched_patch(seen, false), expected);
}

#[test]
fn profile_update_clear_env() {
    let (result, seen) = run_profile(
        &["update", "--id", "a1", "--letter", "B", "--clear-env"],
        false,
    );
    result.unwrap();
    let expected = ProfilePatch {
        env: Some(BTreeMap::new()),
        ..ProfilePatch::default()
    };
    assert_eq!(dispatched_patch(seen, false), expected);

    let argv = [
        "update",
        "--id",
        "a1",
        "--letter",
        "B",
        "--clear-env",
        "--env",
        "K=v",
    ];
    let (result, seen) = run_profile(&argv, false);
    assert_eq!(result.unwrap_err(), "--clear-env conflicts with --env");
    assert!(seen.is_none());
}

#[test]
fn profile_update_without_changes_is_error() {
    let (result, seen) = run_profile(&["update", "--id", "a1", "--letter", "B"], false);
    assert_eq!(
        result.unwrap_err(),
        "profile update needs at least one change"
    );
    assert!(seen.is_none());
}

#[test]
fn profile_add_clear_env_is_error() {
    let (result, seen) = run_profile(
        &["add", "--id", "a1", "--letter", "B", "--clear-env"],
        false,
    );
    assert_eq!(result.unwrap_err(), "--clear-env is only valid for update");
    assert!(seen.is_none());
}

#[test]
fn profile_bad_letter_is_error() {
    let expected = profile_letter("AB").unwrap_err();
    for argv in [
        &["add", "--id", "a1", "--letter", "AB"][..],
        &["update", "--id", "a1", "--letter", "AB", "--notes", "n"][..],
        &["clear", "--id", "a1", "--letter", "AB"][..],
        &["remove", "--letter", "AB"][..],
    ] {
        let (result, seen) = run_profile(argv, false);
        assert_eq!(result.unwrap_err(), expected);
        assert!(seen.is_none());
    }
}

#[test]
fn profile_env_duplicate_key_is_error() {
    let argv = [
        "add", "--id", "a1", "--letter", "B", "--env", "K=1", "--env", "K=2",
    ];
    let (result, seen) = run_profile(&argv, false);
    assert_eq!(result.unwrap_err(), "--env key 'K' given more than once");
    assert!(seen.is_none());
}

#[test]
fn profile_env_without_equals_is_error() {
    let argv = ["update", "--id", "a1", "--letter", "B", "--env", "NOEQUALS"];
    let (result, seen) = run_profile(&argv, false);
    assert_eq!(result.unwrap_err(), "--env 'NOEQUALS' must be KEY=VALUE");
    assert!(seen.is_none());
}

#[test]
fn profile_clear_and_remove_build_ops() {
    let argv = [
        "clear",
        "--id",
        "a1",
        "--letter",
        "c",
        "--confirm-timeout",
        "7",
    ];
    let (result, seen) = run_profile(&argv, false);
    result.unwrap();
    let (op, _, timeout) = seen.unwrap();
    assert_eq!(timeout, 7);
    assert!(
        matches!(&op, CodingAgentOp::ProfileClear { agent_id, letter }
            if agent_id == "a1" && letter == "C"),
        "{op:?}"
    );

    let (result, seen) = run_profile(&["remove", "--letter", "d"], false);
    result.unwrap();
    let (op, _, timeout) = seen.unwrap();
    assert_eq!(timeout, DEFAULT_CONFIRM_TIMEOUT_SECS);
    assert!(
        matches!(&op, CodingAgentOp::ProfileRemove { letter } if letter == "D"),
        "{op:?}"
    );
}

#[test]
fn profile_routing_uses_gui_flag() {
    for gui_running in [false, true] {
        for argv in [
            &["add", "--id", "a1", "--letter", "B"][..],
            &["update", "--id", "a1", "--letter", "B", "--enabled", "true"][..],
            &["clear", "--id", "a1", "--letter", "B"][..],
            &["remove", "--letter", "B"][..],
        ] {
            let (result, seen) = run_profile(argv, gui_running);
            result.unwrap();
            assert_eq!(seen.unwrap().1, gui_running, "{argv:?}");
        }
    }
}

fn profile_fixture() -> AppSettings {
    AppSettings {
        agents: vec![
            serde_json::from_value(
                json!({"id":"a1","label":"A1","color":"#123456","command":"claude"}),
            )
            .unwrap(),
            serde_json::from_value(
                json!({"id":"a2","label":"A2","color":"#654321","command":"codex"}),
            )
            .unwrap(),
        ],
        ..AppSettings::default()
    }
}

#[test]
fn profile_direct_path_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    save_at(&profile_fixture(), &path).unwrap();
    let settings = crate::config::settings::load_settings_from_path(&path);
    let others = |s: &AppSettings| {
        let p = &s.coding_agent_profiles;
        (
            p.profiles_by_agent.get("a2").cloned(),
            p.profile_labels_by_agent.get("a2").cloned(),
        )
    };
    let before = others(&settings);
    assert!(before.0.is_some(), "a2 starts with its A cell");
    let op = CodingAgentOp::ProfileAdd {
        agent_id: "a1".into(),
        letter: "B".into(),
        patch: ProfilePatch {
            additional_arguments: Some("--model x".into()),
            ..ProfilePatch::default()
        },
    };
    let outcome = apply_and_save_direct(settings, &op, |s| save_at(s, &path)).unwrap();
    assert_eq!(outcome_json(&outcome)["op"], "profileAdd");

    let written = crate::config::settings::load_settings_from_path(&path);
    let view = agent_profiles_view(&written, "a1").unwrap();
    let b = view["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["letter"] == "B")
        .unwrap();
    assert_eq!(b["cell"]["additionalArguments"], "--model x");
    assert_eq!(others(&written), before);
}

fn daemon_result(op: &str) -> CodingAgentResult {
    CodingAgentResult {
        request_id: "r".into(),
        ok: true,
        op: Some(op.into()),
        error: None,
        agent: None,
        removed_id: None,
        profile: None,
    }
}

fn direct_outcome(op: &'static str) -> CodingAgentOpOutcome {
    CodingAgentOpOutcome {
        op,
        agent: None,
        removed_id: None,
        profile: None,
    }
}

#[test]
fn profile_output_json_matches_between_paths() {
    let mut cell = crate::config::settings::empty_profile_cell();
    cell.command = "--model x".into();
    let p = ProfileOutcome {
        letter: "B".into(),
        agent_id: Some("a1".into()),
        cell: Some(cell),
        label: Some("Fast".into()),
    };
    let direct = outcome_json(&CodingAgentOpOutcome {
        profile: Some(p.clone()),
        ..direct_outcome("profileAdd")
    });
    let queued = daemon_result_json(CodingAgentResult {
        profile: Some(p.clone()),
        ..daemon_result("profileAdd")
    })
    .unwrap();
    let literal =
        json!({"ok": true, "op": "profileAdd", "profile": serde_json::to_value(&p).unwrap()});
    assert_eq!(direct, literal);
    assert_eq!(queued, literal);

    // Old shapes are unchanged: agent add and remove.
    let agent = profile_fixture().agents.remove(0);
    let added = json!({"ok": true, "op": "add", "agent": serde_json::to_value(&agent).unwrap()});
    let direct_add = outcome_json(&CodingAgentOpOutcome {
        agent: Some(agent.clone()),
        ..direct_outcome("add")
    });
    let queued_add = daemon_result_json(CodingAgentResult {
        agent: Some(agent),
        ..daemon_result("add")
    })
    .unwrap();
    assert_eq!(direct_add, added);
    assert_eq!(queued_add, added);
    let removed = json!({"ok": true, "op": "remove", "id": "gone"});
    let direct_remove = outcome_json(&CodingAgentOpOutcome {
        removed_id: Some("gone".into()),
        ..direct_outcome("remove")
    });
    let queued_remove = daemon_result_json(CodingAgentResult {
        removed_id: Some("gone".into()),
        ..daemon_result("remove")
    })
    .unwrap();
    assert_eq!(direct_remove, removed);
    assert_eq!(queued_remove, removed);
    let failed = CodingAgentResult {
        ok: false,
        error: Some("boom".into()),
        ..daemon_result("profileAdd")
    };
    assert_eq!(daemon_result_json(failed).unwrap_err(), "boom");
}

#[test]
fn profile_list_unknown_agent_uses_unknown_agent_id_error() {
    let s = profile_fixture();
    assert_eq!(
        profiles_view_or_err(&s, "nope").unwrap_err(),
        ops::unknown_agent_id_error("nope", &s.agents)
    );
    assert_eq!(
        profiles_view_or_err(&s, "a1").unwrap(),
        agent_profiles_view(&s, "a1").unwrap()
    );
}

// ---- #5907: free-text flags accept values that start with `-` ------------

fn try_parse(argv: &[&str]) -> Result<CodingAgentCmd, clap::Error> {
    use clap::Parser;
    let full = std::iter::once("coding-agent").chain(argv.iter().copied());
    ProfileTestCli::try_parse_from(full).map(|cli| cli.cmd)
}

fn profile_update_argv<'a>(rest: &[&'a str]) -> Vec<&'a str> {
    let mut argv = vec!["profile", "update", "--id", "a1", "--letter", "B"];
    argv.extend_from_slice(rest);
    argv
}

fn assert_unknown_argument(argv: &[&str]) {
    match try_parse(argv) {
        Err(e) => assert_eq!(
            e.kind(),
            clap::error::ErrorKind::UnknownArgument,
            "{argv:?}"
        ),
        Ok(_) => panic!("expected a parse error for {argv:?}"),
    }
}

#[test]
fn profile_text_flags_accept_leading_dash() {
    for (verb, add) in [("add", true), ("update", false)] {
        for v in ["-x", "--x"] {
            let argv = [
                verb, "--id", "a1", "--letter", "B", "--notes", v, "--label", v,
            ];
            let (result, seen) = run_profile(&argv, false);
            result.unwrap();
            let patch = dispatched_patch(seen, add);
            assert_eq!(patch.notes.as_deref(), Some(v), "{argv:?}");
            assert_eq!(patch.label.as_deref(), Some(v), "{argv:?}");
        }
    }
}

#[test]
fn agent_label_accepts_leading_dash() {
    for v in ["-x", "--x"] {
        let Ok(CodingAgentCmd::Update(a)) = try_parse(&["update", "--id", "a1", "--label", v])
        else {
            panic!("update --label {v} did not parse");
        };
        assert_eq!(a.label.as_deref(), Some(v));

        let Ok(CodingAgentCmd::Add(a)) = try_parse(&["add", "--label", v, "--command", "c"]) else {
            panic!("add --label {v} did not parse");
        };
        let mut label = None;
        cmd_add_with_io(
            a,
            false,
            || Ok(vec![]),
            |op, _, _| {
                match op {
                    CodingAgentOp::Add { agent } => label = Some(agent.label),
                    _ => unreachable!(),
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(label.as_deref(), Some(v));
    }
}

#[test]
fn hyphen_text_flags_take_next_token() {
    let (result, seen) = run_profile(
        &[
            "update",
            "--id",
            "a1",
            "--letter",
            "B",
            "--notes",
            "--clear-env",
        ],
        false,
    );
    result.unwrap();
    let patch = dispatched_patch(seen, false);
    assert_eq!(patch.notes.as_deref(), Some("--clear-env"));
    assert_eq!(patch.env, None);

    let Ok(CodingAgentCmd::Update(a)) =
        try_parse(&["update", "--id", "a1", "--label", "--clear-envs"])
    else {
        panic!("update --label --clear-envs did not parse");
    };
    assert_eq!(a.label.as_deref(), Some("--clear-envs"));
    assert!(!a.clear_envs);

    assert_unknown_argument(&profile_update_argv(&["--label", "--enabled", "false"]));
}

#[test]
fn env_and_command_keep_dash_rejection() {
    assert_unknown_argument(&profile_update_argv(&["--env", "-FOO=x"]));
    assert_unknown_argument(&["add", "--label", "L", "--command", "-x"]);
    assert_unknown_argument(&["update", "--id", "a1", "--command", "-x"]);
    assert_unknown_argument(&["add", "--env", "-FOO=x"]);
}
