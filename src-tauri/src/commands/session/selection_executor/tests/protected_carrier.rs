//! Protected carrier provisioning and retirement fixture.

mod blocker_notice;
mod cleanup;
mod closing;
mod poll;
mod recovery;
mod work_veto;

use super::native_fixture::NativeFixture;
use crate::pty::manager::{ResponseCloseState, ResponseRouteIdentity};
use crate::resource_monitor::ResourceMonitorState;
pub(crate) use poll::response_close_case;
use poll::{PollLog, PollLogger};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Manager;
use uuid::Uuid;

pub(crate) struct ProtectedFixture {
    pub(crate) native: NativeFixture,
    pub(crate) route: crate::config::teams::VerifiedPtyInputRoute,
    pub(crate) carrier: crate::config::sessions_persistence::PublishedCarrier,
    pub(crate) sender: Uuid,
    pub(crate) parent_source: Option<Uuid>,
}
impl ProtectedFixture {
    pub(crate) async fn new(with_parent: bool) -> Self {
        Self::new_inner(with_parent, Arc::new(ResourceMonitorState::new()), false).await
    }
    pub(crate) async fn new_codex() -> Self {
        Self::new_inner(false, Arc::new(ResourceMonitorState::new()), true).await
    }
    pub(crate) async fn new_with_monitor(
        with_parent: bool,
        monitor: Arc<ResourceMonitorState>,
    ) -> Self {
        Self::new_inner(with_parent, monitor, false).await
    }
    async fn new_inner(
        with_parent: bool,
        monitor: Arc<ResourceMonitorState>,
        codex_member: bool,
    ) -> Self {
        let name = std::env::var("AC_P17_CARRIER_CHILD").unwrap();
        isolated_identity(&name);
        let mut f = NativeFixture::build_with_monitor(false, monitor).await;
        let tracker = f.pty.lock().unwrap().response_close_state();
        *f.manager.write().await = crate::session::manager::SessionManager::with_response_close(
            tracker.clone(),
            f.app
                .state::<crate::app_state::AppOwners>()
                .activity
                .clone(),
        );
        assert!(f.app.manage(tracker));
        let project = f.cwd.path().join("proj-a");
        let ac = project.join(".ac");
        let room = ac.join("wg-1-dev-team");
        let sender = room.join("__agent_tech-lead");
        let target = room.join("__agent_dev-rust");
        write_team_layout(&ac, &sender, &target);
        f.coordinator.start(f.app.handle().clone()).unwrap();
        f.coordinator.submit_restore_first().await.unwrap().finish();
        f.coordinator.snapshot().await.unwrap();
        let sender_id = f.create_source_at(&sender).await;
        f.source = if codex_member {
            f.create_codex_at(&target).await
        } else {
            f.create_source_at(&target).await
        };
        let parent_source = if with_parent {
            Some(
                tokio::time::timeout(
                    std::time::Duration::from_secs(20),
                    f.create_source_at(target.parent().unwrap()),
                )
                .await
                .expect("unknown parent source creation must complete"),
            )
        } else {
            None
        };
        let project_paths = vec![f.cwd.path().to_string_lossy().into_owned()];
        let route = crate::config::teams::verify_pty_input_route(
            &sender,
            false,
            "proj-a:wg-1-dev-team/dev-rust",
            &project_paths,
        )
        .unwrap();
        let manager = f.manager.read().await.clone();
        prepare_sessions(&f, &manager, sender_id).await;
        let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        let (token, version) = manager
            .with_current_carrier_snapshot(&permit, |current| {
                let row = current.rows.iter().find(|row| row.id == f.source).unwrap();
                (row.token, current.versions[&row.id])
            })
            .await;
        drop(permit);
        let carrier = crate::config::sessions_persistence::persist_initial_carrier(
            &manager,
            crate::config::config_dir().unwrap(),
            project_paths,
            crate::config::sessions_persistence::InitialCarrierIntent::new(
                route.target.canonical_fqn.clone(),
                f.source,
                token,
                version,
                route.target.replica_identity.canonical_path.clone(),
            ),
        )
        .await
        .unwrap()
        .expect("actual initial carrier");
        Self {
            native: f,
            route,
            carrier,
            sender: sender_id,
            parent_source,
        }
    }
}

