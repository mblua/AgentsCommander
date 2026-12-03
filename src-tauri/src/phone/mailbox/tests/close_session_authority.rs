//! #5335 P01: close-session authority through the full mailbox path.
//! Every denial checks the exact rejection reason, no destroy call, the seeded sessions still
//! listed and no response JSON. Every test then closes one intended session in the same fixture.

use super::*;

const TARGET: &str = "proj-a:wg-1-dev-team/dev-rust";
const LEAD: &str = "proj-a:wg-1-dev-team/tech-lead";
const DEV_TS: &str = "proj-a:wg-1-dev-team/dev-ts";
const OUTSIDER: &str = "proj-a:wg-1-dev-team/outsider";
const WG2_RUST: &str = "proj-a:wg-2-dev-team/dev-rust";
const WG2_LEAD: &str = "proj-a:wg-2-dev-team/tech-lead";
const WORKER: &str = "proj-a:wg-1-other/worker";
const B_RUST: &str = "proj-b:wg-1-dev-team/dev-rust";
const ROOT: &str = crate::config::root_agent::ROOT_AGENT_SENDER;
const TEMP_ROOM: &str = "agentscommander://temp-room/tr01";
const ROOT_RULE: &str =
    "authorization denied: the Root Agent can close only room agents in registered projects";
const ORCHESTRATOR_RULE: &str = concat!(
    "authorization denied: only an orchestrator can close subagents ",
    "of its own team in its own room",
);
const NEEDS_TOKEN: &str = "close-session requires a session token";

fn ambiguous() -> String {
    "close-session rejected: project name 'proj-a' is ambiguous because more than one known \
     project uses it; no session was closed"
        .to_string()
}

fn unlocatable(cwd: &str) -> String {
    format!(
        "close-session rejected: cannot find the project of the listed session at '{cwd}', \
         which counts for project name 'proj-a'; no session was closed"
    )
}

fn root_name() -> String {
    crate::config::teams::agent_fqn_from_path(&crate::config::root_agent::root_agent_dir().unwrap())
}

