use super::matched_selection::{merge_tooling, route_agent, route_settings, RouteHarness};
use super::*;
use crate::config::agent_config::{read_agent_local_config_json, set_last_coding_agent};
use crate::config::coding_agent_profiles::read_replica_current_coding_agent;
use crate::session::selection::TrustedRestartIntent;

fn add_profile_cells(settings: &mut AppSettings, agent_id: &str, cells: &[(&str, &str)]) {
    for &(letter, command) in cells {
        settings
            .coding_agent_profiles
            .profiles_by_agent
            .entry(agent_id.to_string())
            .or_default()
            .insert(
                letter.to_string(),
                ProfileCellConfig {
                    id_hash: None,
                    id_hash_debug: None,
                    preflight: None,
                    preflight_timeout_seconds: None,
                    enabled: true,
                    command: command.to_string(),
                    env: BTreeMap::new(),
                    notes: String::new(),
                },
            );
    }
}

fn two_agents() -> AppSettings {
    let mut settings = route_settings();
    settings
        .agents
        .push(route_agent("claude", "Claude", "claude"));
    add_profile_cells(&mut settings, "claude", &[("A", "--ca"), ("B", "--cb")]);
    settings
}

fn replica_dir() -> (super::super::co_managed_tests::RoomFixture, PathBuf) {
    let fixture = super::super::co_managed_tests::room_fixture();
    let cwd = fixture.member_path().to_path_buf();
    assert!(crate::config::session_context::is_replica_agent_dir(
        &cwd.to_string_lossy()
    ));
    (fixture, cwd)
}

fn read_last_in_dir(dir: &std::path::Path) -> Option<String> {
    read_agent_local_config_json(dir)
        .unwrap()?
        .get("tooling")?
        .get("lastCodingAgent")?
        .as_str()
        .map(str::to_string)
}

fn read_instance_last(cwd: &std::path::Path) -> Option<String> {
    read_last_in_dir(&cwd.join(crate::config::agent_local_dir_name()))
}

fn seed_fixture(cwd: &std::path::Path, current: Option<&str>, last: Option<&str>) {
    if let Some(current) = current {
        merge_tooling(cwd, serde_json::json!({"currentCodingAgent": current}));
    }
    if let Some(last) = last {
        set_last_coding_agent(&cwd.to_string_lossy(), last, "Claude", None, None)
            .expect("seed wake lastCodingAgent");
    }
}

async fn assert_preconditions(
    h: &RouteHarness,
    old: Uuid,
    cwd: &std::path::Path,
    expected_stored: Option<&str>,
    expected_current: Option<&str>,
    expected_last: Option<&str>,
) {
    let row = h
        .manager
        .read()
        .await
        .get_session(old)
        .await
        .expect("precondition: live session exists");
    assert_eq!(row.agent_id.as_deref(), expected_stored);
    assert_eq!(
        read_replica_current_coding_agent(cwd).as_deref(),
        expected_current
    );
    assert_eq!(read_instance_last(cwd).as_deref(), expected_last);
}

async fn restart_with(
    h: &RouteHarness,
    id: Uuid,
    agent_id: Option<&str>,
    requested_profile: Option<&str>,
    intent: TrustedRestartIntent,
) -> Result<SessionInfo, String> {
    let settings = h.app.state::<crate::config::settings::SettingsState>();
    super::super::restart_session_inner_with_intent(
        h.app.handle(),
        &h.manager,
        &h.pty,
        settings.inner(),
        id,
        agent_id.map(str::to_string),
        requested_profile.map(str::to_string),
        Some(true),
        true,
        intent,
        None,
        crate::config::sessions_persistence::default_creation_gate_enforcement(),
    )
    .await
}

async fn assert_replaced(h: &RouteHarness, old: Uuid) {
    assert!(!h.backend.has_session(old), "old PTY is gone");
    assert_eq!(h.manager.read().await.list_sessions().await.len(), 1);
}

async fn assert_unresolved_without_teardown(
    h: &RouteHarness,
    old: Uuid,
    err: &str,
    expected_ref: &str,
) {
    assert!(err.contains("unresolved_coding_agent_reference"), "{err}");
    assert!(err.contains(&format!("'{expected_ref}'")), "{err}");
    let row = h
        .manager
        .read()
        .await
        .get_session(old)
        .await
        .expect("row survives");
    assert!(!matches!(row.status, SessionStatus::Exited(_)));
    assert!(h.backend.has_session(old), "old PTY stays alive");
    assert_eq!(h.manager.read().await.list_sessions().await.len(), 1);
}

