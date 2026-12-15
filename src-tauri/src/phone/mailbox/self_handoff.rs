pub(crate) mod failure;
#[cfg(not(test))]
use super::handoff::encode_restart_profile_for_seam;
#[cfg(not(test))]
use super::handoff::SELF_CLEAR_MAX_DEFER;
#[cfg(not(test))]
use super::handoff::SELF_CLEAR_POLL;
#[cfg(not(test))]
use super::handoff::SELF_CLEAR_SETTLE;
use super::handoff::{
    build_self_clear_handoff_prompt, decode_restart_profile_from_seam, resolve_self_restart_recipe,
    resolve_switch_targets, validate_self_switch_spawn, validate_self_switch_wg_replica,
    ForgottenSummary, SelfHandoffFlavor, SelfRestartRecipe, SelfSwitchTargets,
    ARCHIVE_TIMESTAMP_FORMAT, SELF_CLEAR_ACTION, SELF_HANDOFF_FLAVOR_RESTART,
    SELF_HANDOFF_FLAVOR_SWITCH, SELF_HANDOFF_ROOT_NAME,
};
use super::host::LegacyMark;
use super::poller::{
    Diagnostic, Failure, Identity, LegacyLease, LegacyTarget, MailboxPoller, Permit, Sample,
    Ticket, Turn,
};
use super::settle::{
    archive_root_md, capture_self_forget_summary, handoff_deadline,
    inject_handoff_prompt_with_archive, SelfClearBoundary,
};
use crate::config::agent_command::build_configured_agent_spawn_for_cwd;
use crate::config::settings::AppSettings;
use crate::filesystem::phone_mailbox::mailbox_path_is_file;
use crate::phone::mailbox::host::MailboxHost;
use crate::phone::types::OutboxMessage;
use crate::session::maintenance::MaintenanceError;
use crate::session::manager::SessionManager;
use crate::session::session::SessionInfo;
use failure::{consume_outcome, SelfHandoffFailure, SelfHandoffOutcome, CONTINUATION_FAILURE};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

impl MailboxPoller {
    async fn resolve_self_handoff_target<S: MailboxHost>(
        &self,
        host: &S,
        path: &Path,
        msg: &OutboxMessage,
        action: &'static str,
    ) -> Result<(SessionInfo, Uuid), Result<(), String>> {
        match resolve_self_handoff_identity(msg, action, |token_uuid| async move {
            let session_mgr = host.sessions();
            let mgr = session_mgr.read().await;
            mgr.find_by_token(token_uuid).await
        })
        .await
        {
            Ok(identity) => Ok(identity),
            Err(reason) => Err(self.reject_message(path, msg, &reason).await),
        }
    }

    /// Queue a deferred self switch for the session that owns `msg.token`.
    /// It shares the self context pending set with self-clear, so clear and switch
    /// requests cannot stack on the same live session.
    pub(crate) async fn handle_self_handoff_switch<S: MailboxHost>(
        &self,
        host: &S,
        path: &std::path::Path,
        msg: &OutboxMessage,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        let (session, session_id) = match self
            .resolve_self_handoff_target(host, path, msg, "self-handoff-and-switch")
            .await
        {
            Ok(identity) => identity,
            Err(outcome) => return outcome,
        };

        if !crate::pty::inject::supports_self_handoff_switch(&session.shell) {
            return self
                .reject_message(
                    path,
                    msg,
                    &format!(
                        "self-handoff-and-switch: session shell '{}' is not a supported source \
                        shell (Claude / Codex / Antigravity direct family, Cursor agent, or Pi); \
                        switch is not supported here",
                        session.shell
                    ),
                )
                .await;
        }

        let settings_snapshot = host.pty_settings().read().await.clone();
        let (replica_path, targets) =
            match resolve_self_switch_request(&settings_snapshot, &session, msg) {
                Ok(request) => request,
                Err(reason) => return self.reject_message(path, msg, &reason).await,
            };

        let reservation = {
            let pending = host.pending_clear();
            pending.reserve_legacy(session_id)
        };
        let newly_inserted = match reservation {
            Ok(_) => true,
            Err(MaintenanceError::AlreadyLegacy) => false,
            Err(error) => {
                return self.reject_message(path, msg, &error.to_string()).await;
            }
        };
        let status = if newly_inserted {
            "queued"
        } else {
            "already_queued"
        };

        if newly_inserted {
            let forgotten_summary =
                archive_self_forget(&replica_path, session_id, "self-handoff-and-switch");

            #[cfg(not(test))]
            {
                let host_clone = host.clone();
                let target_agent = targets.coding_agent.clone();
                let target_profile = targets.profile.clone();
                let replica_path = replica_path.clone();
                host.spawn_background(Box::pin(async move {
                    Self::run_self_switch_after_sustained_idle(
                        &host_clone,
                        session_id,
                        replica_path,
                        target_agent,
                        target_profile,
                        forgotten_summary,
                        SELF_HANDOFF_FLAVOR_SWITCH,
                        SELF_CLEAR_SETTLE,
                        SELF_CLEAR_POLL,
                        SELF_CLEAR_MAX_DEFER,
                    )
                    .await;
                }));
            }
            #[cfg(test)]
            let _ = &forgotten_summary;
            log::info!(
                "[mailbox] self-handoff-and-switch queued for session {} target coding agent '{}' \
                profile '{}' (from '{}')",
                session_id,
                targets.coding_agent,
                targets.profile,
                msg.from
            );
        } else {
            log::info!(
                "[mailbox] self-handoff-and-switch already pending for session {} (from '{}')",
                session_id,
                msg.from
            );
        }

        self.write_self_switch_response(
            host,
            path,
            msg,
            session_id,
            status,
            &targets,
            is_app_outbox,
        )
        .await
    }