impl ProtectedFixture {
    pub(crate) async fn prepare_policy(
        &self,
        idle_seconds: u32,
    ) -> (
        ResponseCloseState,
        ResponseRouteIdentity,
        ResponseRouteIdentity,
        Instant,
    ) {
        use crate::pty::manager::ResponseClosePublisher as P;
        let manager = self.native.manager.read().await.clone();
        let tracker = self.native.pty.lock().unwrap().response_close_state();
        let previous = self.native.source;
        let (member, leader) = self.route_identities(&manager, &tracker).await;
        {
            let settings = self
                .native
                .app
                .state::<crate::config::settings::SettingsState>();
            let mut cfg = settings.write().await;
            cfg.response_close_enabled = true;
            cfg.response_close_idle_seconds = idle_seconds;
        }
        let key = reserve_prepare_work(&tracker, &member);
        let past = Instant::now() - Duration::from_secs(120);
        for p in [
            P::Manager,
            P::Pty,
            P::RawOutput,
            P::Detector,
            P::Menu,
            P::Hold,
        ] {
            tracker.bind_publisher(p);
        }
        tracker.mark_work_bootstrapped();
        tracker.try_enable_readiness().unwrap();
        tracker.apply_settings(true, idle_seconds, past);
        // Re-publish the real route identities on the fake Instant timeline
        // before admitting this test's first policy. No retirement is forged.
        for (id, eligible) in [(&member, true), (&leader, false)] {
            tracker.register_route(id.session_id, id.generation, past);
            tracker.publish_manager_row(
                id.session_id,
                id.token,
                id.generation,
                id.carrier_version,
                eligible,
                false,
                past,
            );
            tracker.publish_manager_facts(id.clone(), eligible, false, past);
        }
        tracker.observe_detector(previous, false, past);
        tracker.publish_menu(previous, Some(false), past);
        tracker.publish_hold(previous, None, true, past);
        let context = tracker
            .reserve_policy_candidate(
                member.clone(),
                leader.clone(),
                key,
                "prepare-body".into(),
                past,
            )
            .unwrap();
        tracker.mark_request_submitted(&context, true);
        let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        manager
            .with_current_carrier_snapshot(&permit, |current| {
                crate::config::sessions_persistence::register_published_carrier(
                    &permit,
                    &self.carrier,
                    current,
                    |_| {
                        tracker
                            .register_request(
                                crate::pty::manager::ResponseDeliveryProof {
                                    context,
                                    member: member.clone(),
                                    coordinator: leader.clone(),
                                    published_carrier_version: self.carrier.version,
                                },
                                past,
                            )
                            .ok()
                    },
                )
            })
            .await
            .expect("real current published request registration");
        drop(permit);
        (tracker, member, leader, past)
    }

    pub(crate) fn remember_registration(
        &self,
        tracker: &ResponseCloseState,
        member: ResponseRouteIdentity,
        leader: ResponseRouteIdentity,
    ) {
        let reg = crate::session::selection::ResponseCloseRegistration {
            diagnostic_last_poll_outcome: Arc::new(AtomicU64::new(0)),
            tracker: tracker.clone(),
            member,
            coordinator: leader,
            carrier: self.carrier.clone(),
        };
        assert!(crate::session::selection::remember_response_close_registration(reg));
    }

    pub(crate) async fn retire(&self) {
        let (tracker, member, leader, past) = self.prepare_policy(60).await;
        let context = tracker
            .admit_return(
                &member,
                &leader,
                format!("prepare-return-{}", Uuid::new_v4()),
                "prepare-return-body".into(),
                past,
            )
            .unwrap();
        tracker
            .observe_return_success(crate::pty::manager::ReturnDeliveryProof { context }, past)
            .unwrap();
        self.remember_registration(&tracker, member, leader);
        crate::commands::session::selection_executor::poll_response_close(self.native.app.handle())
            .await;
        self.native.coordinator.snapshot().await.unwrap();
    }