#[tokio::test]
async fn ui_restart_uses_the_wake_last_agent() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), Some("claude")).await;

    let restarted = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .expect("UI restart falls back to wake last");
    assert_eq!(restarted.agent_id.as_deref(), Some("claude"));
    assert_replaced(&h, old).await;
    h.close().await;
}

#[tokio::test]
async fn last_wins_over_a_descriptor_of_the_stale_id() {
    let (_temp, cwd) = replica_dir();
    let settings = two_agents();
    merge_tooling(
        &cwd,
        serde_json::json!({
            "currentCodingAgent": "ghost",
            "codingAgents": {"ghost": {"app": "CODEX"}}
        }),
    );
    set_last_coding_agent(&cwd.to_string_lossy(), "claude", "Claude", None, None).unwrap();
    let h = RouteHarness::new(settings.clone());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), Some("claude")).await;
    let pre = super::super::matched_selection(
        &settings,
        &cwd.to_string_lossy(),
        None,
        Some("codex"),
        None,
    );
    assert!(
        matches!(
            pre,
            super::super::MatchedSelection::Agent {
                ref agent_id,
                tier: Some(_),
                ..
            } if agent_id == "codex"
        ),
        "precondition: stale descriptor matches codex: {pre:?}"
    );

    let restarted = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .expect("wake last beats stale descriptor");
    assert_eq!(restarted.agent_id.as_deref(), Some("claude"));
    assert_eq!(restarted.match_tier, None);
    assert_replaced(&h, old).await;
    h.close().await;
}

#[tokio::test]
async fn fallback_equals_an_explicit_request_for_last() {
    for claude_has_b in [true, false] {
        let mut settings = two_agents();
        if !claude_has_b {
            settings
                .coding_agent_profiles
                .profiles_by_agent
                .get_mut("claude")
                .unwrap()
                .remove("B");
        }

        let (_tmp_a, cwd_a) = replica_dir();
        let h_a = RouteHarness::new(settings.clone());
        let seed_a = h_a.live(&cwd_a, Some("codex"), "codex", &[]).await;
        let seeded_a = h_a
            .restart(seed_a, Some("B"))
            .await
            .expect("seed stored profile B");
        let old_a = Uuid::parse_str(&seeded_a.id).unwrap();
        assert_eq!(seeded_a.requested_profile.as_deref(), Some("B"));
        seed_fixture(&cwd_a, Some("ghost"), Some("claude"));
        assert_preconditions(
            &h_a,
            old_a,
            &cwd_a,
            Some("codex"),
            Some("ghost"),
            Some("claude"),
        )
        .await;
        let fallback = restart_with(&h_a, old_a, None, None, TrustedRestartIntent::User)
            .await
            .expect("fallback restart");

        let (_tmp_b, cwd_b) = replica_dir();
        let h_b = RouteHarness::new(settings);
        let old_b = h_b.live(&cwd_b, Some("codex"), "codex", &[]).await;
        seed_fixture(&cwd_b, Some("ghost"), Some("claude"));
        assert_preconditions(
            &h_b,
            old_b,
            &cwd_b,
            Some("codex"),
            Some("ghost"),
            Some("claude"),
        )
        .await;
        let explicit = restart_with(
            &h_b,
            old_b,
            Some("claude"),
            Some("B"),
            TrustedRestartIntent::User,
        )
        .await
        .expect("explicit restart");

        assert_eq!(
            fallback.agent_id.as_deref(),
            Some("claude"),
            "claude_has_b={claude_has_b}"
        );
        assert_eq!(
            fallback.agent_id, explicit.agent_id,
            "claude_has_b={claude_has_b}"
        );
        assert_eq!(
            fallback.requested_profile, explicit.requested_profile,
            "claude_has_b={claude_has_b}"
        );
        assert_eq!(
            fallback.effective_profile, explicit.effective_profile,
            "claude_has_b={claude_has_b}"
        );
        assert_eq!(
            fallback.match_tier, explicit.match_tier,
            "claude_has_b={claude_has_b}"
        );
        h_a.close().await;
        h_b.close().await;
    }
}