    /// Self-handoff-and-restart: hand off through `SELF-HANDOFF.md`, then respawn the
    /// caller's own session on the SAME configured coding agent and profile letter it is already
    /// running, then resume in the NEW session. Scope is every agent: Room replicas, origin Agent
    /// Matrix agents, and the Root Agent.
    ///
    /// Gate order is load-bearing: identity (4) before existence (5) before launchability (6)
    /// before the pending insert (7) and the SELF-FORGET archive (8). The property the contract
    /// rests on is that EVERY rejection happens with nothing queued and nothing archived. Step 6
    /// is NOT read-only (the spawn builder can `create_dir_all` an isolated `CODEX_HOME` and an
    /// absolute `OPENCODE_CONFIG_DIR`), which is parity with the landed switch handler's
    /// `validate_self_switch_spawn` call; that is exactly why the pure `is_file()` existence read
    /// runs first, so the commonest rejection creates nothing.
    ///
    /// NOTE the gate order differs deliberately from `handle_self_handoff_switch`, which is
    /// launchability then existence. Neither handler is aligned to the other: aligning switch
    /// would be an unrequested behavior edit to a landed handler, and aligning restart would
    /// reinstate the defect this order removes. Consequence: for a request that is both missing
    /// its handoff file and unlaunchable, switch reports the launchability failure and restart
    /// reports the missing file.
    pub(crate) async fn handle_self_restart<S: MailboxHost>(
        &self,
        host: &S,
        path: &std::path::Path,
        msg: &OutboxMessage,
        is_app_outbox: bool,
    ) -> Result<(), String> {
        let (session, session_id) = match self
            .resolve_self_handoff_target(host, path, msg, "self-handoff-and-restart")
            .await
        {
            Ok(identity) => identity,
            Err(outcome) => return outcome,
        };

        let recipe = match resolve_self_restart_request(&session) {
            Ok(recipe) => recipe,
            Err(reason) => return self.reject_message(path, msg, &reason).await,
        };

        // 6. Launchability pre-flight on the pinned recipe, through the VERY function the restart
        //    transaction calls (`commands/session.rs`), so the pre-flight cannot disagree with the
        //    real spawn; a re-implementation could.
        let settings_snapshot = {
            let settings = host.pty_settings();
            settings.read().await.clone()
        };
        if let Err(reason) = validate_self_restart_spawn(&settings_snapshot, &session, &recipe) {
            return self.reject_message(path, msg, &reason).await;
        }

        // 7. Idempotency - atomic check-and-set. The set is SHARED with clear and switch, so the
        //    three operations cannot race on one session.
        let reservation = {
            let pending = host.pending_clear();
            pending.reserve_legacy(session_id)
        };
        let newly_inserted = match reservation {
            Ok(_) => true,
            Err(MaintenanceError::AlreadyLegacy) => false,
            Err(error) => {
                return self.reject_message(path, msg, &error.to_string()).await;
            }
        };
        let status = if newly_inserted {
            "queued"
        } else {
            "already_queued"
        };

        if newly_inserted {
            // 8. Archive SELF-FORGET.md so the next cycle starts fresh. Best-effort, log-only on
            //    failure, in ALL cfgs (as `handle_self_clear` does) so the harness can assert it.
            let root = std::path::Path::new(&session.working_directory);
            let forgotten_summary =
                archive_self_forget(root, session_id, "self-handoff-and-restart");

            #[cfg(not(test))]
            {
                let host_clone = host.clone();
                let restart_agent = recipe.agent.clone();
                let restart_profile = encode_restart_profile_for_seam(recipe.profile.as_deref());
                let root = root.to_path_buf();
                host.spawn_background(Box::pin(async move {
                    Self::run_self_switch_after_sustained_idle(
                        &host_clone,
                        session_id,
                        root,
                        restart_agent,
                        restart_profile,
                        forgotten_summary,
                        SELF_HANDOFF_FLAVOR_RESTART,
                        SELF_CLEAR_SETTLE,
                        SELF_CLEAR_POLL,
                        SELF_CLEAR_MAX_DEFER,
                    )
                    .await;
                }));
            }
            #[cfg(test)]
            let _ = &forgotten_summary;
            log::info!(
                "[mailbox] self-handoff-and-restart queued for session {} coding agent '{}' \
                profile '{}' (from '{}')",
                session_id,
                recipe.agent,
                recipe.profile.as_deref().unwrap_or("<inherited>"),
                msg.from
            );
        } else {
            log::info!(
                "[mailbox] self-handoff-and-restart already pending for session {} (from '{}')",
                session_id,
                msg.from
            );
        }

        // 10.
        self.write_self_restart_response(
            host,
            path,
            msg,
            session_id,
            status,
            &recipe,
            is_app_outbox,
        )
        .await
    }