    async fn route_identities(
        &self,
        manager: &crate::session::manager::SessionManager,
        tracker: &ResponseCloseState,
    ) -> (ResponseRouteIdentity, ResponseRouteIdentity) {
        use crate::pty::manager::ResponseRouteIdentity;
        let previous = self.native.source;
        let permit = crate::session::manager::acquire_carrier_mutation_permit().await;
        let identities = manager
            .with_current_carrier_snapshot(&permit, |current| {
                let identity = |id, target| {
                    let row = current.rows.iter().find(|row| row.id == id).unwrap();
                    ResponseRouteIdentity {
                        target,
                        session_id: id,
                        token: row.token,
                        generation: tracker.generation(id).unwrap(),
                        carrier_version: current.versions[&id],
                        backend: row.backend_kind,
                    }
                };
                (
                    identity(previous, self.route.target.canonical_fqn.clone()),
                    identity(self.sender, self.route.sender.canonical_fqn.clone()),
                )
            })
            .await;
        drop(permit);
        identities
    }
}

fn reserve_prepare_work(
    tracker: &crate::pty::manager::ResponseCloseState,
    member: &crate::pty::manager::ResponseRouteIdentity,
) -> String {
    let key = format!("prepare:{}", Uuid::new_v4());
    let mut admission = tracker.reserve_work(&member.target, &key).unwrap();
    admission.accept_durable("prepare-body").unwrap();
    drop(admission);
    key
}

