use super::*;
use crate::session::manager::SessionManager;

fn test_backend() -> LocalProcessBackend {
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let git_watcher = GitWatcher::new_headless_for_tests(session_mgr);
    let idle_detector = IdleDetector::new(|_| {}, |_| {});
    let output_senders: OutputSenderMap = Arc::new(Mutex::new(HashMap::new()));
    LocalProcessBackend::new(output_senders, idle_detector, git_watcher, None)
}

fn spawn_spec(cmd: &str, args: &[&str]) -> BackendSpawnSpec {
    BackendSpawnSpec {
        id: Uuid::new_v4(),
        agent_id: None,
        coding_agent: None,
        cmd: cmd.to_string(),
        args: args.iter().map(std::string::ToString::to_string).collect(),
        resolved_agent_host_shell: None,
        cwd: std::env::temp_dir().to_string_lossy().to_string(),
        selected_cwd: None,
        cols: 80,
        rows: 24,
        container_image: None,
        configured_env: Vec::new(),
        env_remove_keys: Vec::new(),
        env_unset: Vec::new(),
        extra_env: Vec::new(),
        idle_tuning: crate::session::profile::IdleTuning::DEFAULT,
        output_target: crate::pty::output::PtyOutputTarget::noop(),
        resource_registration: None,
        logical_resource_slot: None,
        container_credential: None,
        container_repo_mounts: Vec::new(),
        launch_witness: Default::default(),
    }
}

#[test]
fn local_spawn_witness_unset_when_spawn_command_fails() {
    let backend = test_backend();

    // A `.exe` name is launched directly on every OS. Without it, Windows
    // wraps the command in `cmd.exe /C`, which does start (and so is
    // correctly marked launched).
    let spec = spawn_spec("ac-2413-no-such-program-xyz.exe", &[]);
    let witness = spec.launch_witness.clone();
    let error = backend
        .spawn_sync(spec)
        .expect_err("a missing program must fail to spawn");
    assert!(matches!(error, AppError::PtyError(_)), "{error}");
    assert!(!witness.launched(), "no child exists: witness stays unset");

    #[cfg(windows)]
    let spec = spawn_spec("cmd.exe", &["/C", "exit", "0"]);
    #[cfg(not(windows))]
    let spec = spawn_spec("/bin/sh", &["-c", "exit 0"]);
    let id = spec.id;
    let witness = spec.launch_witness.clone();
    backend.spawn_sync(spec).expect("valid spawn must succeed");
    assert!(witness.launched(), "a child exists: witness marked");
    backend.kill(id).expect("kill spawned child");
}

// Tests 12-20: preflight launch preparation and the contained runner end to end.

fn preflight_request(cwd: &str) -> PreflightLaunchRequest {
    PreflightLaunchRequest {
        program: "tool".to_string(),
        args: Vec::new(),
        cwd: cwd.to_string(),
        configured_env: vec![("AC_PF_CFG".to_string(), "c".to_string())],
        env_remove_keys: Vec::new(),
        extra_env: vec![("AGENTSCOMMANDER_TOKEN".to_string(), "t".to_string())],
        resolved_agent_host_shell: None,
    }
}

fn env_value<'a>(launch: &'a PreflightLaunch, key: &str) -> Option<&'a str> {
    launch
        .env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

#[test]
fn full_env_has_configured_credential_and_term() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    let request = preflight_request(&dir.path().to_string_lossy());
    let launch = backend.prepare_preflight_launch(request).expect("launch");
    assert_eq!(env_value(&launch, "AC_PF_CFG"), Some("c"));
    assert_eq!(env_value(&launch, "AGENTSCOMMANDER_TOKEN"), Some("t"));
    assert!(launch
        .env
        .contains(&("TERM".to_string(), "xterm-256color".to_string())));
}