    pub(crate) fn legacy_ready(
        (binding, route): &LegacyTarget,
        row: &crate::session::session::Session,
    ) -> Result<bool, Failure> {
        use crate::pty::inject::{resolve_logical_command_text, LogicalPtyCommand};
        use crate::session::session::SessionStatus;
        #[cfg(test)]
        let row = &Self::fixture_legacy_row(row.clone());
        let original = &binding.original;
        if row.id != binding.session_id
            || row.id.to_string() != original.id
            || matches!(row.status, SessionStatus::Exited(_))
            || matches!(original.status, SessionStatus::Exited(_))
            || row.created_at.to_rfc3339() != original.created_at
            || row.token.to_string() != original.token
            || row.agent_id != original.agent_id
            || row.agent_kind != original.agent_kind
            || row.working_directory != original.working_directory
            || row.backend_kind != original.backend_kind
            || row.shell != original.shell
            || row.shell_args != original.shell_args
            || row.effective_shell_args != original.effective_shell_args
            || row.is_coordinator != original.is_coordinator
            || row.is_root_agent != original.is_root_agent
            || resolve_logical_command_text(&row.shell, LogicalPtyCommand::Clear)
                != Some(binding.clear)
            || !route.matches_requester_route(
                row.backend_kind,
                route.saved_cwd(),
                route.saved_replica(),
            )
        {
            return Err(Failure::Gone);
        }
        Ok(row.waiting_for_input)
    }

    async fn legacy_probe(host: &impl MailboxHost, target: &LegacyTarget) -> Result<bool, Failure> {
        let sid = target.0.session_id;
        let row = host
            .sessions()
            .read()
            .await
            .get_session(sid)
            .await
            .ok_or(Failure::Gone)?;
        Self::legacy_ready(target, &row)
    }

    async fn legacy_mark(host: &impl MailboxHost, target: &LegacyTarget, mark: LegacyMark) -> bool {
        if Self::legacy_probe(host, target).await.is_err() {
            return false;
        }
        #[cfg(test)]
        if let Some(confirmed) = Self::fixture_legacy_mark(mark) {
            return confirmed && Self::legacy_probe(host, target).await.is_ok();
        }
        let result = host.mark_legacy_boundary(target.0.clone(), mark).await;
        use crate::pty::inject::BoundaryMetadataOutcome::{Applied, Unchanged};
        matches!(result, Ok(Applied | Unchanged)) && Self::legacy_probe(host, target).await.is_ok()
    }

