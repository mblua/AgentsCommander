use super::*;

// ---------------------------------------------------------------------
// The pass end
// ---------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finish_pass_emits_before_releasing_admission() {
    let cache = Arc::new(AgentInstallCache::new());
    let ticket = cache.try_begin("bob").expect("ticket");
    assert!(matches!(
        ticket.complete(InstallState::missing("seed".to_string())),
        Completion::Committed(_)
    ));
    let gate = Arc::new(AgentUpdateGate::new());
    let results = vec![ok_result("claude", "Claude")];

    let (registered_tx, registered_rx) = tokio::sync::oneshot::channel();
    *gate
        .wait_registered
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(registered_tx);
    let waiter_returned = Arc::new(AtomicBool::new(false));
    let waiter = tokio::spawn({
        let gate = Arc::clone(&gate);
        let waiter_returned = Arc::clone(&waiter_returned);
        async move {
            gate.wait_until_done().await;
            waiter_returned.store(true, Ordering::SeqCst);
        }
    });
    registered_rx
        .await
        .expect("waiter registered its notification before the finished check");

    let (emit_entered_tx, emit_entered_rx) = std::sync::mpsc::channel();
    let (release_emit_tx, release_emit_rx) = std::sync::mpsc::channel();
    let finish = tokio::task::spawn_blocking({
        let gate = Arc::clone(&gate);
        let cache = Arc::clone(&cache);
        move || {
            finish_pass(
                &gate,
                results,
                PassEnd {
                    invalidate: || {
                        assert!(!gate.is_finished());
                        cache.invalidate_all();
                    },
                    emit: || {
                        assert!(!gate.is_finished(), "emit precedes admission release");
                        assert_eq!(gate.snapshot().results.len(), 1);
                        assert_eq!(cache.generation(), 1);
                        emit_entered_tx.send(()).expect("announce emitter entry");
                        release_emit_rx
                            .recv_timeout(Duration::from_secs(5))
                            .expect("release pass-finished emitter");
                    },
                },
            );
        }
    });
    emit_entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("pass-finished emitter reached");
    assert!(!gate.is_finished());
    assert!(
        !waiter_returned.load(Ordering::SeqCst),
        "admission waiter cannot return while the emitter is blocked"
    );
    release_emit_tx.send(()).expect("release emitter");
    finish.await.expect("finish task");
    waiter.await.expect("admission waiter");
    assert!(waiter_returned.load(Ordering::SeqCst));
    assert_eq!(gate.snapshot().results.len(), 1);
    assert!(gate.is_finished());
    assert!(matches!(
        cache.lookup("bob", Instant::now(), INSTALL_CACHE_TTL),
        CacheLookup::Absent
    ));
}