#[test]
fn removed_key_is_absent() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    let mut request = preflight_request(&dir.path().to_string_lossy());
    request.env_remove_keys = vec!["AC_PF_ABSENT_3516".to_string()];
    let launch = backend.prepare_preflight_launch(request).expect("launch");
    assert_eq!(env_value(&launch, "AC_PF_ABSENT_3516"), None);
    assert_eq!(env_value(&launch, "AC_PF_CFG"), Some("c"));

    let mut request = preflight_request(&dir.path().to_string_lossy());
    request.env_remove_keys = vec!["PATH".to_string()];
    let launch = backend.prepare_preflight_launch(request).expect("launch");
    assert_eq!(env_value(&launch, "PATH"), None);
}

#[test]
fn cwd_is_normalized() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    let plain = dir.path().to_string_lossy().to_string();
    let input = if cfg!(windows) {
        format!(r"\\?\{plain}")
    } else {
        plain.clone()
    };
    let launch = backend
        .prepare_preflight_launch(preflight_request(&input))
        .expect("launch");
    assert_eq!(
        launch.cwd,
        crate::path_utils::normalize_windows_verbatim_path(&input)
    );
    if !cfg!(windows) {
        assert_eq!(launch.cwd, input);
    }
}

#[test]
fn argv_matches_cli_adapter() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    let mut request = preflight_request(&dir.path().to_string_lossy());
    request.args = vec!["a b".to_string()];
    let launch = backend.prepare_preflight_launch(request).expect("launch");
    if cfg!(windows) {
        assert_eq!(launch.program, "cmd.exe");
        assert_eq!(launch.args[0], "/C");
        assert_eq!(launch.windows_raw_args.as_deref(), Some("/C tool \"a b\""));
    } else {
        assert_eq!(launch.program, "tool");
        assert_eq!(launch.args, vec!["a b".to_string()]);
        assert_eq!(launch.windows_raw_args, None);
    }
}

#[test]
fn pty_quoted_matches_portable_pty() {
    let table: &[(&str, &str)] = &[
        ("abc", "abc"),
        ("", "\"\""),
        ("a b", "\"a b\""),
        ("a\"b", "\"a\\\"b\""),
        ("a\\b", "a\\b"),
        ("a b\\", "\"a b\\\\\""),
        ("a\\\"b", "\"a\\\\\\\"b\""),
        ("a\tb", "\"a\tb\""),
        ("a\u{0b}b", "\"a\u{0b}b\""),
    ];
    for (input, expected) in table {
        assert_eq!(
            crate::pty::local_backend::preflight::pty_quoted(input),
            *expected,
            "{input:?}"
        );
    }
}

#[cfg(windows)]
fn script_request(
    root: &std::path::Path,
    dir_name: &str,
    host_shell: Option<crate::pty::backend::ResolvedAgentHostShell>,
) -> PreflightLaunchRequest {
    let dir = root.join(dir_name);
    std::fs::create_dir(&dir).expect("create script dir");
    let script = dir.join("pre.cmd");
    std::fs::write(&script, "@echo pf-out & exit /b 7\r\n").expect("write script");
    let mut request = preflight_request(&root.to_string_lossy());
    request.program = script.to_string_lossy().to_string();
    request.resolved_agent_host_shell = host_shell;
    request
}

#[cfg(windows)]
async fn run_spaced_script(host_shell: Option<crate::pty::backend::ResolvedAgentHostShell>) {
    run_script_in("a b", host_shell).await;
}

#[cfg(windows)]
async fn run_script_in(
    dir_name: &str,
    host_shell: Option<crate::pty::backend::ResolvedAgentHostShell>,
) {
    let backend = test_backend();
    let root = tempfile::tempdir().expect("tempdir");
    let request = script_request(root.path(), dir_name, host_shell);
    let launch = backend.prepare_preflight_launch(request).expect("launch");
    let raw = launch.windows_raw_args.clone();
    let spec = crate::process::agent::ContainedRunSpec {
        program: launch.program,
        args: launch.args,
        windows_raw_args: launch.windows_raw_args,
        cwd: launch.cwd,
        env: launch.env,
        timeout: std::time::Duration::from_secs(30),
    };
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let run = crate::process::agent::run_contained(spec, &mut cancel).await;
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    assert_eq!(
        run.end,
        crate::process::agent::ContainedRunEnd::Exited(7),
        "line {raw:?} stdout {stdout:?}"
    );
    assert!(stdout.contains("pf-out"), "line {raw:?} stdout {stdout:?}");
}