    pub(crate) async fn run_self_clear_after_sustained_idle<S: MailboxHost>(
        host: &S,
        target: LegacyTarget,
        ticket: Ticket<Identity>,
        lease: LegacyLease,
        summary: Option<ForgottenSummary>,
        request: String,
        idle: Duration,
    ) {
        use crate::pty::inject::{inject_with_current_facts, SettleReadiness};
        use crate::session::warnings::{emit_session_warning, SessionWarning};
        let sid = target.0.session_id;
        let root = PathBuf::from(&target.0.original.working_directory);
        let attempt = Uuid::new_v4();
        let target = &target;
        let sample = |mirror| {
            #[cfg(test)]
            if let Some(value) = Self::fixture_legacy_sample(mirror) {
                return value;
            }
            Self::sample(host.pty_readiness(), sid, mirror)
        };
        #[cfg(not(test))]
        let (cap, cancel) = (SELF_CLEAR_MAX_DEFER, std::future::pending::<()>);
        #[cfg(test)]
        let (cap, cancel) = (Duration::from_secs(3600), Self::fixture_legacy_cancel);
        let (turn, diagnostic, result) = Self::drive_self_clear_after_sustained_idle(
            ticket,
            &root,
            target.0.clear,
            summary.as_ref(),
            idle,
            cap,
            || Self::legacy_probe(host, target),
            sample,
            cancel,
            |text, permit| async move {
                inject_with_current_facts(
                    host,
                    sid,
                    &text,
                    None,
                    SettleReadiness::Unknown,
                    None,
                    |row, _| {
                        let ready = Self::legacy_ready(target, row);
                        permit.authorize(|_| ready, || true)
                    },
                )
                .await
            },
            |mark| Self::legacy_mark(host, target, mark),
        )
        .await;
        drop(lease);
        let outcome = match result {
            LegacyResult::Delivered => SelfHandoffOutcome::Completed,
            LegacyResult::Failed(continuation, reason) => {
                let current = (turn.is_some() || diagnostic.is_some()).then_some(sid);
                log::warn!("[mailbox] self-handoff {request} {attempt} {sid}: {reason}");
                SelfHandoffOutcome::Failed(SelfHandoffFailure {
                    action: SELF_CLEAR_ACTION,
                    attempt,
                    original: sid,
                    current,
                    root,
                    continuation,
                    reason,
                    forgotten: summary.is_some(),
                })
            }
            other => {
                let (key, text) = match other {
                    LegacyResult::Unconfirmed(stage) => (
                        format!("self-handoff:mark:{attempt}:{stage}:{sid}"),
                        format!("{stage} delivered, mark unconfirmed, do not resend"),
                    ),
                    _ => (
                        format!("self-handoff:queue_expired:{request}:{sid}"),
                        "Self-handoff expired in queue before reset".into(),
                    ),
                };
                log::warn!("[mailbox] {key}: {text}");
                emit_session_warning(
                    host,
                    SessionWarning::new(sid, key, failure::WARNING_KIND_SELF_HANDOFF_FAILED, text),
                );
                return;
            }
        };
        consume_outcome(std::future::ready(outcome), |failure| {
            let failure = (failure, target);
            Self::report_self_handoff_failure(host, failure)
        })
        .await;
        drop((turn, diagnostic));
    }