fn write_team_layout(ac: &std::path::Path, sender: &std::path::Path, target: &std::path::Path) {
    let team = ac.join("_team_dev-team");
    for path in [
        sender,
        target,
        team.as_path(),
        ac.join("_agent_tech-lead").as_path(),
        ac.join("_agent_dev-rust").as_path(),
    ] {
        std::fs::create_dir_all(path).unwrap();
    }
    let config = serde_json::json!({
        "agents": ["../_agent_dev-rust", "../_agent_tech-lead"],
        "coordinator": "../_agent_tech-lead"
    });
    std::fs::write(
        team.join("config.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    for (path, origin) in [(sender, "tech-lead"), (target, "dev-rust")] {
        let config = serde_json::json!({ "identity": format!("../../_agent_{origin}") });
        std::fs::write(
            path.join("config.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
    }
}

async fn prepare_sessions(
    f: &NativeFixture,
    manager: &crate::session::manager::SessionManager,
    sender_id: Uuid,
) {
    manager
        .rename_session(sender_id, "coordinator".into())
        .await
        .unwrap();
    manager
        .rename_session(f.source, "member".into())
        .await
        .unwrap();
    manager.set_is_coordinator(sender_id, true).await;
    manager.mark_idle(f.source).await;
    manager
        .set_agent_kind(
            f.source,
            Some(crate::session::profile::CodingAgentKind::Codex),
        )
        .await;
    let settings = f
        .app
        .state::<crate::config::settings::SettingsState>()
        .read()
        .await
        .clone();
    crate::config::settings::save_settings_with_project_paths(&settings).unwrap();
    let written = crate::config::settings::save_settings(&settings).unwrap();
    *f.app
        .state::<crate::config::settings::SettingsState>()
        .write()
        .await = written;
}

fn isolated_identity(name: &str) -> (String, std::path::PathBuf) {
    assert_eq!(std::env::var("AC_P17_CARRIER_CHILD").unwrap(), name);
    let identity = std::env::var("AC_P17_CARRIER_IDENTITY").unwrap();
    let (id, exact) = identity.split_once('\n').unwrap();
    assert!(!Uuid::parse_str(id).unwrap().is_nil());
    assert_eq!(exact, name);
    let config =
        std::path::PathBuf::from(std::env::var("AGENTSCOMMANDER_TEST_CONFIG_DIR").unwrap());
    assert!(config.is_absolute());
    assert_eq!(
        std::path::PathBuf::from(std::env::var("AGENTSCOMMANDER_CONFIG_DIR").unwrap()),
        config
    );
    assert_eq!(crate::config::config_dir().unwrap(), config);
    (identity, config.parent().unwrap().join("completion.txt"))
}

pub(crate) fn complete_isolated(name: &str) {
    let (identity, receipt) = isolated_identity(name);
    assert!(!receipt.exists());
    std::fs::write(receipt, identity).unwrap();
}

struct CarrierChild {
    child: std::process::Child,
    directory: Option<tempfile::TempDir>,
    reaped: bool,
}

impl CarrierChild {
    fn fail_deadline(&mut self) -> ! {
        let kill = self.child.kill();
        let wait = self.child.wait();
        self.reaped = wait.is_ok();
        self.retain_failure(&format!("child deadline; kill={kill:?}; wait={wait:?}"));
    }

    fn retain_failure(&mut self, reason: &str) -> ! {
        let directory = self.directory.take().unwrap().keep();
        let stdout = std::fs::read_to_string(directory.join("stdout.txt")).unwrap_or_default();
        let stderr = std::fs::read_to_string(directory.join("stderr.txt")).unwrap_or_default();
        panic!(
            "{reason}; evidence={}\n{stdout}\n{stderr}",
            directory.display()
        );
    }
}

impl Drop for CarrierChild {
    fn drop(&mut self) {
        if !self.reaped {
            if let Err(error) = self.child.kill() {
                eprintln!("P17 child kill: {error}");
            }
            if let Err(error) = self.child.wait() {
                eprintln!("P17 child wait: {error}");
            }
        }
    }
}

pub(crate) async fn run_isolated(name: &str, body: impl std::future::Future<Output = ()>) {
    run_isolated_case(name, None, body).await;
}

pub(crate) async fn run_isolated_case(
    name: &str,
    case: Option<usize>,
    body: impl std::future::Future<Output = ()>,
) {
    if let Ok(marker) = std::env::var("AC_P17_CARRIER_CHILD") {
        assert_eq!(marker, name);
        let (_, receipt) = isolated_identity(name);
        assert!(!receipt.exists());
        body.await;
        return;
    }
    assert!(std::env::var("AC_P17_CARRIER_IDENTITY").is_err());
    drop(body);
    let directory = tempfile::Builder::new()
        .prefix("p17-carrier-")
        .tempdir()
        .unwrap();
    let config = directory.path().join("config");
    let temporary = directory.path().join("tmp");
    std::fs::create_dir(&config).unwrap();
    std::fs::create_dir(&temporary).unwrap();
    let identity = format!("{}\n{name}", Uuid::new_v4());
    std::fs::write(directory.path().join("identity.txt"), &identity).unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .current_dir(std::env::current_dir().unwrap())
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(directory.path().join("stdout.txt")).unwrap())
        .stderr(std::fs::File::create(directory.path().join("stderr.txt")).unwrap())
        .env("AGENTSCOMMANDER_CONFIG_DIR", &config)
        .env("AGENTSCOMMANDER_TEST_CONFIG_DIR", &config)
        .env("TEMP", &temporary)
        .env("TMP", &temporary)
        .env("TMPDIR", &temporary)
        .env("AC_P17_CARRIER_CHILD", name)
        .env("AC_P17_CARRIER_IDENTITY", &identity);
    if let Some(case) = case {
        command.env("AC_WORK_VETO_CASE", case.to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut owner = CarrierChild {
        child: command.spawn().unwrap(),
        directory: Some(directory),
        reaped: false,
    };
    let started = std::time::Instant::now();
    let status = loop {
        match owner.child.try_wait() {
            Ok(Some(status)) => {
                owner.reaped = true;
                break status;
            }
            Ok(None) if started.elapsed() < std::time::Duration::from_secs(120) => {
                tokio::task::yield_now().await;
            }
            Ok(None) => owner.fail_deadline(),
            Err(error) => owner.retain_failure(&format!("child poll: {error}")),
        }
    };
    let directory = owner.directory.as_ref().unwrap().path();
    std::fs::write(
        directory.join("exit.txt"),
        format!("{status}; elapsed={:?}", started.elapsed()),
    )
    .unwrap();
    let receipt = std::fs::read_to_string(directory.join("completion.txt"));
    if !status.success() || !receipt.is_ok_and(|value| value == identity) {
        owner.retain_failure("child exit or completion receipt failed");
    }
    eprintln!(
        "P17 child {name}: config={} receipt={identity:?} exit={status} pid={} elapsed={:?}",
        config.display(),
        owner.child.id(),
        started.elapsed()
    );
}