#[tokio::test]
async fn a_valid_current_wins_over_last() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("codex"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("codex"), Some("claude")).await;

    let restarted = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .expect("valid current wins");
    assert_eq!(restarted.agent_id.as_deref(), Some("codex"));
    assert_replaced(&h, old).await;
    h.close().await;
}

#[tokio::test]
async fn no_last_keeps_todays_result() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), None);
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), None).await;

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn an_unconfigured_last_keeps_the_error() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), Some("ghost-last"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(
        &h,
        old,
        &cwd,
        Some("codex"),
        Some("ghost"),
        Some("ghost-last"),
    )
    .await;

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn a_root_only_last_is_not_a_fallback() {
    let (_temp, cwd) = replica_dir();
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    merge_tooling(
        &cwd,
        serde_json::json!({"currentCodingAgent": "ghost", "lastCodingAgent": "claude"}),
    );
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), None).await;
    assert_eq!(read_last_in_dir(&cwd).as_deref(), Some("claude"));

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn no_last_keeps_the_descriptor_match() {
    let (_temp, cwd) = replica_dir();
    merge_tooling(
        &cwd,
        serde_json::json!({
            "currentCodingAgent": "ghost",
            "codingAgents": {"ghost": {"app": "CODEX"}}
        }),
    );
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), None).await;

    let restarted = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .expect("descriptor match launches without last");
    assert_eq!(restarted.agent_id.as_deref(), Some("codex"));
    assert!(restarted.match_tier.is_some(), "{:?}", restarted.match_tier);
    assert_replaced(&h, old).await;
    h.close().await;
}

#[tokio::test]
async fn explicit_request_never_falls_back() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), Some("claude")).await;

    let err = restart_with(&h, old, Some("ghost"), None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn background_restart_does_not_fall_back() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), Some("claude")).await;

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::Background)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn ordinary_folder_does_not_fall_back() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path().join("ordinary_repo");
    std::fs::create_dir_all(&cwd).unwrap();
    assert!(!crate::config::session_context::is_replica_agent_dir(
        &cwd.to_string_lossy()
    ));
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, Some("codex"), "codex", &[]).await;
    assert_preconditions(&h, old, &cwd, Some("codex"), Some("ghost"), Some("claude")).await;

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn stale_stored_agent_without_current_does_not_fall_back() {
    let (_temp, cwd) = replica_dir();
    let mut settings = two_agents();
    settings.agents.push(route_agent("ghost", "Ghost", "ghost"));
    let h = RouteHarness::new(settings);
    let old = h.live(&cwd, Some("ghost"), "ghost", &[]).await;
    {
        let settings_state = h.app.state::<crate::config::settings::SettingsState>();
        let mut cfg = settings_state.write().await;
        cfg.agents.retain(|agent| agent.id != "ghost");
    }
    seed_fixture(&cwd, None, Some("claude"));
    assert_preconditions(&h, old, &cwd, Some("ghost"), None, Some("claude")).await;

    let err = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .unwrap_err();
    assert_unresolved_without_teardown(&h, old, &err, "ghost").await;
    h.close().await;
}

#[tokio::test]
async fn plain_shell_is_unchanged() {
    let (_temp, cwd) = replica_dir();
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    let h = RouteHarness::new(two_agents());
    let old = h.live(&cwd, None, "test-shell", &["--keep"]).await;
    assert_preconditions(&h, old, &cwd, None, Some("ghost"), Some("claude")).await;

    let restarted = restart_with(&h, old, None, None, TrustedRestartIntent::User)
        .await
        .expect("plain shell restarts saved shell");
    assert_eq!(restarted.shell, "test-shell");
    assert_eq!(restarted.shell_args, vec!["--keep".to_string()]);
    assert_eq!(restarted.agent_id, None);
    assert_replaced(&h, old).await;
    h.close().await;
}

#[test]
fn drift_badge_is_unchanged() {
    let (_temp, cwd) = replica_dir();
    let settings = two_agents();
    let info = make_info(
        &cwd.to_string_lossy(),
        Some("codex"),
        None,
        Some("stale".to_string()),
    );
    assert!(compute_profile_outdated(&settings, &info));
    seed_fixture(&cwd, Some("ghost"), Some("claude"));
    assert_eq!(
        read_replica_current_coding_agent(&cwd).as_deref(),
        Some("ghost")
    );
    assert_eq!(read_instance_last(&cwd).as_deref(), Some("claude"));
    assert!(!compute_profile_outdated(&settings, &info));
}