    #[allow(clippy::too_many_arguments, reason = "two windows with injected I/O")]
    pub(crate) async fn drive_self_clear_after_sustained_idle<P, S, C, W, N>(
        ticket: Ticket<Identity>,
        root: &Path,
        clear: &str,
        summary: Option<&ForgottenSummary>,
        idle: Duration,
        cap: Duration,
        probe: impl Fn() -> P + Sync + Send,
        sample: S,
        cancel: impl Fn() -> C + Sync + Send,
        mut inject: impl FnMut(String, Permit<Identity, S>) -> W + Send,
        mark: impl Fn(LegacyMark) -> N,
    ) -> (Option<Turn<Identity>>, Option<Diagnostic>, LegacyResult)
    where
        P: Future<Output = Result<bool, Failure>> + Send,
        S: Fn(bool) -> Sample + Copy + Send + Sync,
        C: Future<Output = ()> + Send,
        W: Future<Output = Result<(), String>> + Send,
        N: Future<Output = bool>,
    {
        let sid = ticket.identity.0;
        let (mut turn, diagnostic, reset) = ticket
            .write(&probe, sample, cancel(), |permit| {
                inject(clear.to_owned(), permit)
            })
            .await;
        let reason = match reset {
            Err(Failure::QueueExpired) => return (turn, diagnostic, LegacyResult::Expired),
            Err(e) => Some(format!("reset stopped: {e:?}")),
            Ok(result) => result.err(),
        };
        if let Some(reason) = reason {
            return (turn, diagnostic, LegacyResult::Failed(false, reason));
        }
        if !mark(LegacyMark::Cleared).await {
            return (turn, None, LegacyResult::Unconfirmed("Cleared"));
        }
        let failed = |reason: &str| LegacyResult::Failed(true, reason.into());
        let Some(deadline) = handoff_deadline(tokio::time::Instant::now(), idle, cap) else {
            return (turn, None, failed("deadline overflow"));
        };
        let Some(active) = turn.as_mut() else {
            return (turn, None, failed("lost FIFO turn"));
        };
        if let Err(e) = active
            .wait_for_archive(deadline, &probe, &sample, cancel())
            .await
        {
            let reason = match e {
                Failure::QueueExpired => "handoff MAX_DEFER cap".into(),
                _ => format!("handoff stopped: {e:?}"),
            };
            return (turn, None, LegacyResult::Failed(true, reason));
        }
        let held_turn = &mut turn;
        let delivered = inject_handoff_prompt_with_archive(
            root,
            sid,
            SELF_CLEAR_ACTION,
            build_self_clear_handoff_prompt,
            summary,
            |_, prompt| async move {
                let active = held_turn.take().ok_or("lost FIFO turn")?;
                let (held, _, result) = active
                    .continue_write(Some(deadline), &probe, sample, cancel(), |permit| {
                        inject(prompt.clone(), permit)
                    })
                    .await;
                *held_turn = held;
                result.map_err(|e| format!("continuation stopped: {e:?}"))?
            },
        )
        .await;
        let result = if !delivered {
            LegacyResult::Failed(true, CONTINUATION_FAILURE.into())
        } else if !mark(LegacyMark::Content).await {
            LegacyResult::Unconfirmed("ContentInjected")
        } else {
            LegacyResult::Delivered
        };
        (turn, None, result)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "self-switch needs target agent/profile, flavor and three timings"
    )]
    #[cfg_attr(test, allow(dead_code, reason = "tests drive it directly"))]
    async fn run_self_switch_after_sustained_idle<S: MailboxHost>(
        host: &S,
        original_session_id: Uuid,
        cwd: PathBuf,
        target_agent: String,
        target_profile: String,
        forgotten_summary: Option<ForgottenSummary>,
        flavor: SelfHandoffFlavor,
        settle: std::time::Duration,
        poll: std::time::Duration,
        max_defer: std::time::Duration,
    ) {
        let pending = host.pending_clear().clone();

        let host_for_state = host.clone();
        let session_state = move |session_id: Uuid| {
            let host = host_for_state.clone();
            async move {
                let session_mgr = host.sessions();
                Self::self_handoff_session_state(session_mgr, session_id).await
            }
        };

        let host_for_persist = host.clone();
        let persist = move |cwd: PathBuf, agent: String, profile: String| {
            let host = host_for_persist.clone();
            async move {
                if flavor.action == SELF_HANDOFF_FLAVOR_RESTART.action {
                    return Ok(());
                }
                let settings_snapshot = host.pty_settings().read().await.clone();
                crate::config::coding_agent_profiles::set_replica_coding_agent_selection(
                    &settings_snapshot,
                    &cwd,
                    &agent,
                    &profile,
                )
            }
        };

        let host_for_restart = host.clone();
        let restart = move |session_id: Uuid, agent: String, profile: String| {
            let host = host_for_restart.clone();
            async move {
                let session_mgr = host.sessions();
                let pty_mgr = host.routes();
                let settings = host.pty_settings();
                let carried_communication = restart_communication(session_mgr, session_id).await;
                let result = host
                    .restart_session_inner_with_intent(
                        session_mgr,
                        pty_mgr,
                        settings,
                        session_id,
                        Some(agent),
                        if flavor.action == SELF_HANDOFF_FLAVOR_SWITCH.action {
                            Some(profile)
                        } else {
                            decode_restart_profile_from_seam(&profile)
                        },
                        Some(true),
                        true,
                        crate::session::selection::TrustedRestartIntent::Background,
                        carried_communication,
                        // §1295 6.6 / 5.1b: the mailbox wake-restart passes Enforce
                        // explicitly, unlike the default-preferring user restart.
                        crate::config::sessions_persistence::CreationGateEnforcement::Enforce,
                    )
                    .await;
                result.map(|info| info.id)
            }
        };

        let host_for_inject = host.clone();
        let inject = move |session_id: Uuid, prompt: String| {
            use crate::pty::inject::inject_text_into_session;
            let host = host_for_inject.clone();
            async move { inject_text_into_session(&host, session_id, &prompt).await }
        };

        let host_for_boundary = host.clone();
        let note_boundary = move |session_id: Uuid, boundary: SelfClearBoundary| {
            let host = host_for_boundary.clone();
            async move {
                match boundary {
                    #[cfg(test)]
                    SelfClearBoundary::Cleared => {
                        host.stamp_fresh_boundary_to_session(session_id).await
                    }
                    SelfClearBoundary::ContentInjected => {
                        host.note_post_boundary_content_to_session(session_id).await
                    }
                };
            }
        };

        consume_outcome(
            Self::drive_self_switch_after_sustained_idle(
                original_session_id,
                cwd,
                target_agent,
                target_profile,
                forgotten_summary,
                flavor,
                pending,
                settle,
                poll,
                max_defer,
                session_state,
                persist,
                restart,
                inject,
                note_boundary,
            ),
            |failure| Self::report_self_handoff_failure(host, failure),
        )
        .await;
    }

    pub(crate) async fn report_self_handoff_failure<'a, S: MailboxHost>(
        host: &S,
        failure: impl Into<Notice<'a>>,
    ) {
        let Notice(failure, legacy) = failure.into();
        use crate::session::warnings::{emit_session_warning, SessionWarning};
        use failure::{retry_notice, NoticeDelivery, ERR_SELF_HANDOFF_NOTICE_NOT_WAITING};
        const ERR_SELF_HANDOFF_NOTICE_PENDING: &str = "self-handoff-notice-pending";
        let observed = chrono::Utc::now().to_rfc3339();
        let message = failure.message(&observed);
        let diagnostic = failure.diagnostic_target();
        let warn = |suffix: &str, text: String| {
            emit_session_warning(
                host,
                SessionWarning::new(
                    diagnostic,
                    failure.key(suffix),
                    failure::WARNING_KIND_SELF_HANDOFF_FAILED,
                    text,
                ),
            );
        };
        warn("failure", message.clone());
        let Some(target) = failure.current else {
            warn(
                "delivery:unavailable",
                "The agent could not be notified: current UUID unknown".into(),
            );
            return;
        };
        let manager = host.sessions();
        let pending = host.pending_clear();
        let is_pending = || pending.contains(target);
        let body = format!("[AgentsCommander self-handoff failure] {message}");
        let status = retry_notice(
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(30),
            is_pending,
            || async {
                let session = { manager.read().await.get_session(target).await };
                let Some(session) = session else {
                    return Err(NoticeDelivery::Unavailable("session missing".into()));
                };
                if legacy.is_some_and(|t| Self::legacy_ready(t, &session).is_err()) {
                    return Err(NoticeDelivery::Unavailable("session changed".into()));
                }
                if matches!(
                    session.status,
                    crate::session::session::SessionStatus::Exited(_)
                ) || session.is_root_agent
                    || session.agent_id.is_none()
                    || !crate::pty::inject::needs_explicit_enter(&session.shell)
                {
                    return Err(NoticeDelivery::Unavailable(
                        "session exited, root, agentless or unsupported shell".into(),
                    ));
                }
                if !session.waiting_for_input {
                    return Err(NoticeDelivery::Failed(
                        ERR_SELF_HANDOFF_NOTICE_NOT_WAITING.into(),
                    ));
                }
                #[cfg(test)]
                failure::signal_inject(target);
                crate::pty::inject::inject_internal_notice_into_supported_agent_session(
                    host,
                    target,
                    &body,
                    |snapshot| {
                        if legacy.is_some_and(|t| Self::legacy_ready(t, snapshot).is_err()) {
                            return Err("self-handoff destination changed".into());
                        }
                        if is_pending() {
                            return Err(ERR_SELF_HANDOFF_NOTICE_PENDING.into());
                        }
                        if !snapshot.waiting_for_input {
                            return Err(ERR_SELF_HANDOFF_NOTICE_NOT_WAITING.into());
                        }
                        Ok(())
                    },
                )
                .await
                .map_err(NoticeDelivery::Failed)
            },
            |error| {
                error.starts_with(ERR_SELF_HANDOFF_NOTICE_NOT_WAITING)
                    || error.starts_with(crate::pty::menu_guard::ERR_MENU_GUARD_DEFERRED)
                    || error.starts_with(crate::pty::menu_guard::ERR_TYPING_HOLD_DEFERRED)
            },
            ERR_SELF_HANDOFF_NOTICE_PENDING,
        )
        .await;
        let Some((suffix, reason)) = self_handoff_notice_failure(status) else {
            if let Some(binding) = legacy {
                if !Self::legacy_mark(host, binding, LegacyMark::Content).await {
                    let text = "Notice delivered, mark unconfirmed, do not resend";
                    log::warn!("[mailbox] {}: {text}", failure.key("notice-mark"));
                    warn("notice-mark", text.into());
                    return;
                }
            } else {
                host.note_post_boundary_content_to_session(target).await;
            }
            host.pty_readiness().touch_silence(target);
            return;
        };
        warn(
            &format!("delivery:{suffix}"),
            format!("The agent could not be notified: {reason}"),
        );
    }
    async fn self_handoff_session_state(
        session_mgr: &tokio::sync::RwLock<SessionManager>,
        session_id: Uuid,
    ) -> (bool, bool) {
        let mgr = session_mgr.read().await;
        let sessions = mgr.list_sessions().await;
        match sessions.iter().find(|s| s.id == session_id.to_string()) {
            Some(s) => (true, s.waiting_for_input),
            None => (false, false),
        }
    }
}