#[cfg(windows)]
#[tokio::test]
async fn windows_cmd_default_runs_spaced_script() {
    run_spaced_script(None).await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_powershell_adapter_runs_spaced_script() {
    run_spaced_script(Some(crate::pty::backend::ResolvedAgentHostShell {
        program: "powershell.exe".to_string(),
        args: vec!["-NoProfile".to_string()],
    }))
    .await;
}

#[cfg(windows)]
#[tokio::test]
async fn windows_cmd_adapter_matches_cli() {
    let cmd = || {
        Some(crate::pty::backend::ResolvedAgentHostShell {
            program: "cmd.exe".to_string(),
            args: Vec::new(),
        })
    };
    let backend = test_backend();
    let root = tempfile::tempdir().expect("tempdir");
    let error = backend
        .prepare_preflight_launch(script_request(root.path(), "a b", cmd()))
        .expect_err("cmd adapter refuses a spaced program, as the CLI does");
    let text = error.to_string();
    assert!(text.contains("cannot host a resolved agent"), "{text}");
    assert!(text.contains("whitespace splits tokens in cmd"), "{text}");
    run_script_in("nospace", cmd()).await;
}

#[test]
fn default_trait_method_refuses() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    let request = preflight_request(&dir.path().to_string_lossy());
    let error = crate::pty::manager::PtyManager::new_for_test(Arc::new(backend))
        .backend_for_kind(crate::pty::backend::SessionBackendKind::ContainerTransport)
        .prepare_preflight_launch(request)
        .expect_err("container backend keeps the default refusal");
    assert!(
        error
            .to_string()
            .contains("Preflights run only for local agents."),
        "{error}"
    );
}

// The native-exit evidence of `kill_observed` and its retained reaper.

#[derive(Debug)]
struct GatedChild {
    gate: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    fail: bool,
}

#[derive(Debug)]
struct NoopKiller;

impl portable_pty::ChildKiller for NoopKiller {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
        Box::new(NoopKiller)
    }
}

impl portable_pty::ChildKiller for GatedChild {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
        Box::new(NoopKiller)
    }
}

impl portable_pty::Child for GatedChild {
    fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
        Ok(None)
    }

    fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
        let _ = self.gate.lock().unwrap().recv();
        if self.fail {
            Err(std::io::Error::other("reap failed"))
        } else {
            Ok(portable_pty::ExitStatus::with_exit_code(0))
        }
    }

    fn process_id(&self) -> Option<u32> {
        None
    }

    #[cfg(windows)]
    fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
        None
    }
}

fn gated_reaper(
    fail: bool,
) -> (
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<Result<(), String>>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let child = GatedChild {
        gate: std::sync::Mutex::new(rx),
        fail,
    };
    let handle = liveness::reap_child_in_background(Uuid::new_v4(), None, Box::new(child), None);
    (tx, handle)
}

/// Polls `done` with 10 ms sleeps; the 10 s cap only fails the test.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn issue_3317_reaper_handle_finishes_only_after_wait() {
    let (tx, handle) = gated_reaper(false);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(
        !handle.is_finished(),
        "the reaper ends only after wait returns"
    );
    tx.send(()).expect("open the gate");
    assert!(matches!(handle.join(), Ok(Ok(()))));
}

#[test]
fn issue_3317_reaper_wait_error_is_ambiguous() {
    let (tx, handle) = gated_reaper(true);
    tx.send(()).expect("open the gate");
    assert!(matches!(handle.join(), Ok(Err(_))));
}