#[tokio::test]
async fn pass_supervisor_cleanup_precedes_finish() {
    let (app, cache, mut frames_rx) = app_with_cache();
    let handle = app.handle().clone();
    let ticket = cache.try_begin("bob").expect("ticket");
    assert!(matches!(
        ticket.complete(InstallState::missing("seed".to_string())),
        Completion::Committed(_)
    ));
    let gate = Arc::new(AgentUpdateGate::new());
    let dir = tempfile::tempdir().expect("tempdir");
    let slow_step = if cfg!(windows) {
        "ping -n 30 127.0.0.1 >NUL"
    } else {
        "sleep 30"
    };
    let target = UpdateTarget {
        command: "supervisor-missing".to_string(),
        label: "Supervisor".to_string(),
        commands: vec![slow_step.to_string()],
        cwd: dir.path().to_path_buf(),
    };
    gate.mark_started_with_nodes(vec![node(&target.command, &target.label, vec![slow_step])]);
    let task = tokio::spawn(run_update_target(
        handle.clone(),
        Arc::clone(&gate),
        target.clone(),
    ));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate
        .snapshot()
        .running
        .iter()
        .any(|entry| entry.command == target.command)
    {
        assert!(Instant::now() < deadline, "target owner did not start");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let mut runtime = PassRuntime {
        started: true,
        known_targets: vec![target.clone()],
        tasks: vec![SupervisedTargetTask {
            target,
            handle: Some(task),
        }],
        ..PassRuntime::default()
    };
    let supervisor = PassSupervisor {
        app: handle.clone(),
        gate: Arc::clone(&gate),
    };
    supervisor.settle_pass_panic(&mut runtime).await;
    assert!(
        !gate.is_finished(),
        "native owner cleanup and terminal event precede gate release"
    );
    supervisor.finalize(runtime).await;
    let frames = drain_frames(&mut frames_rx);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0]["event"], "agent_update_command_started");
    assert_eq!(frames[1]["event"], "agent_update_command_finished");
    assert_eq!(frames[1]["payload"]["outcome"], "failed");
    assert_eq!(
        frames[1]["payload"]["error"],
        "Update supervisor stopped unexpectedly."
    );
    assert_eq!(frames[2]["event"], "agent_updates_finished");
    assert_eq!(
        frames[2]["payload"]["results"]
            .as_array()
            .expect("results")
            .len(),
        1
    );
    assert!(gate.is_finished());
    assert_eq!(cache.generation(), 1);
    assert!(matches!(
        cache.lookup("bob", Instant::now(), INSTALL_CACHE_TTL),
        CacheLookup::Absent
    ));

    // A quiet boot: the invalidation still runs, the emit does not.
    let (quiet_app, quiet_cache, mut quiet_rx) = app_with_cache();
    let quiet_gate = Arc::new(AgentUpdateGate::new());
    PassSupervisor {
        app: quiet_app.handle().clone(),
        gate: Arc::clone(&quiet_gate),
    }
    .finalize(PassRuntime::default())
    .await;
    assert_no_frame(&mut quiet_rx).await;
    assert!(quiet_gate.is_finished());
    assert_eq!(quiet_cache.generation(), 1);
}

#[tokio::test]
async fn pass_panic_preserves_live_cancellation_response_release() {
    let (app, mut frames) = app_with_broadcaster();
    let handle = app.handle().clone();
    let gate = Arc::new(AgentUpdateGate::new());
    seed_retained_target(&gate, "panic-row", "Panic row");
    set_target_phase(&gate, "panic-row", TargetPhase::Running(0, 1));
    let (response_ready_tx, response_ready_rx) = tokio::sync::oneshot::channel();
    let (release_response_tx, release_response_rx) = tokio::sync::oneshot::channel();
    gate.state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .controls
        .get_mut("panic-row")
        .expect("panic row control")
        .response_release_hook = Some(ResponseReleaseTestHook {
        ready: Some(response_ready_tx),
        release: Some(release_response_rx),
    });

    let cancellation = tokio::spawn({
        let handle = handle.clone();
        let gate = Arc::clone(&gate);
        async move { cancel_update(&handle, &gate, "panic-row".to_string()).await }
    });
    let changed = next_frame(&mut frames).await;
    assert_eq!(changed["event"], "agent_update_cancellation_changed");

    let panic_settlement = tokio::spawn({
        let supervisor = PassSupervisor {
            app: handle.clone(),
            gate: Arc::clone(&gate),
        };
        async move {
            let mut runtime = PassRuntime {
                started: true,
                known_targets: vec![UpdateTarget {
                    command: "panic-row".to_string(),
                    label: "Panic row".to_string(),
                    commands: vec!["exit 0".to_string()],
                    cwd: cwd(),
                }],
                ..PassRuntime::default()
            };
            supervisor.settle_pass_panic(&mut runtime).await;
            (supervisor, runtime)
        }
    });

    response_ready_rx
        .await
        .expect("cancellation reached its response-release tail");
    assert!(
        !panic_settlement.is_finished(),
        "supervisor terminalization must retain the live caller fence"
    );
    assert!(gate.snapshot().results.is_empty());
    assert!(
        frames.try_recv().is_err(),
        "no terminal event before response release"
    );

    release_response_tx
        .send(())
        .expect("release cancellation response");
    let response = cancellation.await.expect("cancellation task");
    assert_eq!(
        response.disposition,
        AgentUpdateCancelDisposition::Requested
    );
    let (supervisor, runtime) = panic_settlement.await.expect("panic settlement task");
    supervisor.finalize(runtime).await;
    let remaining = drain_frames(&mut frames);
    assert_eq!(remaining[0]["event"], "agent_update_command_finished");
    assert_eq!(
        remaining[0]["payload"]["error"],
        "Update supervisor stopped unexpectedly."
    );
    assert_eq!(remaining[1]["event"], "agent_updates_finished");
}