fn self_handoff_notice_failure(status: failure::NoticeDelivery) -> Option<(&'static str, String)> {
    use failure::NoticeDelivery;
    Some(match status {
        NoticeDelivery::Delivered => return None,
        NoticeDelivery::Cancelled => (
            "cancelled",
            "notification cancelled: another self operation is pending".to_string(),
        ),
        NoticeDelivery::Unavailable(reason) => ("unavailable", reason),
        NoticeDelivery::Failed(reason) => (
            "failed",
            format!("{reason}; submission may be partial; agent receipt is not confirmed"),
        ),
        NoticeDelivery::Exhausted => (
            "exhausted",
            "no further attempt will start after the 30-second retry window".to_string(),
        ),
    })
}

async fn restart_communication(
    session_mgr: &tokio::sync::RwLock<SessionManager>,
    session_id: Uuid,
) -> Option<crate::session::session::SessionCommunication> {
    // The self-clear restart is agent-initiated, not user
    // input: a pending raised hand must survive it (the injected
    // handoff continues the same work). Capture before the
    // destroy; restore_communication re-gates kind, visibility,
    // and coordinator, so no pre-filter is needed here.
    let mgr = session_mgr.read().await;
    mgr.get_session(session_id)
        .await
        .and_then(|s| s.communication.clone())
}

