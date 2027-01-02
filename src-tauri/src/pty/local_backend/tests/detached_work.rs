use super::*;
use crate::session::manager::SessionManager;
fn test_backend() -> LocalProcessBackend {
    let session_mgr = Arc::new(tokio::sync::RwLock::new(SessionManager::new()));
    let git_watcher = GitWatcher::new_headless_for_tests(session_mgr);
    let idle_detector = IdleDetector::new(|_| {}, |_| {});
    let output_senders: OutputSenderMap = Arc::new(Mutex::new(HashMap::new()));
    LocalProcessBackend::new(output_senders, idle_detector, git_watcher, None)
}

fn spawn_spec(cmd: &str, cwd: &std::path::Path) -> BackendSpawnSpec {
    BackendSpawnSpec {
        id: Uuid::new_v4(),
        agent_id: None,
        coding_agent: None,
        cmd: cmd.to_string(),
        args: Vec::new(),
        resolved_agent_host_shell: None,
        cwd: cwd.to_string_lossy().to_string(),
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

use crate::filesystem::processes::{executable, proc_children_supported, read_node, NodeRead};
use crate::pty::response_close::{DetachedWork, ServiceScope, WorkQuery};
use serde_json::{json, Value};
use std::{
    env::VarError,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
const SENDER: &str = "pty::local_backend::tests::detached_work::sender_stand_in";
const SERVICE: &str = "codebase-memory-mcp";

fn supported() {
    assert!(
        proc_children_supported().expect("proc access"),
        "kernel lacks /proc children"
    );
}
#[track_caller]
fn until(seconds: u64, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !ready() {
        assert!(Instant::now() < deadline, "deadline exceeded");
        thread::sleep(Duration::from_millis(50));
    }
}
struct Session {
    backend: LocalProcessBackend,
    id: Uuid,
    dir: tempfile::TempDir,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::write(self.dir.path().join("release"), "");
        if let Err(e) = self.backend.kill(self.id) {
            eprintln!("cleanup own PTY: {e:?}");
        }
    }
}
impl Session {
    fn spawn(cmd: &str, script: &str, args: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend();
        let mut spec = spawn_spec(cmd, dir.path());
        spec.args = vec!["-c".into(), script.into()];
        spec.args.extend(args.iter().copied().map(str::to_owned));
        let id = spec.id;
        backend.spawn_sync(spec).expect("spawn own PTY");
        Self { backend, id, dir }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn mark(&self, name: &str) {
        fs::write(self.path(name), "").unwrap();
    }
    #[track_caller]
    fn marker(&self, name: &str) {
        until(5, || {
            assert!(!self.path("err").exists(), "python3 missing");
            self.path(name).exists()
        });
    }
    #[track_caller]
    fn pid(&self, name: &str) -> u32 {
        self.marker(name);
        let mut pid = None;
        until(5, || {
            pid = fs::read_to_string(self.path(name))
                .unwrap()
                .trim()
                .parse()
                .ok();
            pid.is_some()
        });
        pid.unwrap()
    }
    fn probe(&self, q: Option<&WorkQuery>) -> DetachedWork {
        self.backend.detached_work(self.id, q).unwrap()
    }
    #[track_caller]
    fn busy(&self, seconds: u64) {
        until(seconds, || {
            assert!(!self.path("err").exists(), "setsid missing");
            matches!(self.probe(None), DetachedWork::Busy { .. })
        });
    }
    fn stable(&self, q: Option<&WorkQuery>, busy: Option<u32>) {
        for i in 0..5 {
            if i != 0 {
                thread::sleep(Duration::from_millis(100));
            }
            let result = self.probe(q);
            match busy {
                None => assert_eq!(result, DetachedWork::Clear),
                Some(pid) => assert!(
                    matches!(result,DetachedWork::Busy{first,..} if first.pid==pid),
                    "{result:?}"
                ),
            }
        }
    }
}
#[test]
fn same_session_background_work_is_busy() {
    supported();
    Session::spawn("sh", "sleep 30 & wait", &[]).busy(5);
}
#[test]
fn other_session_work_is_busy_until_it_ends() {
    supported();
    let s=Session::spawn("sh",
 "command -v setsid >/dev/null || { echo no-setsid > err; exit 0; }; setsid -w sleep 4 & wait",&[]);
    s.busy(3);
    until(15, || s.probe(None) == DetachedWork::Clear);
}
#[test]
fn a_foreground_command_on_the_session_terminal_is_busy() {
    supported();
    Session::spawn("sh", "sleep 30; :", &[]).busy(5);
}
#[test]
fn a_piped_worker_under_a_tool_process_is_busy() {
    supported();
    let s = Session::spawn(
        "sh",
        r#"command -v python3 >/dev/null || { touch err; exit; }
 python3 -c 'import subprocess
subprocess.Popen(["sleep","30"],stdin=subprocess.PIPE).wait()'; :"#,
        &[],
    );
    until(5, || {
        assert!(!s.path("err").exists(), "python3 missing");
        matches!(s.probe(None), DetachedWork::Busy { count: 2, .. })
    });
}
#[test]
fn direct_workers_and_released_fifo_are_busy() {
    supported();
    for mode in ["pipe", "socket"] {
        let s = Session::spawn(
            "python3",
            r#"import socket,subprocess,sys
a,b=socket.socketpair()
p=subprocess.Popen(["sleep","30"],stdin=a if sys.argv[1]=="socket" else subprocess.PIPE)
open("ready","w").write(str(p.pid))
p.wait()"#,
            &[mode],
        );
        s.stable(None, Some(s.pid("ready")));
    }
    let s = Session::spawn(
        "sh",
        r#"mkfifo fifo
exec 3<>fifo
sleep 30 <fifo 3<&- &
p=$!
exec 3<&-
echo "$p" >ready
wait"#,
        &[],
    );
    s.stable(None, Some(s.pid("ready")));
}
#[test]
fn an_unknown_session_is_clear() {
    supported();
    assert_eq!(
        test_backend().detached_work(Uuid::new_v4(), None),
        Some(DetachedWork::Clear)
    );
}
#[test]
fn pid_missing_is_unknown() {
    supported();
    assert_eq!(
        liveness::detached_work_for_pid(None, None, &Default::default()),
        DetachedWork::Unknown {
            reason: "pid_missing"
        }
    );
}
fn query() -> WorkQuery {
    WorkQuery {
        token: Uuid::new_v4(),
        to: "project:room-10/lead".into(),
        scope: None,
    }
}
fn here(name: &str) -> bool {
    Path::new(name).exists()
}
#[test]
fn sender_stand_in() {
    if !here("standin") {
        return;
    }
    let mut extra = None;
    fs::write("ready", std::process::id().to_string()).unwrap();
    until(30, || {
        if here("worker") && extra.is_none() {
            let child = Command::new("sleep").arg("20").spawn().unwrap();
            fs::write("workerpid", child.id().to_string()).unwrap();
            extra = Some(child);
        }
        here("release")
    });
    if let Some(mut child) = extra {
        let _ = child.kill();
        child.wait().unwrap();
    }
}
fn check_sender(pid: u32, exe: &Path) {
    let p = format!("/proc/{pid}");
    let cmd = fs::read(format!("{p}/cmdline")).unwrap();
    assert!(cmd.split(|b| *b == 0).nth(1) == Some(b"send"));
    assert_eq!(
        executable(Path::new(&format!("{p}/exe"))),
        Some(executable(exe).unwrap())
    );
    assert!(matches!(read_node(pid,None),NodeRead::Node(n) if !matches!(n.state,'Z'|'X')));
}
/// The process sleeps in the system call that waits for a child, as a shell in `wait` does.
fn in_do_wait(pid: u32) -> bool {
    matches!(read_node(pid, None), NodeRead::Node(n) if n.state == 'S')
        && fs::read_to_string(format!("/proc/{pid}/wchan")).is_ok_and(|s| s == "do_wait")
}
/// In the case `fake`, the shell is a copy of `/bin/bash`: same name and behavior, another file.
const LAUNCH: &str = r#"import os,sys,subprocess,time,shutil
exe,case=sys.argv[1:3]
args=sys.argv[3:]
open("standin","w").close()
if case in ("wait","compute","fake"):
    shell="/bin/bash"
    if case=="fake":
        os.mkdir("copy")
        shell=shutil.copy(shell,"copy/bash")
    tail='wait "$!"'
    if case=="compute":
        tail='echo x > computing; while [[ ! -f release ]]; do ((i++)); done; wait'
    p=subprocess.Popen([shell,"-c",'"$@" & '+tail,"bash",exe,*args])
    open("parent","w").write(str(p.pid))
elif case=="python":
    p=subprocess.Popen([sys.executable,"-c",'''import sys,subprocess
p=subprocess.Popen(sys.argv[1:])
while p.poll() is None: pass''',exe,*args])
    open("parent","w").write(str(p.pid))
else:
    p=subprocess.Popen([exe,*args])
if case=="parallel":
    while not os.path.exists("more"): time.sleep(.02)
    os.mkdir("other")
    open("other/standin","w").close()
    other=args.copy()
    other[other.index("--to")+1]="elsewhere"
    x=subprocess.Popen([exe,*other],cwd="other")
    y=subprocess.Popen(["sleep","20"])
    open("sleep","w").write(str(y.pid))
    while not os.path.exists("finish"): time.sleep(.02)
    y.terminate(); y.wait()
    open("other/release","w").close()
    x.wait()
    open("done","w").close()
p.wait()
"#;

#[test]
fn a_waiting_sender_alone_is_clear_and_parallel_work_is_busy() {
    supported();
    let exe = std::env::current_exe().unwrap();
    let q = query();
    for case in [
        "parallel",
        "direct",
        "wait",
        "compute",
        "python",
        "fake",
        "--command=x",
        "--get-output",
        "--pty-input=x",
    ] {
        let token = q.token.to_string();
        let mut args = vec![
            exe.to_str().unwrap(),
            case,
            "send",
            "--exact",
            SENDER,
            "--test-threads=1",
            "--",
            "--token",
            &token,
            "--to",
            &q.to,
            "--send",
            "f.md",
            "--root",
            "/tmp",
        ];
        if case.starts_with("--") {
            args.push(case);
        }
        let s = Session::spawn("python3", LAUNCH, &args);
        let pid = s.pid("ready");
        check_sender(pid, &exe);
        match case {
            "parallel" => {
                s.stable(Some(&q), None);
                s.stable(None, Some(pid));
                s.stable(Some(&query()), Some(pid));
                let mut other = q.clone();
                other.to = "other".into();
                s.stable(Some(&other), Some(pid));
                s.mark("more");
                let other = s.pid("other/ready");
                let sleep = s.pid("sleep");
                check_sender(other, &exe);
                s.stable(Some(&q), Some(other.min(sleep)));
                assert!(matches!(
                    s.probe(Some(&q)),
                    DetachedWork::Busy { count: 2, .. }
                ));
                s.mark("finish");
                s.marker("done");
                s.stable(Some(&q), None);
            }
            "direct" => s.stable(Some(&q), None),
            "wait" | "compute" | "fake" | "python" => {
                let parent = s.pid("parent");
                if case == "compute" {
                    s.marker("computing");
                }
                if matches!(case, "wait" | "fake") {
                    until(5, || in_do_wait(parent));
                }
                for pass in 0..2 {
                    let NodeRead::Node(n) = read_node(parent, None) else {
                        panic!("parent missing")
                    };
                    assert_eq!(n.children, [pid]);
                    if case == "wait" {
                        assert!(n.waiting, "expected S and do_wait");
                    }
                    if case == "fake" {
                        assert!(!n.waiting, "a copy of bash is not bash");
                    }
                    if pass == 0 {
                        s.stable(Some(&q), (case != "wait").then_some(parent));
                    }
                }
            }
            _ => s.stable(Some(&q), Some(pid)),
        }
        check_sender(pid, &exe);
        s.mark("release");
        until(5, || !Path::new(&format!("/proc/{pid}")).exists());
    }
}
fn scope(dir: &Path) -> ServiceScope {
    ServiceScope {
        project: dir.display().to_string(),
        team: "qa".into(),
        agent: dir.join("agent").display().to_string(),
        coding_agent: "codex".into(),
        helper_patterns: Vec::new(),
    }
}
fn rule(scope: &ServiceScope, exe: &Path) -> Value {
    json!({"project":scope.project,"team":scope.team,"agent":scope.agent,
 "codingAgent":scope.coding_agent,"service":SERVICE,"exe":exe,"effect":"allow"})
}
#[test]
fn strict_service_rules() {
    supported();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SERVICE);
    fs::create_dir(dir.path().join("agent")).unwrap();
    fs::copy("/bin/true", &path).unwrap();
    let scope = scope(dir.path());
    let allow = rule(&scope, &path);
    let allowed = |variable: Result<String, VarError>, scope: Option<&ServiceScope>| {
        !liveness::approvals(variable, scope)
            .services
            .allowed
            .is_empty()
    };
    let valid = |raw: &str| allowed(Ok(raw.into()), Some(&scope));
    let ok = |rules: Value| valid(&rules.to_string());
    assert!(ok(json!([allow])));
    assert!(!allowed(Err(VarError::NotPresent), Some(&scope)));
    assert!(!allowed(Ok(json!([allow]).to_string()), None));
    for k in ["team", "agent", "codingAgent"] {
        let mut x = allow.clone();
        x.as_object_mut().unwrap().remove(k);
        assert!(ok(json!([x])));
        x[k] = json!("different");
        assert!(!ok(json!([x])));
    }
    let mut deny = allow.clone();
    deny["effect"] = json!("deny");
    assert!(!ok(json!([allow, deny])));
    assert!(!ok(json!([deny, allow])));
    for (key, value) in [
        ("extra", "x"),
        ("project", ""),
        ("project", "/tmp/../tmp"),
        ("codingAgent", "*"),
        ("team", " "),
        ("effect", "bad"),
        ("exe", "relative"),
        ("service", "node"),
        ("service", "codebase-memory"),
        ("service", "codex-code-mode"),
    ] {
        let mut bad = allow.clone();
        bad[key] = json!(value);
        assert!(!ok(json!([allow, bad])));
    }
    for k in [
        "team",
        "project",
        "agent",
        "codingAgent",
        "service",
        "exe",
        "effect",
    ] {
        let mut x = allow.clone();
        x[k] = Value::Null;
        assert!(!ok(json!([allow, x])));
    }
    let raw = json!([allow]).to_string();
    for bad in [
        "",
        "[]",
        "[",
        "{}",
        &raw.replacen('{', "{\"team\":\"qa\",", 1),
        &format!("{raw}{}", " ".repeat(65536)),
    ] {
        assert!(!valid(bad));
    }
    assert!(!ok(Value::Array(vec![allow.clone(); 129])));
    let mut homonym = scope.clone();
    homonym.project = format!("/different{}", scope.project);
    assert!(!allowed(Ok(raw), Some(&homonym)));
}
#[test]
fn a_deny_or_an_invalid_variable_beats_a_helper_pattern() {
    supported();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SERVICE);
    fs::create_dir(dir.path().join("agent")).unwrap();
    fs::copy("/bin/true", &path).unwrap();
    let id = executable(&path).unwrap();
    let mut scope = scope(dir.path());
    scope.helper_patterns = vec![SERVICE.into()];
    let mut deny = rule(&scope, &path);
    deny["effect"] = json!("deny");
    let mut other_team = deny.clone();
    other_team["team"] = json!("else");
    let mut missing = deny.clone();
    missing["exe"] = json!(dir.path().join("missing").join(SERVICE));
    let set = |rules: Value| Ok(rules.to_string());
    for (case, variable, expected) in [
        ("absent", Err(VarError::NotPresent), true),
        ("blank", Ok(" ".into()), true),
        ("other team", set(json!([other_team])), true),
        ("deny", set(json!([deny])), false),
        ("deny and missing", set(json!([deny, missing])), false),
        ("missing", set(json!([missing])), false),
        ("not JSON", Ok("[".into()), false),
        (
            "not UTF-8",
            Err(VarError::NotUnicode(OsString::from("x"))),
            false,
        ),
        (
            "over 64 KiB",
            Ok(format!("{}{}", json!([other_team]), " ".repeat(65536))),
            false,
        ),
        (
            "over 128 rules",
            set(Value::Array(vec![other_team.clone(); 129])),
            false,
        ),
    ] {
        let approvals = liveness::approvals(variable, Some(&scope));
        assert_eq!(approvals.allows(&path, id), expected, "{case}");
    }
}
/// What the service and the helper do. They are a copy of `/bin/bash` (1.2 MB) with another
/// name, not of this test binary (1.4 GB). `read` waits on the peer and starts no process.
const STAND_IN: &str = r#"echo $$ > ready
while [[ ! -f release ]]; do
  if [[ -f worker && -z $child ]]; then sleep 20 & child=$!; echo "$child" > workerpid; fi
  read -r -t 0.05
done
if [[ -n $child ]]; then kill "$child"; wait "$child"; fi
exit 0"#;
const SERVER: &str = r#"import subprocess,sys,socket,time,os
a,b=socket.socketpair()
x,y=socket.socketpair()
p=subprocess.Popen([sys.argv[1],"-c",sys.argv[2]],
    stdin=a if sys.argv[3]=="socket" else subprocess.PIPE)
a.close()
while not os.path.exists("ready"): time.sleep(.01)
if sys.argv[3]=="socket":
    while not os.path.exists("disconnect"): time.sleep(.01)
    b.close()
    open("closed","w").close()
p.wait()"#;
#[test]
fn approved_services() {
    supported();
    if let Ok(home) = std::env::var("AC_TEST_SERVICE_DIR") {
        let dir = Path::new(&home);
        assert_eq!(
            fs::read_to_string(dir.join("owner")).unwrap(),
            std::env::var("AC_TEST_SERVICE_OWNER").unwrap()
        );
        let path = dir.join(SERVICE);
        let mut q = query();
        q.scope = Some(scope(dir));
        for mode in ["socket", "pipe", "replacement"] {
            let s = Session::spawn("python3", SERVER, &[path.to_str().unwrap(), STAND_IN, mode]);
            let pid = s.pid("ready");
            s.stable(Some(&q), None);
            let mut other = q.clone();
            other.scope.as_mut().unwrap().team = "else".into();
            s.stable(Some(&other), Some(pid));
            s.stable(None, Some(pid));
            match mode {
                "socket" => {
                    s.mark("disconnect");
                    s.marker("closed");
                    s.stable(Some(&q), Some(pid));
                }
                "pipe" => {
                    s.mark("worker");
                    s.stable(Some(&q), Some(s.pid("workerpid")));
                }
                _ => {
                    fs::rename(&path, dir.join("old")).unwrap();
                    fs::copy("/bin/true", &path).unwrap();
                    s.stable(Some(&q), Some(pid));
                }
            }
            s.mark("release");
            until(5, || !Path::new(&format!("/proc/{pid}")).exists());
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SERVICE);
    fs::create_dir(dir.path().join("agent")).unwrap();
    fs::copy("/bin/bash", &path).unwrap();
    let rule = rule(&scope(dir.path()), &path);
    let owner = Uuid::new_v4().to_string();
    fs::write(dir.path().join("owner"), &owner).unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .env("AC_TEST_SERVICE_OWNER", owner)
        .args([
            "--exact",
            "pty::local_backend::tests::detached_work::approved_services",
            "--nocapture",
        ])
        .env("AC_TEST_SERVICE_DIR", dir.path())
        .env("AC_RESPONSE_CLOSE_SERVICES", json!([rule]).to_string())
        .status()
        .unwrap();
    assert!(
        result.success(),
        "required socket peer or FIFO proof unavailable"
    );
}
#[test]
fn a_configured_helper_is_ignored_only_while_it_is_an_idle_attached_child() {
    supported();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("acme-helper");
    fs::copy("/bin/bash", &path).unwrap();
    let with = |patterns: &[&str]| {
        let mut scope = scope(dir.path());
        scope.helper_patterns = patterns.iter().map(|p| p.to_string()).collect();
        WorkQuery {
            scope: Some(scope),
            ..query()
        }
    };
    let q = with(&["(", "acme-.*"]);
    for mode in ["socket", "pipe", "replacement"] {
        let s = Session::spawn("python3", SERVER, &[path.to_str().unwrap(), STAND_IN, mode]);
        let pid = s.pid("ready");
        s.stable(Some(&q), None);
        for patterns in [&[][..], &["acme"], &[SERVICE], &["("]] {
            s.stable(Some(&with(patterns)), Some(pid));
        }
        match mode {
            "socket" => {
                s.mark("disconnect");
                s.marker("closed");
                s.stable(Some(&q), Some(pid));
            }
            "pipe" => {
                s.mark("worker");
                s.stable(Some(&q), Some(s.pid("workerpid")));
            }
            _ => {
                // Not renamed: `/proc/<pid>/exe` must still match `acme-.*`, so that only the
                // check of the file on disk can block.
                fs::remove_file(&path).unwrap();
                fs::copy("/bin/true", &path).unwrap();
                s.stable(Some(&q), Some(pid));
            }
        }
        s.mark("release");
        until(5, || !Path::new(&format!("/proc/{pid}")).exists());
    }
}