/// Creates the origin folder and the replica folder with its identity.
fn replica(project: &Path, room: &str, agent: &str) -> PathBuf {
    let ac = project.join(".ac");
    std::fs::create_dir_all(ac.join(format!("_agent_{agent}"))).unwrap();
    let cwd = ac.join(room).join(format!("__agent_{agent}"));
    std::fs::create_dir_all(&cwd).unwrap();
    let identity = format!(r#"{{"identity":"../../_agent_{agent}"}}"#);
    std::fs::write(cwd.join("config.json"), identity).unwrap();
    cwd
}

fn team(project: &Path, name: &str, agents: &[&str], coordinator: &str) {
    let dir = project.join(".ac").join(format!("_team_{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let refs: Vec<String> = agents
        .iter()
        .map(|a| format!("\"../_agent_{a}\""))
        .collect();
    let config = format!(
        r#"{{"agents":[{}],"coordinator":"../_agent_{coordinator}"}}"#,
        refs.join(",")
    );
    std::fs::write(dir.join("config.json"), config).unwrap();
}

/// The fixture's `proj-a` layout: rooms, agents, identities and both teams.
fn build_project(project: &Path) {
    for agent in ["tech-lead", "dev-rust", "dev-ts", "outsider"] {
        replica(project, "wg-1-dev-team", agent);
    }
    for agent in ["tech-lead", "dev-rust"] {
        replica(project, "wg-2-dev-team", agent);
    }
    replica(project, "wg-1-other", "worker");
    team(
        project,
        "dev-team",
        &["dev-rust", "dev-ts", "tech-lead"],
        "tech-lead",
    );
    team(project, "other", &["worker"], "worker");
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A change applied to a request before it is written.
type MessageEdit = fn(&mut OutboxMessage);

/// The outbox owner, its `from` and its token.
#[derive(Clone)]
struct Caller {
    cwd: PathBuf,
    from: String,
    token: Option<String>,
}

/// One processed request and the files it may have produced.
struct Sent {
    outbox: PathBuf,
    id: String,
    rid: String,
    label: String,
}

impl Sent {
    fn response(&self) -> PathBuf {
        self.outbox
            .parent()
            .unwrap()
            .join("responses")
            .join(format!("{}.json", self.rid))
    }

    /// Removes only this request's own artifacts (Root's folder is shared).
    fn cleanup(&self) {
        let id = &self.id;
        for file in [
            format!("{id}.json"),
            format!("delivered/{id}.json"),
            format!("rejected/{id}.json"),
            format!("rejected/{id}.reason.txt"),
        ] {
            let _ = std::fs::remove_file(self.outbox.join(file));
        }
        let _ = std::fs::remove_file(self.response());
    }
}

struct World {
    fixture: MailboxFixture,
    root: PathBuf,
    hooks: MailboxTestHooks,
    poller: MailboxPoller,
}

impl World {
    fn new() -> Self {
        let fixture = make_mailbox_fixture();
        let root = fixture.sender_cwd.ancestors().nth(4).unwrap().to_path_buf();
        build_project(&root.join("proj-a"));
        let proj_b = root.join("proj-b");
        replica(&proj_b, "wg-1-dev-team", "dev-rust");
        team(&proj_b, "dev-team", &["dev-rust"], "tech-lead");
        let hooks = MailboxTestHooks::default();
        let poller = MailboxPoller::new_with_test_hooks(hooks.clone());
        Self {
            fixture,
            root,
            hooks,
            poller,
        }
    }

    fn other(&self) -> PathBuf {
        self.root.join("other")
    }

    /// Replica folder of `fqn` under `base` (the fixture root or another parent).
    fn cwd_in(base: &Path, fqn: &str) -> PathBuf {
        let (project, local) = fqn.split_once(':').unwrap();
        let (room, agent) = local.split_once('/').unwrap();
        base.join(project)
            .join(".ac")
            .join(room)
            .join(format!("__agent_{agent}"))
    }

    fn cwd(&self, fqn: &str) -> PathBuf {
        Self::cwd_in(&self.root, fqn)
    }

    async fn manager(&self) -> SessionManager {
        let app = self.fixture.app.handle();
        let sessions = app.state::<Arc<tokio::sync::RwLock<SessionManager>>>();
        let manager = sessions.read().await.clone();
        manager
    }

    async fn seed(&self, cwd: &Path) -> (Uuid, String) {
        let (id, token) = seed_raise_hand_session(
            self.fixture.app.handle(),
            cwd,
            false,
            SessionStatus::Running,
        )
        .await;
        (id, token.to_string())
    }

    async fn seed_fqn(&self, fqn: &str) -> Uuid {
        self.seed(&self.cwd(fqn)).await.0
    }

    async fn caller(&self, fqn: &str) -> (Caller, Uuid) {
        let cwd = self.cwd(fqn);
        let (id, token) = self.seed(&cwd).await;
        let caller = Caller {
            cwd,
            from: fqn.into(),
            token: Some(token),
        };
        (caller, id)
    }

    async fn root_caller(&self) -> (Caller, Uuid) {
        let cwd = PathBuf::from(crate::config::root_agent::root_agent_dir().unwrap());
        std::fs::create_dir_all(&cwd).unwrap();
        let (id, token) = self.seed(&cwd).await;
        self.manager().await.set_is_root_agent(id, true).await;
        let caller = Caller {
            cwd,
            from: ROOT.into(),
            token: Some(token),
        };
        (caller, id)
    }

    async fn present(&self, id: Uuid) -> bool {
        self.manager().await.get_session(id).await.is_some()
    }

    async fn remove(&self, id: Uuid) {
        self.manager().await.destroy_session(id).await.unwrap();
    }

    async fn settings(&self, edit: impl FnOnce(&mut AppSettings)) {
        let app = self.fixture.app.handle();
        let state = app.state::<crate::config::settings::SettingsState>();
        edit(&mut *state.write().await);
    }

    async fn register(&self, path: &Path) {
        let path = path_text(path);
        self.settings(|s| s.project_paths.push(path)).await;
    }

    async fn unregister(&self, path: &Path) {
        let path = path_text(path);
        self.settings(|s| s.project_paths.retain(|p| *p != path))
            .await;
    }

    /// Writes one close-session request in the caller's outbox and processes it.
    async fn send_with(
        &self,
        caller: &Caller,
        to: &str,
        target: &str,
        edit: impl FnOnce(&mut OutboxMessage),
    ) -> Sent {
        let rid = Uuid::new_v4().to_string();
        let mut msg = wake_message_to_target();
        msg.id = format!("csa-{rid}");
        msg.request_id = Some(rid.clone());
        msg.from = caller.from.clone();
        msg.to = to.into();
        msg.token = caller.token.clone();
        msg.action = Some("close-session".into());
        msg.target = Some(target.into());
        msg.force = Some(true);
        msg.timeout_secs = Some(0);
        edit(&mut msg);
        let outbox = caller
            .cwd
            .join(crate::config::agent_local_dir_name())
            .join("outbox");
        std::fs::create_dir_all(&outbox).unwrap();
        let path = outbox.join(format!("{}.json", msg.id));
        std::fs::write(&path, serde_json::to_vec(&msg).unwrap()).unwrap();
        self.poller
            .process_message(self.fixture.app.handle(), &path, OutboxOrigin::Replica)
            .await
            .unwrap();
        let label = format!("{} -> {target} (to {to})", caller.from);
        Sent {
            outbox,
            id: msg.id,
            rid,
            label,
        }
    }

    async fn send(&self, caller: &Caller, to: &str, target: &str) -> Sent {
        self.send_with(caller, to, target, |_| {}).await
    }

    /// The shared denial assertion.
    async fn assert_denied(&self, sent: &Sent, reason: &str, kept: &[Uuid]) {
        let label = &sent.label;
        // Destroy calls first, so a wrongful close names the closed session.
        let calls = self.hooks.destroy_calls.lock().unwrap().clone();
        assert_eq!(calls, Vec::<Uuid>::new(), "{label}: kept {kept:?}");
        let file = sent.outbox.join(format!("rejected/{}.reason.txt", sent.id));
        let written = std::fs::read_to_string(&file).unwrap_or_default();
        assert_eq!(written, reason, "{label}");
        for id in kept {
            assert!(self.present(*id).await, "{label}: session {id} must remain");
        }
        assert!(!sent.response().exists(), "{label}: no response JSON");
        sent.cleanup();
    }

    async fn deny(&self, caller: &Caller, to: &str, target: &str, reason: &str, kept: &[Uuid]) {
        let sent = self.send(caller, to, target).await;
        self.assert_denied(&sent, reason, kept).await;
    }

    async fn assert_closed(&self, sent: &Sent, closed: &[Uuid]) {
        let label = &sent.label;
        let mut calls = std::mem::take(&mut *self.hooks.destroy_calls.lock().unwrap());
        let mut expected = closed.to_vec();
        calls.sort();
        expected.sort();
        assert_eq!(calls, expected, "{label}");
        let response = std::fs::read_to_string(sent.response()).unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["status"], "closed", "{label}");
        for id in closed {
            assert!(
                !self.present(*id).await,
                "{label}: session {id} must be closed"
            );
        }
        sent.cleanup();
    }

    async fn allow(&self, caller: &Caller, to: &str, target: &str, closed: Uuid) {
        let sent = self.send(caller, to, target).await;
        self.assert_closed(&sent, &[closed]).await;
    }
}

#[tokio::test]
async fn root_closes_subagent_and_orchestrator() {
    let w = World::new();
    let (root, _) = w.root_caller().await;
    for fqn in [WG2_RUST, B_RUST, WG2_LEAD] {
        let id = w.seed_fqn(fqn).await;
        w.allow(&root, fqn, fqn, id).await;
    }
}

#[tokio::test]
async fn root_cannot_target_itself_or_non_rooms() {
    let w = World::new();
    let (root, root_id) = w.root_caller().await;
    let root_name = root_name();
    for target in [
        root_name.as_str(),
        ROOT,
        TEMP_ROOM,
        "proj-a/dev-rust",
        "dev-rust",
    ] {
        w.deny(&root, LEAD, target, ROOT_RULE, &[root_id]).await;
    }
    let id = w.seed_fqn(TARGET).await;
    w.allow(&root, LEAD, TARGET, id).await;
}

#[tokio::test]
async fn forged_root_is_rejected() {
    let w = World::new();
    let (root, _) = w.root_caller().await;
    let (lead, _) = w.caller(LEAD).await;
    let target = w.seed_fqn(WG2_RUST).await;
    let tokenless = Caller {
        token: None,
        ..root.clone()
    };
    let reason = "Root Agent sender requires the live root session token";
    w.deny(&tokenless, LEAD, WG2_RUST, reason, &[target]).await;
    let borrowed = Caller {
        token: lead.token.clone(),
        ..root.clone()
    };
    let reason = format!("Token-root mismatch: session is '{LEAD}' but message claims '{ROOT}'");
    w.deny(&borrowed, WG2_RUST, WG2_RUST, &reason, &[target])
        .await;
    let claimed = Caller {
        from: ROOT.into(),
        ..lead.clone()
    };
    let reason =
        format!("Outbox-sender mismatch: outbox belongs to '{LEAD}' but message claims '{ROOT}'");
    w.deny(&claimed, WG2_RUST, WG2_RUST, &reason, &[target])
        .await;
    let unknown = Caller {
        token: Some(Uuid::new_v4().to_string()),
        ..root.clone()
    };
    let reason = "Invalid session token. Env-only credentials cannot be refreshed into a live \
                  process; restart or respawn the sender session.";
    w.deny(&unknown, WG2_RUST, WG2_RUST, reason, &[target])
        .await;
    w.allow(&root, WG2_RUST, WG2_RUST, target).await;
}

#[tokio::test]
async fn root_other_limits_are_unchanged() {
    let w = World::new();
    let (root, _) = w.root_caller().await;
    let target = w.seed_fqn(TARGET).await;
    let cases: [(&str, MessageEdit, &str); 4] = [
        (
            LEAD,
            |m| m.action = Some("unknown-action".into()),
            "Root Agent messages must use --send; action messages are not allowed",
        ),
        (
            LEAD,
            |m| m.command = Some("clear".into()),
            "Root Agent messages must use --send; remote commands are not allowed",
        ),
        (
            LEAD,
            |m| (m.action, m.target) = (None, None),
            "Root Agent messages must be canonical file notifications",
        ),
        (
            TARGET,
            |m| (m.action, m.target) = (None, None),
            "Root Agent can only message verified Room orchestrator replicas",
        ),
    ];
    for (to, edit, reason) in cases {
        let sent = w.send_with(&root, to, TARGET, edit).await;
        w.assert_denied(&sent, reason, &[target]).await;
    }
    w.allow(&root, LEAD, TARGET, target).await;
}

#[tokio::test]
async fn orchestrator_is_limited_to_its_room_subagents() {
    let w = World::new();
    let (lead, lead_id) = w.caller(LEAD).await;
    let (_, root_id) = w.root_caller().await;
    let own = w.seed_fqn(TARGET).await;
    let mut kept = vec![lead_id, root_id, own];
    for fqn in [WG2_RUST, WG2_LEAD, WORKER, B_RUST, OUTSIDER] {
        kept.push(w.seed_fqn(fqn).await);
    }
    let root_name = root_name();
    let targets = [
        WG2_RUST,
        WG2_LEAD,
        LEAD,
        WORKER,
        B_RUST,
        OUTSIDER,
        ROOT,
        root_name.as_str(),
    ];
    for target in targets {
        for to in [target, TARGET] {
            w.deny(&lead, to, target, ORCHESTRATOR_RULE, &kept).await;
        }
    }
    w.allow(&lead, TARGET, TARGET, own).await;
}

#[tokio::test]
async fn close_requires_orchestrator_and_token() {
    let w = World::new();
    let (rust, rust_id) = w.caller(TARGET).await;
    let (lead, lead_id) = w.caller(LEAD).await;
    let ts = w.seed_fqn(DEV_TS).await;
    w.deny(&rust, DEV_TS, DEV_TS, ORCHESTRATOR_RULE, &[ts])
        .await;
    w.deny(&rust, LEAD, LEAD, ORCHESTRATOR_RULE, &[lead_id])
        .await;
    let tokenless = Caller {
        token: None,
        ..lead.clone()
    };
    w.deny(&tokenless, TARGET, TARGET, NEEDS_TOKEN, &[rust_id])
        .await;
    w.allow(&lead, TARGET, TARGET, rust_id).await;
}

#[tokio::test]
async fn ambiguous_project_closes_nothing() {
    let w = World::new();
    build_project(&w.other().join("proj-a"));
    w.register(&w.other()).await;
    let (root, _) = w.root_caller().await;
    let (lead, _) = w.caller(LEAD).await;
    let here = w.seed_fqn(TARGET).await;
    let there = w.seed(&World::cwd_in(&w.other(), TARGET)).await.0;
    let reason = ambiguous();
    for caller in [&root, &lead] {
        for to in [TARGET, B_RUST] {
            w.deny(caller, to, TARGET, &reason, &[here, there]).await;
        }
    }
    w.unregister(&w.other()).await;
    for caller in [&root, &lead] {
        w.deny(caller, TARGET, TARGET, &reason, &[here, there])
            .await;
    }
    w.manager().await.mark_exited(there, 0).await;
    for caller in [&root, &lead] {
        w.deny(caller, TARGET, TARGET, &reason, &[here, there])
            .await;
    }
    w.remove(there).await;
    let archived = path_text(&w.other());
    w.settings(|s| s.archived_project_paths = vec![archived])
        .await;
    w.allow(&root, TARGET, TARGET, here).await;
    let again = w.seed_fqn(TARGET).await;
    w.allow(&lead, TARGET, TARGET, again).await;
}

#[tokio::test]
async fn ambiguous_project_gives_no_authority() {
    let w = World::new();
    team(
        &w.other().join("proj-a"),
        "dev-team",
        &["tech-lead"],
        "dev-rust",
    );
    w.register(&w.other()).await;
    let (rust, rust_id) = w.caller(TARGET).await;
    let (lead, lead_id) = w.caller(LEAD).await;
    w.deny(&rust, LEAD, LEAD, &ambiguous(), &[lead_id]).await;
    w.unregister(&w.other()).await;
    w.deny(&rust, LEAD, LEAD, ORCHESTRATOR_RULE, &[lead_id])
        .await;
    w.allow(&lead, TARGET, TARGET, rust_id).await;
}

#[tokio::test]
async fn unlocatable_session_closes_nothing() {
    let w = World::new();
    w.register(&w.root.join("missing/proj-a")).await;
    let gone = w
        .root
        .join("gone/proj-a/.ac/wg-1-dev-team/__agent_dev-rust");
    let gone_id = w.seed(&gone).await.0;
    let (root, _) = w.root_caller().await;
    let (lead, _) = w.caller(LEAD).await;
    let here = w.seed_fqn(TARGET).await;
    let reason = unlocatable(&path_text(&gone));
    for caller in [&root, &lead] {
        w.deny(caller, TARGET, TARGET, &reason, &[here, gone_id])
            .await;
    }
    w.remove(gone_id).await;
    w.allow(&root, TARGET, TARGET, here).await;
    let ts = w.seed_fqn(DEV_TS).await;
    w.allow(&lead, DEV_TS, DEV_TS, ts).await;
}

#[tokio::test]
async fn restored_duplicate_is_rejected() {
    let w = World::new();
    replica(&w.other().join("proj-a"), "wg-1-dev-team", "dev-rust");
    let restore = w
        .fixture
        .app
        .handle()
        .state::<Arc<crate::RestoreInProgress>>()
        .inner()
        .clone();
    let (root, _) = w.root_caller().await;
    let restored_at = |cwd: PathBuf| {
        let restore = restore.clone();
        let w = &w;
        async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let id = w.seed(&cwd).await.0;
            restore.0.store(false, Ordering::SeqCst);
            id
        }
    };
    restore.0.store(true, Ordering::SeqCst);
    let late = restored_at(World::cwd_in(&w.other(), TARGET));
    let (sent, there) = tokio::join!(w.send(&root, TARGET, TARGET), late);
    w.assert_denied(&sent, &ambiguous(), &[there]).await;
    w.remove(there).await;
    restore.0.store(true, Ordering::SeqCst);
    let late = restored_at(w.cwd(TARGET));
    let (sent, here) = tokio::join!(w.send(&root, TARGET, TARGET), late);
    w.assert_closed(&sent, &[here]).await;
}

#[tokio::test]
async fn listed_sender_project_counts() {
    let w = World::new();
    let stray_cwd = replica(&w.other().join("proj-a"), "wg-1-dev-team", "tech-lead");
    let (stray_id, token) = w.seed(&stray_cwd).await;
    let stray = Caller {
        cwd: stray_cwd,
        from: LEAD.into(),
        token: Some(token),
    };
    let target = w.seed_fqn(TARGET).await;
    w.deny(&stray, TARGET, TARGET, &ambiguous(), &[target])
        .await;
    w.remove(stray_id).await;
    let (lead, _) = w.caller(LEAD).await;
    w.allow(&lead, TARGET, TARGET, target).await;
}

#[tokio::test]
async fn master_close_behavior_is_unchanged() {
    let w = World::new();
    build_project(&w.other().join("proj-a"));
    w.register(&w.other()).await;
    let here = w.seed_fqn(TARGET).await;
    let there = w.seed(&World::cwd_in(&w.other(), TARGET)).await.0;
    let master = |cwd: PathBuf, from: &str| Caller {
        cwd,
        from: from.into(),
        token: Some(MAILBOX_MASTER_TOKEN.into()),
    };
    let sent = w.send(&master(w.cwd(LEAD), LEAD), TARGET, TARGET).await;
    w.assert_closed(&sent, &[here, there]).await;
    let lead = w.seed_fqn(WG2_LEAD).await;
    w.allow(&master(w.cwd(TARGET), TARGET), WG2_LEAD, WG2_LEAD, lead)
        .await;
    let root_cwd = PathBuf::from(crate::config::root_agent::root_agent_dir().unwrap());
    std::fs::create_dir_all(&root_cwd).unwrap();
    let kept = w.seed_fqn(TARGET).await;
    let reason = "Root Agent messages must use --send; action messages are not allowed";
    w.deny(&master(root_cwd, ROOT), LEAD, TARGET, reason, &[kept])
        .await;
}