async fn resolve_self_handoff_identity<Lookup, LookupFut>(
    msg: &OutboxMessage,
    action: &'static str,
    lookup: Lookup,
) -> Result<(SessionInfo, Uuid), String>
where
    Lookup: FnOnce(Uuid) -> LookupFut,
    LookupFut: std::future::Future<Output = Option<SessionInfo>>,
{
    // 1. Token parse.
    let token_uuid = msg
        .token
        .as_deref()
        .and_then(|t| Uuid::parse_str(t).ok())
        .ok_or_else(|| {
            format!("{action} requires a valid session token; restart or respawn the session")
        })?;
    // 2. Sole authorization: the session that owns the presented token.
    let session = lookup(token_uuid).await;
    let session = session.ok_or_else(|| {
        format!("{action}: no live session owns this token; restart or respawn the session")
    })?;
    // 3. Session id.
    let session_id = Uuid::parse_str(&session.id)
        .map_err(|_| format!("{action}: internal error resolving session id"))?;
    Ok((session, session_id))
}

pub(crate) enum LegacyResult {
    Delivered,
    Expired,
    Failed(bool, String),
    Unconfirmed(&'static str),
}

pub(crate) struct Notice<'a>(SelfHandoffFailure, Option<&'a LegacyTarget>);

impl From<SelfHandoffFailure> for Notice<'_> {
    fn from(failure: SelfHandoffFailure) -> Self {
        Self(failure, None)
    }
}

impl<'a> From<(SelfHandoffFailure, &'a LegacyTarget)> for Notice<'a> {
    fn from((failure, target): (SelfHandoffFailure, &'a LegacyTarget)) -> Self {
        Self(failure, Some(target))
    }
}