#[test]
fn issue_3317_real_kill_observed_proves_child_exit() {
    let backend = test_backend();
    #[cfg(windows)]
    let spec = spawn_spec("cmd.exe", &["/C", "ping", "-n", "30", "127.0.0.1"]);
    #[cfg(not(windows))]
    let spec = spawn_spec("/bin/sh", &["-c", "sleep 30"]);
    let id = spec.id;
    backend.spawn_sync(spec).expect("spawn a long child");
    let exit = backend.kill_observed(id).expect("kill the long child");
    match exit {
        NativeExit::Observed => {}
        NativeExit::Reaping(handle) => {
            wait_until("the reaper", || handle.is_finished());
            assert!(matches!(handle.join(), Ok(Ok(()))));
        }
        NativeExit::Unobserved => panic!("real kill gave no exit evidence"),
    }
    assert!(
        matches!(backend.kill_observed(id), Ok(NativeExit::Unobserved)),
        "the instance is already removed"
    );
}

#[test]
fn issue_3317_real_kill_of_exited_child_is_observed() {
    let backend = test_backend();
    #[cfg(windows)]
    let spec = spawn_spec("cmd.exe", &["/C", "exit", "0"]);
    #[cfg(not(windows))]
    let spec = spawn_spec("/bin/sh", &["-c", "exit 0"]);
    let id = spec.id;
    backend.spawn_sync(spec).expect("spawn an exiting child");
    wait_until("the child exit", || match backend.probe_child(id) {
        ChildLiveness::Exited { .. } => true,
        ChildLiveness::Alive => false,
        other => panic!(
            "child must stay queryable until it exits: {}",
            other.as_log()
        ),
    });
    assert!(matches!(
        backend.kill_observed(id),
        Ok(NativeExit::Observed)
    ));
}

/// Kills the session and polls its evidence until it settles.
fn settle(backend: &LocalProcessBackend, id: Uuid) -> Result<(), &'static str> {
    let mut evidence = backend.kill_with_evidence(id).expect("kill the session");
    let mut settled = None;
    wait_until("the kill evidence", || {
        settled = evidence.settled();
        settled.is_some()
    });
    settled.unwrap()
}

#[cfg(unix)]
#[test]
fn issue_6153_settled_kill_leaves_no_process() {
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, trap) in [("plain", ""), ("ignores-hup", "trap '' HUP; ")] {
        let ready = dir.path().join(name);
        let script = format!("{trap}: > '{}'; while :; do sleep 1; done", ready.display());
        let spec = spawn_spec("/bin/sh", &["-c", &script]);
        let id = spec.id;
        backend.spawn_sync(spec).expect("spawn the shell");
        wait_until("the shell", || ready.exists());
        let pid = {
            let ptys = backend.ptys.lock().unwrap();
            ptys[&id].child.as_ref().unwrap().process_id().unwrap()
        };
        let alive = || {
            // SAFETY: signal 0 only checks that the pid exists; no memory is involved.
            unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
        };
        assert!(alive(), "{name}");
        assert_eq!(settle(&backend, id), Ok(()), "{name}");
        assert!(!alive(), "{name} is gone and reaped");
    }
}

#[cfg(windows)]
#[test]
fn issue_6153_settled_kill_empties_the_job() {
    let backend = test_backend();
    let spawn = || {
        let spec = spawn_spec("cmd.exe", &["/C", "ping", "-n", "30", "127.0.0.1"]);
        let id = spec.id;
        backend.spawn_sync(spec).expect("spawn the wrapper");
        id
    };
    let id = spawn();
    wait_until("the grandchild", || {
        let ptys = backend.ptys.lock().unwrap();
        let job = ptys[&id].job.as_ref().expect("contained child");
        job.active_processes().expect("job accounting") >= 2
    });
    // `Ok` already requires zero processes in the Job.
    assert_eq!(settle(&backend, id), Ok(()));

    let id = spawn();
    let job = {
        let mut ptys = backend.ptys.lock().unwrap();
        ptys.get_mut(&id).unwrap().job.take()
    };
    drop(job);
    assert_eq!(settle(&backend, id), Err("exit-uncontained"));
}

#[test]
fn the_error_of_a_failed_start_has_no_key() {
    let text = "CreateProcessW `\"codex --api-key false-key-0123456789 -m x\"` failed";
    let error = start_error(text).to_string();
    assert!(error.contains("--api-key <redacted> -m x"), "{error}");
}