#[tokio::test]
async fn dropped_completion_receiver_does_not_abort_panicking_supervisor() {
    let app = build_mock_app(crate::test_support::test_builder());
    let gate = Arc::new(AgentUpdateGate::new());
    let completion = PassSupervisor::spawn(app.handle().clone(), Arc::clone(&gate));
    drop(completion);
    tokio::time::timeout(Duration::from_secs(2), gate.wait_until_done())
        .await
        .expect("private supervisor survives its dropped completion receiver");
    assert!(gate.is_finished());
}

// ---------------------------------------------------------------------
// End to end
// ---------------------------------------------------------------------

#[tokio::test]
async fn run_startup_updates_emits_started_nodes_command_events_finished_post_probe() {
    let dir = tempfile::tempdir().expect("tempdir");
    bob_catalog_dir(dir.path());
    let settings = AppSettings {
        project_paths: vec![dir.path().to_string_lossy().to_string()],
        agents: vec![AgentConfig {
            preflight: None,
            preflight_timeout_seconds: None,
            id: "agent-0".to_string(),
            id_hash: None,
            id_hash_debug: None,
            label: "Bob".to_string(),
            command: "bob-1551-missing".to_string(),
            color: "#000000".to_string(),
            order: None,
            envs: Vec::new(),
            isolated_home: false,
            instructions_filename: None,
            config_seed: None,
            context_regex: None,
            blocking_menus: None,
            backend: Default::default(),
        }],
        agent_auto_update_by_command: BTreeMap::from([("bob-1551-missing".to_string(), true)]),
        ..AppSettings::default()
    };
    let settings_state: SettingsState = crate::config::settings::new_settings_state(settings);
    let broadcaster = WsBroadcaster::new();
    let mut frames_rx = broadcaster.subscribe();
    let cache = Arc::new(AgentInstallCache::new());
    let app = build_mock_app(
        crate::test_support::test_builder()
            .manage(settings_state)
            .manage(broadcaster)
            .manage(Arc::clone(&cache)),
    );
    let handle = app.handle().clone();
    let gate = Arc::new(AgentUpdateGate::new());

    run_startup_updates(handle.clone(), Arc::clone(&gate)).await;

    let started = next_frame(&mut frames_rx).await;
    assert_eq!(started["event"], "agent_updates_started");
    assert_eq!(
        started["payload"]["nodes"],
        json!([{
            "command": "bob-1551-missing",
            "label": "Bob",
            "updateCommands": ["bob up"]
        }])
    );

    let command_started = next_frame(&mut frames_rx).await;
    assert_eq!(command_started["event"], "agent_update_command_started");
    assert_eq!(command_started["payload"]["command"], "bob-1551-missing");
    assert_eq!(
        command_started["payload"]["installBefore"]["status"],
        "missing"
    );
    assert_eq!(command_started["payload"]["installBefore"]["seq"], 0);

    let command_finished = next_frame(&mut frames_rx).await;
    assert_eq!(command_finished["event"], "agent_update_command_finished");
    assert_eq!(command_finished["payload"]["command"], "bob-1551-missing");
    assert_eq!(command_finished["payload"]["ok"], false);

    let finished = next_frame(&mut frames_rx).await;
    assert_eq!(finished["event"], "agent_updates_finished");
    let results = finished["payload"]["results"]
        .as_array()
        .expect("results")
        .clone();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["ok"], false);

    let install = next_frame(&mut frames_rx).await;
    assert_eq!(install["event"], "agent_install_state_changed");
    assert_eq!(install["payload"]["command"], "bob-1551-missing");
    assert_eq!(install["payload"]["install"]["status"], "missing");
    assert_eq!(install["payload"]["install"]["seq"], 1);
    assert_no_frame(&mut frames_rx).await;

    assert!(gate.is_finished());
    let snapshot = gate.snapshot();
    assert!(!snapshot.in_progress);
    assert!(snapshot.running.is_empty());
    assert_eq!(snapshot.results.len(), 1);
    assert_eq!(snapshot.nodes.len(), 1);
    assert_eq!(
        snapshot.nodes[0]
            .install_before
            .as_ref()
            .map(|state| state.status),
        Some(InstallStatus::Missing)
    );
    assert_eq!(cache.generation(), 1);
    assert_eq!(cache.in_flight_len(), 0);
    match cache.lookup("bob-1551-missing", Instant::now(), INSTALL_CACHE_TTL) {
        CacheLookup::Fresh(state) => assert_eq!(state.seq, 1),
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn run_startup_updates_unavailable_catalog_spawns_nothing_and_finishes_the_gate() {
    let dir = tempfile::tempdir().expect("tempdir");
    // NO catalog is written: the persisted-only read is unavailable, so the
    // pass must not start, prompt, execute a vendor command or probe.
    let settings = AppSettings {
        project_paths: vec![dir.path().to_string_lossy().to_string()],
        agents: vec![AgentConfig {
            preflight: None,
            preflight_timeout_seconds: None,
            id: "agent-0".to_string(),
            id_hash: None,
            id_hash_debug: None,
            label: "Bob".to_string(),
            command: "bob-1551-missing".to_string(),
            color: "#000000".to_string(),
            order: None,
            envs: Vec::new(),
            isolated_home: false,
            instructions_filename: None,
            config_seed: None,
            context_regex: None,
            blocking_menus: None,
            backend: Default::default(),
        }],
        agent_auto_update_by_command: BTreeMap::from([("bob-1551-missing".to_string(), true)]),
        ..AppSettings::default()
    };
    let settings_state: SettingsState = crate::config::settings::new_settings_state(settings);
    let broadcaster = WsBroadcaster::new();
    let mut frames_rx = broadcaster.subscribe();
    let cache = Arc::new(AgentInstallCache::new());
    let app = build_mock_app(
        crate::test_support::test_builder()
            .manage(settings_state)
            .manage(broadcaster)
            .manage(Arc::clone(&cache)),
    );
    let handle = app.handle().clone();
    let gate = Arc::new(AgentUpdateGate::new());

    run_startup_updates(handle, Arc::clone(&gate)).await;

    // No `agent_updates_started`, no command events, no install probes.
    assert_no_frame(&mut frames_rx).await;
    assert!(
        gate.is_finished(),
        "the supervisor still completes the gate"
    );
    let snapshot = gate.snapshot();
    assert!(!snapshot.in_progress);
    assert!(snapshot.running.is_empty());
    assert!(snapshot.results.is_empty());
    assert!(snapshot.nodes.is_empty());
    assert_eq!(
        cache.generation(),
        1,
        "finalize still invalidates the cache"
    );
    assert_eq!(cache.in_flight_len(), 0);
}

// ---------------------------------------------------------------------
// Mise-managed agents in the startup pass
// ---------------------------------------------------------------------

#[cfg(unix)]
fn mise_pass_agent(id: &str, command: &str) -> AgentConfig {
    AgentConfig {
        preflight: None,
        preflight_timeout_seconds: None,
        id: id.to_string(),
        id_hash: None,
        id_hash_debug: None,
        label: id.to_string(),
        command: command.to_string(),
        color: "#000000".to_string(),
        order: None,
        envs: Vec::new(),
        isolated_home: false,
        instructions_filename: None,
        config_seed: None,
        context_regex: None,
        blocking_menus: None,
        backend: Default::default(),
    }
}

/// Scripts `<tmp>/<codex_rel>/codex` and `<tmp>/npm/bin/claude` registered by
/// absolute path; claude answered yes, codex per `codex_answer`. Runs the pass and
/// returns ((codex, claude), frames up to and including `agent_updates_finished`).
#[cfg(unix)]
async fn mise_pass_frames(
    codex_rel: &str,
    codex_answer: Option<bool>,
) -> ((String, String), Vec<Value>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let (codex, claude) = mise_fixture(root, &format!("{codex_rel}/codex"), "npm/bin/claude");

    let mut answers = BTreeMap::from([(claude.clone(), true)]);
    if let Some(answer) = codex_answer {
        answers.insert(codex.clone(), answer);
    }
    let settings = AppSettings {
        project_paths: vec![root.to_string_lossy().to_string()],
        agents: vec![
            mise_pass_agent("agent-codex", &codex),
            mise_pass_agent("agent-claude", &claude),
        ],
        agent_auto_update_by_command: answers,
        ..AppSettings::default()
    };
    let settings_state: SettingsState = crate::config::settings::new_settings_state(settings);
    let broadcaster = WsBroadcaster::new();
    let mut frames_rx = broadcaster.subscribe();
    let app = build_mock_app(
        crate::test_support::test_builder()
            .manage(settings_state)
            .manage(broadcaster)
            .manage(Arc::new(AgentInstallCache::new())),
    );
    let gate = Arc::new(AgentUpdateGate::new());

    run_startup_updates(app.handle().clone(), Arc::clone(&gate)).await;

    let mut frames = Vec::new();
    loop {
        let frame = next_frame(&mut frames_rx).await;
        let finished = frame["event"] == "agent_updates_finished";
        frames.push(frame);
        if finished {
            break;
        }
    }
    ((codex, claude), frames)
}

#[cfg(unix)]
fn mise_pass_nodes(frames: &[Value]) -> Vec<String> {
    let started = frames
        .iter()
        .find(|frame| frame["event"] == "agent_updates_started")
        .expect("agent_updates_started");
    started["payload"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|node| node["command"].as_str().expect("node command").to_string())
        .collect()
}

#[cfg(unix)]
fn mise_pass_finished_ok(frames: &[Value], command: &str) -> bool {
    frames.iter().any(|frame| {
        frame["event"] == "agent_update_command_finished"
            && frame["payload"]["command"] == command
            && frame["payload"]["ok"] == true
    })
}

#[cfg(unix)]
#[tokio::test]
async fn mise_pass_skips_mise_wrapped_codex_and_updates_npm_claude() {
    let ((codex, claude), frames) = mise_pass_frames("mise/command-wrappers/bin", Some(true)).await;
    assert_eq!(mise_pass_nodes(&frames), vec![claude.clone()]);
    for frame in &frames {
        assert!(
            !frame.to_string().contains(&codex),
            "codex must not appear: {frame}"
        );
    }
    assert!(mise_pass_finished_ok(&frames, &claude), "{frames:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn mise_pass_no_prompt_for_unanswered_mise_codex() {
    let ((_codex, claude), frames) = mise_pass_frames("mise/shims", None).await;
    assert_eq!(mise_pass_nodes(&frames), vec![claude]);
    assert!(
        !frames
            .iter()
            .any(|frame| frame["event"] == "agent_update_prompt"),
        "{frames:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn mise_pass_control_plain_codex_is_updated() {
    let ((codex, claude), frames) =
        mise_pass_frames("plain/command-wrappers/bin", Some(true)).await;
    let nodes = mise_pass_nodes(&frames);
    assert!(
        nodes.contains(&codex) && nodes.contains(&claude),
        "{nodes:?}"
    );
    assert!(mise_pass_finished_ok(&frames, &codex), "{frames:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn mise_pass_updates_npm_codex_under_mise_node() {
    let ((codex, claude), frames) =
        mise_pass_frames("mise/installs/node/22.11.0/bin", Some(true)).await;
    let nodes = mise_pass_nodes(&frames);
    assert!(
        nodes.contains(&codex) && nodes.contains(&claude),
        "{nodes:?}"
    );
    assert!(mise_pass_finished_ok(&frames, &codex), "{frames:?}");
}

#[cfg(target_os = "linux")]
pub(super) fn executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(target_os = "linux")]
pub(super) fn pacman_gate(tool: &Path, search: &str) -> Arc<AgentUpdateGate> {
    let mut gate = AgentUpdateGate::new();
    gate.pacman_fixture = Some((tool.into(), search.into()));
    Arc::new(gate)
}

#[cfg(target_os = "linux")]
pub(super) fn pacman_catalog(root: &Path, command: &str, mixed: bool) -> AppSettings {
    let mut entries = vec![json!({
        "key":"first","label":"First","command":command,"color":"","description":"",
        "updateCommands":["echo vendor > vendor"]
    })];
    let mut settings = AppSettings {
        project_paths: vec![root.to_str().unwrap().into()],
        agents: vec![mise_pass_agent("first", command)],
        agent_auto_update_by_command: BTreeMap::from([(command.into(), true)]),
        ..Default::default()
    };
    if mixed {
        let mut duplicate = entries[0].clone();
        duplicate["key"] = json!("duplicate");
        duplicate["label"] = json!("Duplicate");
        entries.push(duplicate);
        entries.push(json!({
            "key":"second","label":"Second","command":"npm-agent","color":"","description":"",
            "updateCommands":["echo npm > npm-ran"]
        }));
        settings.agents.push(mise_pass_agent("second", "npm-agent"));
        settings
            .agent_auto_update_by_command
            .insert("npm-agent".into(), true);
    }
    let dir = root.join(".ac/coding-agents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("agents.10.default.json"),
        json!({"schemaVersion":1,"agents":entries}).to_string(),
    )
    .unwrap();
    settings
}

#[cfg(target_os = "linux")]
pub(super) fn pacman_app(
    settings: AppSettings,
    file: PathBuf,
) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(crate::config::settings::new_settings_state(settings))
        .manage(file)
        .manage(WsBroadcaster::new())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn pacman_positive_pass() {
    for command in ["codex", "opencode", "\"./path with spaces/tool\""] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let file = root.join("settings.json");
        let tool = root.join("pacman");
        let mixed = command == "codex";
        let prompt = command == "opencode";
        let mut settings = pacman_catalog(root, command, mixed);
        let expected = if command.starts_with('"') {
            root.join("./path with spaces/tool")
        } else {
            root.join("bin").join(command)
        };
        executable(&expected, "#!/bin/sh\nexit 0\n");
        executable(&root.join("bin/npm-agent"), "#!/bin/sh\nexit 0\n");
        let dispatcher = root.join("home/omarchy/agent-accounts/bin");
        if mixed {
            executable(
                &dispatcher.join(command),
                "#!/bin/bash\nexec omarchy-agent-account-exec codex \"$@\"\n",
            );
        }
        let search = format!("{}:bin", dispatcher.display());
        executable(
            &tool,
            &format!(
                r#"#!/bin/sh
echo "$@" >> '{}/calls'
[ "$#" = 3 ] && [ "$1" = -Qo ] && [ "$2" = -- ] && [ "$3" = '{}' ] &&
[ "$PWD" = / ] && [ "$LC_ALL" = C ]
"#,
                root.display(),
                expected.display()
            ),
        );
        if prompt {
            settings.agent_auto_update_by_command.clear();
        }
        let app = pacman_app(settings, file.clone());
        let handle = app.handle();
        let mut frames = handle.state::<WsBroadcaster>().subscribe();
        use tauri::Listener;
        let (tx, rx) = std::sync::mpsc::channel();
        handle.listen_any("agent_updates_finished", move |event| {
            tx.send(serde_json::from_str::<Value>(event.payload()).unwrap())
                .unwrap();
        });
        let gate = pacman_gate(&tool, &search);
        let pass = PassSupervisor {
            app: handle.clone(),
            gate: gate.clone(),
        };
        let mut runtime = PassRuntime::default();
        let answer = async {
            if prompt {
                while gate.snapshot().prompt.is_none() {
                    tokio::task::yield_now().await;
                }
                assert!(answer_prompt(handle, &gate, command, true, || async {
                    handle
                        .update_settings()
                        .write()
                        .await
                        .agent_auto_update_by_command
                        .insert(command.into(), true);
                    Ok(())
                })
                .await
                .unwrap());
            }
        };
        tokio::time::timeout(POLL_CAP, async {
            tokio::join!(pass.run_body(&mut runtime), answer);
        })
        .await
        .unwrap();
        assert_eq!(runtime.updated_targets.len(), usize::from(mixed));
        if mixed {
            assert_eq!(runtime.updated_targets[0].command, "npm-agent");
            assert!(root.join("npm-ran").exists());
        }
        pass.finalize(runtime).await;
        let calls = std::fs::read_to_string(root.join("calls")).unwrap();
        assert_eq!(
            calls.lines().next().unwrap(),
            format!("-Qo -- {}", expected.display())
        );
        assert_eq!(calls.lines().count(), 1 + usize::from(mixed));
        assert!(!root.join("vendor").exists());
        let snapshot = gate.snapshot();
        assert!(gate.is_finished());
        assert_eq!(snapshot.results.len(), usize::from(mixed));
        assert_eq!(snapshot.pacman_skips.len(), 1);
        assert_eq!(snapshot.pacman_skips[0].label, "First");
        assert!(snapshot.pacman_skips[0].saved);
        if prompt {
            assert!(snapshot.answered[command]);
        }
        let events = drain_frames(&mut frames);
        assert_eq!(
            events
                .iter()
                .filter(|e| e["event"] == "agent_update_command_skipped")
                .count(),
            1
        );
        let finished = events.last().unwrap();
        assert_eq!(rx.try_recv().unwrap(), finished["payload"]);
        assert_eq!(finished["event"], "agent_updates_finished");
        assert_eq!(
            finished["payload"]["pacmanSkips"],
            json!(snapshot.pacman_skips)
        );
        assert_eq!(
            cancel_update(handle, &gate, command.into())
                .await
                .disposition,
            AgentUpdateCancelDisposition::NotInPass
        );
        let mut loaded = crate::config::settings::load_settings_from_path(&file);
        assert!(!loaded.agent_auto_update_by_command[command]);
        // Seed the isolated registry and catalog independently from the persisted preference.
        loaded.project_paths = vec![root.to_str().unwrap().into()];
        loaded.agents = vec![mise_pass_agent("first", command)];
        if !mixed {
            std::fs::remove_file(root.join("calls")).unwrap();
            for enabled in [false, true] {
                loaded
                    .agent_auto_update_by_command
                    .insert(command.into(), enabled);
                let restart = pacman_app(loaded.clone(), file.clone());
                let gate = pacman_gate(&tool, &search);
                PassSupervisor {
                    app: restart.handle().clone(),
                    gate: gate.clone(),
                }
                .run()
                .await;
                assert_eq!(root.join("calls").exists(), enabled, "{command}");
                assert_eq!(gate.snapshot().pacman_skips.len(), usize::from(enabled));
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn pacman_resolution_controls() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tool = root.join("real/pacman");
    let decoy = root.join("pacman");
    executable(
        &decoy,
        &format!("#!/bin/sh\necho decoy > '{}/decoy'", root.display()),
    );
    let target = UpdateTarget {
        cwd: root.into(),
        command: "codex".into(),
        label: "Codex".into(),
        commands: vec![],
    };
    let dispatch = "omarchy/agent-accounts/bin";
    let first = root.join("home").join(dispatch);
    let second = root.join("other").join(dispatch);
    let script = "#!/bin/bash\nexec omarchy-agent-account-exec codex \"$@\"\n";
    for dir in [&first, &second] {
        executable(&dir.join("codex"), script);
    }
    for dir in ["bin", "npm", "."] {
        executable(&root.join(dir).join("codex"), "#!/bin/sh\nexit 1\n");
    }
    use std::os::unix::fs::PermissionsExt;
    let local = "private/codex";
    let private = root.join(local);
    executable(&private, "#!/bin/sh\nexit 1\n");
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o655)).unwrap();
    // SAFETY: geteuid has no preconditions. Root can execute via the other bits.
    let is_root = unsafe { libc::geteuid() } == 0;
    let delegate = if is_root { local } else { "bin/codex" };
    let prefix = format!("{}:{}", first.display(), second.display());
    let query = |path: &str| plan::pacman_query(&target, Some(&(tool.clone(), path.into())));
    for path in ["", ".", "bin", ":bin"] {
        assert!(query(path).is_none());
    }
    for (path, expected) in [
        (format!("{}:private:bin", first.display()), delegate),
        (format!("{prefix}:bin"), "bin/codex"),
        (format!("{prefix}:npm:bin"), "npm/codex"),
        ("npm:bin".into(), "npm/codex"),
        (":bin".into(), "codex"),
        (".".into(), "./codex"),
        ("bin".into(), "bin/codex"),
    ] {
        let expected = root.join(expected);
        executable(
            &tool,
            &format!(
                "#!/bin/sh\necho \"$3\" > '{}'\n[ \"$3\" = '{}' ]\n",
                root.join("argv").display(),
                expected.display()
            ),
        );
        let spec = query(&path).unwrap();
        assert_eq!(spec.program, tool.to_str().unwrap());
        assert_eq!(spec.args, ["-Qo", "--", expected.to_str().unwrap()]);
        let (_tx, cancel) = tokio::sync::watch::channel(false);
        assert!(plan::pacman_managed(spec, cancel).await);
        assert_eq!(
            std::fs::read_to_string(root.join("argv")).unwrap().trim(),
            expected.to_str().unwrap()
        );
    }
    assert!(query(&prefix).is_none());
    assert!(!root.join("decoy").exists());
    executable(&first.join("codex"), &format!("{script}# different\n"));
    assert_eq!(
        query(&format!("{prefix}:bin")).unwrap().args[2],
        first.join("codex").to_str().unwrap()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn pacman_negative_and_persistence_controls() {
    for case in [
        "missing", "unowned", "spawn", "signal", "timeout", "write", "no", "mise",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let tool = root.join("tool");
        let program = root.join(if case == "mise" {
            "mise/shims/demo"
        } else {
            "demo"
        });
        executable(&program, "#!/bin/sh\nexit 0\n");
        let command = program.to_str().unwrap();
        let mut settings = pacman_catalog(root, command, false);
        if case == "no" {
            settings
                .agent_auto_update_by_command
                .insert(command.into(), false);
        }
        let script = match case {
            "unowned" => "exit 1",
            "signal" => "kill -TERM $$",
            "timeout" => "exec /bin/sleep 60",
            _ => "exit 0",
        };
        if case == "spawn" {
            executable(&tool, "#!/missing-interpreter\n");
        } else if case != "missing" {
            executable(
                &tool,
                &format!("#!/bin/sh\necho $$ > '{}/pid'\n{script}", root.display()),
            );
        }
        let app = pacman_app(settings, root.into());
        let gate = pacman_gate(&tool, ".");
        let pass = PassSupervisor {
            app: app.handle().clone(),
            gate: gate.clone(),
        };
        let mut runtime = PassRuntime::default();
        pass.run_body(&mut runtime).await;
        let update = !matches!(case, "no" | "write" | "mise");
        assert_eq!(runtime.updated_targets.len(), usize::from(update), "{case}");
        pass.finalize(runtime).await;
        let status = gate.snapshot();
        assert_eq!(root.join("vendor").exists(), update, "{case}");
        assert_eq!(status.pacman_skips.len(), usize::from(case == "write"));
        if case == "write" {
            assert!(!status.pacman_skips[0].saved);
            assert!(
                app.handle()
                    .update_settings()
                    .read()
                    .await
                    .agent_auto_update_by_command[command]
            );
        }
        let marker = root.join("pid");
        assert_eq!(
            marker.exists(),
            matches!(case, "signal" | "timeout" | "unowned" | "write")
        );
        if case == "timeout" {
            let pid = std::fs::read_to_string(marker).unwrap();
            assert!(!Path::new("/proc").join(pid.trim()).exists());
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "Arch host with Omarchy and packaged Codex, isolated profile"]
async fn pacman_arch_omarchy_profile() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let home = root.join("home");
    let dir = home.join(".local/state/omarchy/agent-accounts/bin");
    let other = root.join("other/omarchy/agent-accounts/bin");
    let script = "#!/bin/bash\nexec omarchy-agent-account-exec codex \"$@\"\n";
    for path in [&dir, &other] {
        executable(&path.join("codex"), script);
    }
    let search = format!(
        "{}:{}:/usr/share/omarchy/bin:/usr/bin",
        dir.display(),
        other.display()
    );
    let output = std::process::Command::new(dir.join("codex"))
        .env_clear()
        .env("HOME", &home)
        .env("XDG_STATE_HOME", root.join("xdg"))
        .env("CODEX_HOME", root.join("codex-home"))
        .env("PATH", &search)
        .current_dir(root)
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    eprintln!(
        "Omarchy delegate: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let file = root.join("settings.json");
    let app = pacman_app(pacman_catalog(root, "codex", false), file.clone());
    let gate = pacman_gate(Path::new("/usr/bin/pacman"), &search);
    PassSupervisor {
        app: app.handle().clone(),
        gate: gate.clone(),
    }
    .run()
    .await;
    assert!(gate.snapshot().pacman_skips[0].saved);
    assert!(!root.join("vendor").exists());
    let reopened = crate::config::settings::load_settings_from_path(&file);
    assert!(!reopened.agent_auto_update_by_command["codex"]);
}