fn validate_self_restart_spawn(
    settings_snapshot: &crate::config::settings::AppSettings,
    session: &crate::session::session::SessionInfo,
    recipe: &super::handoff::SelfRestartRecipe,
) -> Result<(), String> {
    // Mirror the restart transaction's Root substitution so the pre-flight cannot
    // resolve a different profile cell or placeholder root than the spawn it is predicting.
    // Read-only: `root_agent_dir()` returns exactly the string `ensure_root_agent_dir()`
    // returns, without provisioning anything. On Err, fall back to the raw cwd rather than
    // deny: `is_root_agent_path` itself returns false on that same error, so the only route
    // to the fallback is `session.is_root_agent` alone, and in that case the transaction's own
    // `ensure_root_agent_dir()?` fails pre-teardown on the identical root cause. Denying
    // instead would convert a recoverable pre-teardown failure into a synchronous exit 1 for
    // the Root Agent.
    let is_root_agent = session.is_root_agent
        || crate::config::root_agent::is_root_agent_path(&session.working_directory);
    let preflight_cwd = if is_root_agent {
        crate::config::root_agent::root_agent_dir()
            .unwrap_or_else(|_| session.working_directory.clone())
    } else {
        session.working_directory.clone()
    };
    match build_configured_agent_spawn_for_cwd(
        settings_snapshot,
        &recipe.agent,
        &preflight_cwd,
        recipe.profile.as_deref(),
    ) {
        // `Ok(Some(_))` is launchable. `Ok(None)` means the pinned agent id is no longer in
        // `settings.agents`, so the respawn falls back to the session's stored shell and args,
        // byte-identically to what the UI Restart button does today for the same session:
        // proceed, do NOT reject.
        Ok(_) => {}
        // The pinned recipe does not build a launchable command: a profile letter that no
        // longer resolves, or a base command that no longer tokenizes. Reject synchronously so
        // the agent is told, rather than warning 30s later after the CLI already returned 0.
        Err(e) => {
            return Err(format!(
                "self-handoff-and-restart: coding agent '{}' profile '{}' is not \
                launchable from '{}': {}",
                recipe.agent,
                recipe.profile.as_deref().unwrap_or("<inherited>"),
                preflight_cwd,
                e,
            ));
        }
    }
    Ok(())
}

fn resolve_self_switch_request(
    settings: &AppSettings,
    session: &SessionInfo,
    msg: &OutboxMessage,
) -> Result<(PathBuf, SelfSwitchTargets), String> {
    let session_cwd = PathBuf::from(&session.working_directory);
    let replica_path = validate_self_switch_wg_replica(settings, &session_cwd)?;
    let targets = resolve_switch_targets(
        settings,
        &replica_path,
        msg.switch_coding_agent.as_deref(),
        msg.switch_profile.as_deref(),
        session.agent_id.as_deref(),
        session.effective_profile.as_deref(),
        session.requested_profile.as_deref(),
    )?;
    validate_self_switch_spawn(settings, &replica_path, &targets)?;

    let handoff_path = replica_path.join(SELF_HANDOFF_ROOT_NAME);
    if !mailbox_path_is_file(&handoff_path) {
        return Err(format!(
            "self-handoff-and-switch: SELF-HANDOFF.md not found in your root ({}); \
            write it before requesting self-handoff-and-switch.",
            replica_path.display()
        ));
    }
    Ok((replica_path, targets))
}

fn resolve_self_restart_request(session: &SessionInfo) -> Result<SelfRestartRecipe, String> {
    // 4. D1 identity gate. No coding-agent identity means no recipe to respawn, and passing
    //    None would hand the choice back to `resolve_restart_selected_agent_id`.
    let recipe = resolve_self_restart_recipe(
        session.agent_id.as_deref(),
        session.effective_profile.as_deref(),
        session.requested_profile.as_deref(),
    )?;

    // 5. Existence gate on the session's OWN cwd. Restart runs no replica validation, so the
    //    session cwd is the only correct source for a Root Agent or an origin matrix agent.
    let handoff_path =
        std::path::Path::new(&session.working_directory).join(SELF_HANDOFF_ROOT_NAME);
    if !mailbox_path_is_file(&handoff_path) {
        return Err(format!(
            "self-handoff-and-restart: SELF-HANDOFF.md not found in your root ({}); \
            write it before requesting self-handoff-and-restart.",
            session.working_directory
        ));
    }
    Ok(recipe)
}

fn archive_self_forget(root: &Path, session_id: Uuid, action: &str) -> Option<ForgottenSummary> {
    let forgotten_summary = capture_self_forget_summary(root);
    let ts = chrono::Local::now()
        .format(ARCHIVE_TIMESTAMP_FORMAT)
        .to_string();
    match archive_root_md(root, "SELF-FORGET", &ts) {
        Ok(Some(p)) => log::info!(
            "[mailbox] {}: archived SELF-FORGET.md -> {}",
            action,
            p.display()
        ),
        Ok(None) => {}
        Err(e) => log::warn!(
            "[mailbox] {action}: SELF-FORGET.md archive failed for session \
            {session_id} (non-fatal): {e}"
        ),
    }
    forgotten_summary
}
