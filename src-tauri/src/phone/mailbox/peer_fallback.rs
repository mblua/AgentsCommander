//! Peer wake fallback: delivers wakes when the direct peer session is not usable.
//! `MailboxPoller` methods select peer candidates, try injection and spawn fallback sessions.
//! Includes `execute_owned_peer_replacement` and `deliver_peer_wake_fallback`.
//! Also routes `deliver_internal_system_notice`; wake action rules come from `handoff`.

use super::handoff::{resolve_remote_pty_command, wake_action_for, WakeAction};
use super::notice::{
    InternalNoticeGuard, InternalSystemNotice, InternalSystemTarget, ResolvedWakeSpawnPlan,
    WakeDeliveryOrigin,
};
use super::poller::{
    MailboxPoller, OwnedPeerWakeExecution, OwnedPeerWakeStep, PeerWakeFallback, RetainedExit,
    SpawnedPeerWake, ERR_WAKE_RETAINED,
};
#[cfg(test)]
use super::pty_claim::MailboxTestHooks;
use super::pty_claim::{ResponseWakeWork, WakeDelivery};
use super::settle::err_is_pty_session_missing;
use crate::phone::mailbox::host::MailboxHost;
use crate::phone::types::OutboxMessage;
use crate::pty::manager::PtyManager;
use crate::session::manager::{PendingCreateBinding, SessionManager};
use crate::session::session::SessionCommunicationKind;
use std::sync::Arc;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

async fn prepare_replacement_context(
    execution: &OwnedPeerWakeExecution,
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    manager: &SessionManager,
    pty: &Arc<Mutex<PtyManager>>,
) -> Result<bool, String> {
    use crate::session::selection::LifecycleEffectSlot;
    if let Some(spawn) = execution.request.resolved_spawn.as_ref() {
        if !continuation.validate_pre_effect_region(manager, pty).await {
            return Ok(false);
        }
        let Some(effect) = continuation.start_effect(LifecycleEffectSlot::ContextPreparation)
        else {
            return Ok(false);
        };
        let prepared = crate::config::agent_command::prepare_agent_spawn_command(spawn);
        effect.complete(prepared.as_ref().map(|()| None).map_err(Clone::clone));
        if let Err(error) = prepared {
            continuation
                .rollback_failed_create(manager, pty, &error)
                .await;
            return Err(error);
        }
        if !continuation.preserve_context_prerequisite() {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn rollback_retained_create(
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    manager: &SessionManager,
    pty: &Arc<Mutex<PtyManager>>,
) -> Option<String> {
    let base = format!("{ERR_WAKE_RETAINED}: stage=create_retained");
    let refused = match continuation
        .rollback_retained_wake(manager, pty, &base)
        .await
    {
        Ok(()) => {
            #[cfg(test)]
            continuation.fixture_milestone("peer");
            return Some(format!("{base} rollback=done"));
        }
        // #6153: B was launched and never published. Close it before freeing the agent.
        Err("launch-present") => {
            match continuation
                .try_rollback_failed_create(manager, pty, &base)
                .await
            {
                Ok(()) => {
                    continuation.log_create_retained("rollback=done stage=peer_postlaunch");
                    #[cfg(test)]
                    continuation.fixture_milestone("peer_postlaunch");
                    return Some(format!("{base} rollback=done_postlaunch"));
                }
                Err(reason) => format!("stage=peer_postlaunch reason={reason}"),
            }
        }
        Err(reason) => format!("stage=peer reason={reason}"),
    };
    continuation.log_create_retained(&format!("rollback=refused {refused}"));
    None
}

fn retained(stage: &'static str, session: Option<Uuid>) -> Result<OwnedPeerWakeStep, String> {
    Ok(RetainedExit::step(stage, session))
}

/// #3263 - Admitted-stage exit before any create call: roll the owner back so a
/// retry can admit, then end the wake with a counted error.
async fn end_before_publish(
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    manager: &SessionManager,
    pty: &Arc<Mutex<PtyManager>>,
    stage: &'static str,
) -> Result<OwnedPeerWakeStep, String> {
    let base = format!("{ERR_WAKE_RETAINED}: stage={stage}");
    let done = continuation
        .rollback_failed_create(manager, pty, &base)
        .await;
    Err(format!(
        "{base} rollback={}",
        if done { "done" } else { "refused" }
    ))
}

fn replacement_delivery(execution: &OwnedPeerWakeExecution) -> OutboxMessage {
    let mut delivered = execution.message.clone();
    if execution.flags_present {
        if let Some(spawn) = execution.request.resolved_spawn.as_ref() {
            delivered.effective_agent_id = Some(spawn.trusted_agent_id.clone());
            delivered.effective_profile = Some(spawn.profile_resolution.effective_profile.clone());
            delivered.profile_fallback_applied = spawn.profile_resolution.fallback_applied;
        } else {
            delivered.effective_agent_id = execution.resolved_command.agent_id.clone();
        }
    }
    delivered
}

fn replacement_target_ownership(
    execution: &OwnedPeerWakeExecution,
) -> Result<crate::api::message_store::PtyInputTargetOwnership<'_>, String> {
    execution
        .gate
        .target_ownership(
            &execution.message.to,
            execution.stripe.as_ref().ok_or("missingTargetStripe")?,
            execution.exact.as_ref().ok_or("missingTargetOwnership")?,
        )
        .map_err(|_| "invalidTargetCreateOwnership".to_string())
}

#[cfg(test)]
enum PeerReplacementFixture {
    NotUsed,
    Retained,
    Created(Box<Result<crate::session::create_contracts::OwnedReplacementCreateStep, String>>),
}

#[cfg(test)]
async fn execute_peer_replacement_fixture<S: MailboxHost>(
    app: &S,
    execution: &mut OwnedPeerWakeExecution,
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    fixture: Option<Arc<crate::session::selection::ReplacementFixtureControl>>,
) -> PeerReplacementFixture {
    let Some(control) = fixture.filter(|control| {
        !control
            .ticket_only
            .load(std::sync::atomic::Ordering::Acquire)
    }) else {
        return PeerReplacementFixture::NotUsed;
    };
    let (Some(exact), Some(stripe)) = (execution.exact.take(), execution.stripe.take()) else {
        return PeerReplacementFixture::Retained;
    };
    let Some(coordinator) = app.selection_opt() else {
        return PeerReplacementFixture::Retained;
    };
    let input = crate::session::create_contracts::fixture::FixtureReplacementInput {
        request: execution.request.clone(),
        continuation: continuation.clone().with_fixture_control(control.clone()),
        lease: crate::session::create_contracts::fixture::FixtureReplacementLease::OrdinaryMoved(
            crate::session::create_contracts::fixture::FixturePtyCutLease {
                gate: execution.gate.clone(),
                target: execution.message.to.clone(),
                exact,
                stripe,
            },
        ),
    };
    let Some(result) = coordinator
        .submit_inline_replacement_fixture(input, control)
        .await
    else {
        return PeerReplacementFixture::Retained;
    };
    let Some(lease) = result.ordinary_lease else {
        return PeerReplacementFixture::Retained;
    };
    if !Arc::ptr_eq(&lease.gate, &execution.gate) || lease.target != execution.message.to {
        return PeerReplacementFixture::Retained;
    }
    execution.exact = Some(lease.exact);
    execution.stripe = Some(lease.stripe);
    PeerReplacementFixture::Created(Box::new(result.outcome))
}

async fn peer_candidate_carry(
    session_mgr: &Arc<tokio::sync::RwLock<SessionManager>>,
    session_id: Uuid,
) -> (
    Option<String>,
    Option<crate::session::session::SessionCommunication>,
) {
    let mgr = session_mgr.read().await;
    mgr.get_session(session_id).await.map_or((None, None), |s| {
        (s.telegram_bot_id.clone(), s.communication.clone())
    })
}

impl MailboxPoller {
    #[cfg(test)]
    fn peer_replacement_fixture_context(
        &self,
        execution: &OwnedPeerWakeExecution,
    ) -> (
        Option<Arc<crate::session::selection::ReplacementFixtureControl>>,
        crate::session::selection::OwnedReplacementContinuation,
    ) {
        let fixture_control = self
            .test_hooks
            .as_ref()
            .and_then(MailboxTestHooks::replacement_fixture_control);
        let fixture_continuation = match &fixture_control {
            Some(control) => execution
                .continuation
                .clone()
                .with_fixture_control(control.clone()),
            None => execution.continuation.clone(),
        };
        (fixture_control, fixture_continuation)
    }

    async fn peer_wake_candidates<S: super::pty_observation::PtyAuthorityState + ?Sized>(
        &self,
        app: &S,
        msg: &OutboxMessage,
    ) -> (Vec<(Uuid, crate::session::session::SessionStatus)>, bool) {
        // Issue #223: enumerate ALL viable CWD candidates (PTY-liveness filtered)
        // with their captured status, plus a had_any_match flag for the phantoms-
        // only AC5-preservation path (grinch G.H2). Iterate so a stale-Running
        // phantom no longer blocks delivery to the live Idle recipient at the
        // same CWD; defer Exited destroys until later Inject attempts fail
        // (grinch G.H1) — preserves AC5's "first Exited wins respawn slot".
        //
        // #293: Root Agent recipient uses the `is_root_agent` flag lookup,
        // not CWD-FQN match, since `agent_fqn_from_path(ac-root-agent)` does
        // not produce `ROOT_AGENT_SENDER`. Exited records are filtered out by
        // `find_root_session_candidate` so the deferred-destroy block never
        // fires on a user-launched session.
        if crate::config::root_agent::is_root_agent_target(&msg.to) {
            match self.find_root_session_candidate(app).await {
                Some(pair) => (vec![pair], true),
                None => (Vec::new(), false),
            }
        } else if crate::config::temp_rooms::is_temp_room_address(&msg.to) {
            match self.find_temp_room_session_candidate(app, &msg.to).await {
                Some(pair) => (vec![pair], true),
                None => (Vec::new(), false),
            }
        } else {
            self.find_live_candidates(app, &msg.to).await
        }
    }

    pub(crate) async fn execute_owned_peer_replacement<S: MailboxHost>(
        &self,
        app: &S,
        pty: &Arc<Mutex<PtyManager>>,
        execution: &mut OwnedPeerWakeExecution,
    ) -> Result<OwnedPeerWakeStep, String> {
        #[cfg(test)]
        let (fixture, fixture_continuation) = self.peer_replacement_fixture_context(execution);

        #[cfg(test)]
        let continuation = &fixture_continuation;
        #[cfg(not(test))]
        let continuation = &execution.continuation;
        #[cfg(test)]
        if !continuation
            .fixture_reached(crate::session::selection::ReplacementFixtureCut::SourceCoreEntered)
            .await
        {
            return retained("fixture_core_entered", None);
        }
        let manager = app.pty_sessions().read().await.clone();
        if !continuation.validate_source().await {
            return end_before_publish(continuation, &manager, pty, "source_invalid").await;
        }
        if !prepare_replacement_context(execution, continuation, &manager, pty).await? {
            return end_before_publish(continuation, &manager, pty, "context_not_prepared").await;
        }
        #[cfg(test)]
        let fixture_created =
            match execute_peer_replacement_fixture(app, execution, continuation, fixture).await {
                PeerReplacementFixture::Retained => return retained("fixture_retained", None),
                PeerReplacementFixture::Created(created) => Some(*created),
                PeerReplacementFixture::NotUsed => None,
            };
        #[cfg(not(test))]
        let fixture_created = None;
        let created = match fixture_created {
            Some(created) => created,
            None => {
                let proof = replacement_target_ownership(execution)?;
                app.create_owned_response_replacement(
                    execution.request.clone(),
                    continuation.clone(),
                    &proof,
                )
                .await
            }
        };

        if let crate::session::create_contracts::OwnedReplacementCreateStep::Retained = created? {
            if let Some(error) = rollback_retained_create(continuation, &manager, pty).await {
                return Err(error);
            }
            return retained("create_retained", None);
        }
        let Some((info, id, effect)) =
            begin_replacement_work_transfer(continuation, &manager, pty).await
        else {
            return retained("work_transfer_unavailable", None);
        };
        if info.telegram_bot_id.is_some() {
            self.attach_persisted_telegram_for_wake(app, id, info.telegram_bot_id.as_deref())
                .await;
        }
        let settle = match self.wait_for_spawned_wake_idle(app, id).await {
            Ok(settle) => settle,
            Err(error) => {
                retain_after_transfer_error(effect, continuation, error);
                return retained("settle_failed", Some(id));
            }
        };
        if continuation
            .refresh_completion_info(&manager, pty)
            .await
            .is_none()
        {
            // The bridge/settle calls returned; no input was attempted. Keep
            // their known incomplete-work result instead of an unwind receipt.
            effect.complete(Err("replacement work stopped before input".into()));
            return retained("completion_info_lost", Some(id));
        }
        let injected = self
            .inject_wake_into_pty(
                app,
                id,
                &execution.message,
                execution.delivery,
                settle,
                (execution.response.as_ref(), Some(continuation)),
            )
            .await;
        if let Err(error) = injected {
            retain_after_transfer_error(effect, continuation, error);
            return retained("inject_failed", Some(id));
        }
        drop(execution.exact.take());
        drop(execution.stripe.take());
        continuation
            .finish_observed_work_transfer(&manager, pty, effect, true)
            .await;
        Ok(OwnedPeerWakeStep::Delivered(replacement_delivery(
            execution,
        )))
    }

    async fn try_inject_peer_candidate<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        delivery: (WakeDeliveryOrigin, bool),
        response: Option<&ResponseWakeWork>,
        session_id: Uuid,
        dispatch: (bool, bool),
    ) -> Result<Option<OutboxMessage>, String> {
        let (origin, comanaged) = delivery;
        let (logical_command, flags_present) = dispatch;
        if logical_command {
            let shell = {
                let session_mgr = app.pty_sessions();
                let mgr = session_mgr.read().await;
                mgr.get_session(session_id)
                    .await
                    .map(|session| session.shell)
            };
            let Some(shell) = shell else {
                log::warn!(
                    "[mailbox] wake: candidate {session_id} vanished during \
                    logical-command preflight, \
                    trying next"
                );
                return Ok(None);
            };
            if let Some(wire_value) = msg.command.as_deref() {
                resolve_remote_pty_command(&shell, wire_value)?;
            }
        }

        // (#1001 PR2 / B) Settle the live session to paste-ready before
        // injecting. The MEASURED live-path drop is the still-starting
        // case (100% here / 83% baseline, P2), which the alive_age
        // Starting route closes via the #611 settle. The established
        // fresh-idle guard is DEFENSIVE retention (bias-to-deliver, cannot
        // drop - the cap always injects), not a measured-drop closer; the
        // ~75% figure was PR1's COLD-SPAWN fresh-idle measurement, not this
        // established path. Busy/mid-turn and long-idle sessions inject at
        // once; only a freshly-idle established one waits the guard.
        // Best-effort - a vanished session just falls through to the
        // inject's own race handling below.
        let settle = self.settle_live_before_inject(app, session_id).await;
        match self
            .inject_wake_into_pty(
                app,
                session_id,
                msg,
                (origin, comanaged),
                settle,
                (response, None),
            )
            .await
        {
            Ok(()) => {
                // #1635-2 D1: a live target cannot apply dispatch
                // flags — deliver as today and annotate the receipt.
                // A plain wake stays byte-identical (no annotation).
                let mut delivered = msg.clone();
                if flags_present {
                    delivered.dispatch_not_applied = Some("live-target".to_string());
                }
                Ok(Some(delivered))
            }
            Err(e) if err_is_pty_session_missing(&e) => {
                // Race: PTY died between `find_live_candidates`
                // probe and `PtyManager::write`. Load-bearing
                // safety net for the dropped per-iteration
                // re-read (grinch G.M2). Try the next candidate.
                // Flag the race for the post-loop AC5 promotion
                // (grinch HIGH-1) — if every Inject candidate
                // races to dead, the spawn-persistent fall-through
                // must still set spawn_with_resume.
                log::warn!(
                    "[mailbox] wake: candidate {session_id} died after liveness probe ({e}), \
                    trying next"
                );
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    async fn exited_candidate_carry<S: MailboxHost>(
        &self,
        app: &S,
        session_id: Uuid,
        wait: Option<&super::poller::ReplacementWait<'_>>,
    ) -> Result<
        (
            Option<String>,
            Option<crate::session::session::SessionCommunication>,
        ),
        String,
    > {
        let session_mgr = app.pty_sessions();
        let carry = peer_candidate_carry(session_mgr, session_id);
        Ok(if let Some(w) = wait {
            #[cfg(test)]
            {
                let barrier = self
                    .test_hooks
                    .as_ref()
                    .and_then(|h| h.replacement.lock().unwrap().barrier.take());
                if let Some(gate) = barrier {
                    self.observe_wait(w, "between");
                    w.run(gate).await?.unwrap();
                }
                self.observe_wait(w, "carry");
            }
            let value = w.run(carry).await?;
            w.check()?;
            value
        } else {
            carry.await
        })
    }

    pub(super) async fn select_peer_wake_candidate<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        delivery: (WakeDeliveryOrigin, bool),
        response: Option<&ResponseWakeWork>,
        dispatch: (bool, bool),
        wait: Option<&super::poller::ReplacementWait<'_>>,
    ) -> Result<std::ops::ControlFlow<OutboxMessage, PeerWakeFallback>, String> {
        let (logical_command, flags_present) = dispatch;
        // Whether the spawn-fallback should allow provider auto-resume.
        // Default false: cold wake — no SessionManager record at this CWD.
        // Promoted to true in two paths below: (a) RespawnExited deferred-
        // destroy block, (b) phantoms-only fall-through (every CWD match
        // was a desync phantom — preserve any on-disk transcript via
        // auto-resume). See issue #223 round-1 resolution.
        //
        // MUST NOT be re-derived after `destroy_session_inner` runs: post-
        // destroy, the candidate would vanish from list_sessions and the
        // value would silently flip, regressing the deferred-non-coord
        // wake by losing `--continue`. Set the flag inside the candidate
        // loop only. See plan §4.5.a / round-1 G7 / round-3 R3.2.
        let mut spawn_with_resume = false;
        let mut pending_exited_destroy: Option<Uuid> = None;
        let mut pending_exited_telegram_bot_id: Option<String> = None;
        let mut pending_exited_communication: Option<
            crate::session::session::SessionCommunication,
        > = None;
        // HIGH-1 (Step-7 review): symmetric AC5 protection. Tracks whether
        // every iter'd Inject candidate hit the `err_is_pty_session_missing`
        // race arm — if so, the post-loop fall-through must still promote
        // spawn_with_resume so the on-disk transcript isn't abandoned. Same
        // outcome as grinch G.H2's phantoms-only path, just a different
        // upstream cause (race-killed siblings vs. desync phantoms).
        let mut lost_inject_to_race = false;

        let list = self.peer_wake_candidates(app, msg);
        let (candidates, had_any_match) = if let Some(w) = wait {
            #[cfg(test)]
            self.observe_wait(w, "list");
            let value = w.run(list).await?;
            w.check()?;
            value
        } else {
            list.await
        };

        for &(session_id, ref status) in &candidates {
            log::debug!("[mailbox] wake: candidate {session_id} captured-status={status:?}");

            match wake_action_for(status) {
                WakeAction::Inject => {
                    if let Some(w) = wait {
                        self.check_relisted_source(app, w).await?;
                        #[cfg(test)]
                        self.observe_wait(w, "inject");
                        w.check()?;
                    }
                    match self
                        .try_inject_peer_candidate(
                            app,
                            msg,
                            delivery,
                            response,
                            session_id,
                            (logical_command, flags_present),
                        )
                        .await?
                    {
                        Some(delivered) => {
                            #[cfg(test)]
                            if let Some(w) = wait {
                                self.observe_wait(w, "injected");
                            }
                            return Ok(std::ops::ControlFlow::Break(delivered));
                        }
                        None => {
                            if let Some(w) = wait {
                                w.check()?;
                            }
                            lost_inject_to_race = true;
                        }
                    }
                }
                WakeAction::RespawnExited => {
                    // Defer the destroy: an Inject candidate later in the list
                    // may succeed and avoid destroy+spawn entirely (grinch
                    // G.H1). Only the FIRST Exited's id is remembered —
                    // preserves AC5's "first Exited wins the respawn slot"
                    // semantic.
                    if pending_exited_destroy.is_none() {
                        pending_exited_destroy = Some(session_id);
                        let (bot_id, communication) =
                            self.exited_candidate_carry(app, session_id, wait).await?;
                        pending_exited_telegram_bot_id = bot_id;
                        // (#747) carry a restored raised hand across the
                        // destroy+respawn; the wake injection is not user input
                        // and must not clear it (#676).
                        pending_exited_communication = communication;
                        spawn_with_resume = true;
                        log::debug!(
                            "[mailbox] wake: deferring Exited destroy for {session_id} \
                            (status={status:?}) pending \
                            later Inject success"
                        );
                    }
                }
            }
        }

        // No Inject returned Ok. Three cases enable auto-resume on the spawn-
        // persistent fall-through:
        //   1. A deferred Exited destroy is pending (spawn_with_resume true).
        //   2. Candidate list empty BUT records existed in the manager — i.e.,
        //      every CWD-match was a non-Exited phantom. Spawning cold would
        //      abandon any on-disk transcript at the matched CWD (grinch G.H2
        //      AC5 micro-regression).
        //   3. Every viable Inject candidate died mid-flight (all hit the
        //      `err_is_pty_session_missing` race arm). Symmetric to case 2 —
        //      same AC5 outcome since cold spawn would abandon the transcript
        //      (grinch HIGH-1, Step-7 review).
        if pending_exited_destroy.is_none()
            && (candidates.is_empty() && had_any_match || lost_inject_to_race)
        {
            spawn_with_resume = true;
            log::debug!(
                "[mailbox] wake: all CWD candidates for '{}' are phantoms or lost to race; \
                enabling auto-resume on spawn-persistent",
                msg.to
            );
        }

        Ok(std::ops::ControlFlow::Continue((
            spawn_with_resume,
            pending_exited_destroy,
            pending_exited_telegram_bot_id,
            pending_exited_communication,
        )))
    }

    async fn spawn_peer_wake_fallback<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        plan: ResolvedWakeSpawnPlan,
        spawn_with_resume: bool,
        flags_present: bool,
    ) -> Result<SpawnedPeerWake, String> {
        let ResolvedWakeSpawnPlan {
            resolved_command,
            cwd,
            session_name,
            spawn_shell,
            spawn_args,
            spawn_label,
            configured_spawn,
            resolved_agent_host_shell,
        } = plan;
        let spawn_source = resolved_command.source.clone();
        let spawn_raw = resolved_command.raw_command.clone();

        log::info!(
            "[mailbox] wake: spawning '{}' from {}: raw_command={:?}, shell={:?}, args={:?}",
            msg.to,
            spawn_source,
            spawn_raw,
            spawn_shell,
            spawn_args
        );

        if let Some(spawn) = configured_spawn.as_ref() {
            crate::config::agent_command::prepare_agent_spawn_command(spawn)?;
        }
        // #1635-2 D4: `configured_spawn` is moved into the spawn below; keep a
        // clone so the delivered-receipt annotation can read the trusted agent
        // id and the profile resolution that actually launched.
        let configured_spawn_for_annotation = configured_spawn.clone();
        let info = self
            .spawn_wake_session(
                app,
                msg,
                &resolved_command,
                cwd,
                session_name,
                spawn_with_resume,
                flags_present, // D5: dispatch-flag wakes suppress tooling writes
                spawn_shell.clone(),
                spawn_args.clone(),
                spawn_label,
                configured_spawn,
                resolved_agent_host_shell,
            )
            .await
            .map_err(|e| {
                format!(
                    "Failed to spawn session for '{}': command from {} resolved raw_command={:?}, \
                    shell={:?}, args={:?}: {}",
                    msg.to, spawn_source, spawn_raw, spawn_shell, spawn_args, e
                )
            })?;

        let session_id =
            Uuid::parse_str(&info.id).map_err(|e| format!("Failed to parse session id: {e}"))?;

        Ok((
            session_id,
            configured_spawn_for_annotation,
            resolved_command,
        ))
    }

    async fn finish_peer_wake_fallback<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        delivery: (WakeDeliveryOrigin, bool),
        response: Option<&ResponseWakeWork>,
        restored: (
            Option<String>,
            Option<Uuid>,
            Option<crate::session::session::SessionCommunication>,
        ),
        spawned: (bool, SpawnedPeerWake),
    ) -> Result<OutboxMessage, String> {
        let (origin, comanaged) = delivery;
        let (
            pending_exited_telegram_bot_id,
            mut pending_exited_orphan_to_clear,
            mut pending_exited_communication,
        ) = restored;
        let (flags_present, (session_id, configured_spawn_for_annotation, resolved_command)) =
            spawned;
        if pending_exited_telegram_bot_id.is_some() {
            self.attach_persisted_telegram_for_wake(
                app,
                session_id,
                pending_exited_telegram_bot_id.as_deref(),
            )
            .await;
        }

        // (#747) Single-carrier rule. If the deferred destroy failed, the
        // orphan Exited record still holds the restored hand while the carry
        // below plants it on the new session. Clear the orphan's copy now
        // (the spawn succeeded, so the live session is the carrier) and tell
        // the frontend; otherwise the stale orphan badge survives attending
        // the live session, and deduplicate (name+cwd, first-kept) can
        // persist the orphan's Exited+hand row, resurrecting an already
        // attended hand on the next restart.
        if let Some(orphan_id) = pending_exited_orphan_to_clear.take() {
            let cleared = {
                let session_mgr = app.pty_sessions();
                let mgr = session_mgr.read().await;
                mgr.clear_communication_if_kind(orphan_id, SessionCommunicationKind::RaiseHand)
                    .await
            };
            if cleared {
                app.publish(orphan_id, None);
            }
        }

        // (#747) Re-apply a raised hand carried from the destroyed dormant
        // record. spawn_with_resume is true on this path (set in the
        // RespawnExited arm), so the resumed conversation keeps its pending
        // user-attention marker until real user input.
        if let Some(communication) = pending_exited_communication.take() {
            let session_mgr = app.pty_sessions();
            let restored = {
                let mgr = session_mgr.read().await;
                mgr.restore_communication(session_id, communication.clone())
                    .await
            };
            if restored {
                app.publish(session_id, Some(&communication));
            }
        }

        let settle = self.wait_for_spawned_wake_idle(app, session_id).await?;

        // Inject message — interactive mode (session persists, user sees reply instructions)
        self.inject_wake_into_pty(
            app,
            session_id,
            msg,
            (origin, comanaged),
            settle,
            (response, None),
        )
        .await?;

        // #1635-2 D4: the delivered JSON reports the effective agent and
        // profile when dispatch flags were honored on this spawn. When the
        // agent is not configured (no trusted spawn), only the resolved agent
        // id is annotated; profile fields stay absent.
        let mut delivered = msg.clone();
        if flags_present {
            if let Some(spawn) = configured_spawn_for_annotation.as_ref() {
                delivered.effective_agent_id = Some(spawn.trusted_agent_id.clone());
                delivered.effective_profile =
                    Some(spawn.profile_resolution.effective_profile.clone());
                delivered.profile_fallback_applied = spawn.profile_resolution.fallback_applied;
            } else {
                delivered.effective_agent_id = resolved_command.agent_id.clone();
            }
        }
        Ok(delivered)
    }

    pub(crate) async fn deliver_peer_wake_fallback<S: MailboxHost>(
        &self,
        app: &S,
        msg: &OutboxMessage,
        delivery: (WakeDeliveryOrigin, bool),
        response: Option<&ResponseWakeWork>,
        dispatch: (bool, bool),
        fallback: PeerWakeFallback,
    ) -> Result<OutboxMessage, String> {
        let (logical_command, flags_present) = dispatch;
        let (
            spawn_with_resume,
            pending_exited_destroy,
            pending_exited_telegram_bot_id,
            pending_exited_communication,
        ) = fallback;
        // (#747) Set only when the deferred destroy FAILS: the orphan Exited
        // record then still holds the restored hand and must be cleared once
        // the replacement spawn succeeds (single-carrier rule, 5d).
        let mut pending_exited_orphan_to_clear: Option<Uuid> = None;
        // No viable Inject candidate succeeded, so the fallback would spawn a
        // persistent session. Root Agent remains user-launched only.
        log::info!(
            "[mailbox] wake: no active session for '{}', spawning persistent session",
            msg.to
        );
        if crate::config::temp_rooms::is_temp_room_address(&msg.to) {
            return Err(format!(
                "Temporary Room '{}' has no running session; start it from the sidebar first",
                msg.to
            ));
        }
        if crate::config::root_agent::is_root_agent_target(&msg.to) {
            let restoring = app
                .restore_required()
                .0
                .load(std::sync::atomic::Ordering::SeqCst);
            return if restoring {
                Err(format!(
                    "Root Agent session not yet restored for '{}'; daemon restart in progress — \
                    will retry.",
                    msg.to
                ))
            } else {
                Err(format!(
                    "No live Root Agent session for '{}'. The Root Agent must be running locally \
                    to receive messages — ask the user to launch it.",
                    msg.to
                ))
            };
        }

        // A logical action must be mapped against the exact carried spawn shell
        // before an Exited record is destroyed or provider directories are made.
        let mut spawn_plan = if logical_command {
            let plan = self.resolve_wake_spawn_plan(app, msg).await?;
            if let Some(wire_value) = msg.command.as_deref() {
                resolve_remote_pty_command(&plan.spawn_shell, wire_value)?;
            }
            Some(plan)
        } else {
            None
        };

        if let Some(exited_id) = pending_exited_destroy {
            log::debug!(
                "[mailbox] wake: executing deferred destroy for Exited candidate {exited_id}"
            );
            if let Err(e) = self.destroy_exited_wake_session(app, exited_id).await {
                // Best-effort. Orphan SessionManager record lingers until AC3's
                // runtime-dedup path (`#223-fu1`) drains it. spawn-persistent
                // below still fires with the correct spawn_with_resume flag.
                // (grinch G.M5 option (c).)
                log::error!(
                    "[mailbox] wake: failed to destroy exited session {exited_id} \
                    (orphan will linger until \
                    AC3): {e}"
                );
                // (#747) The orphan Exited record still holds its restored
                // raised hand. Do NOT clear it here: if the spawn below also
                // fails, the orphan must stay the sole carrier (the hand is
                // not lost with the failed wake). Remember it so 5d moves the
                // hand to the new session once the spawn succeeds.
                pending_exited_orphan_to_clear = Some(exited_id);
            }
        }

        // Normal messages retain their original ordering: resolve the plan only
        // after any deferred Exited destroy. Logical actions already carry the
        // read-only plan proven safe above.
        if spawn_plan.is_none() {
            spawn_plan = Some(self.resolve_wake_spawn_plan(app, msg).await?);
        }
        let plan = spawn_plan
            .ok_or_else(|| "Internal error: wake spawn plan was not resolved".to_string())?;
        let spawned = self
            .spawn_peer_wake_fallback(app, msg, plan, spawn_with_resume, flags_present)
            .await?;
        self.finish_peer_wake_fallback(
            app,
            msg,
            delivery,
            response,
            (
                pending_exited_telegram_bot_id,
                pending_exited_orphan_to_clear,
                pending_exited_communication,
            ),
            (flags_present, spawned),
        )
        .await
    }

    /// Deliver a validated AgentsCommander-generated notice through the existing wake,
    /// resume, background-spawn, settle, and canonical injection plumbing. No serialized
    /// message field can select this path.
    pub(crate) async fn deliver_internal_system_notice<S: MailboxHost>(
        &self,
        app: &S,
        target: InternalSystemTarget,
        notice: InternalSystemNotice,
        cancellation: CancellationToken,
        guard: InternalNoticeGuard,
    ) -> Result<(), String> {
        self.deliver_wake_engine(
            app,
            WakeDelivery::InternalSystem {
                target,
                notice,
                cancellation,
                guard,
            },
        )
        .await
        .map(|_| ())
    }
}

/// Refreshes the replacement's completion info, resolves its bound session id and
/// starts the work-transfer receipt, in that order. `None` means retain.
async fn begin_replacement_work_transfer(
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    manager: &SessionManager,
    pty: &Arc<Mutex<PtyManager>>,
) -> Option<(
    crate::session::session::SessionInfo,
    Uuid,
    crate::session::selection::LifecycleEffectGuard,
)> {
    use crate::session::selection::LifecycleEffectSlot;
    let info = continuation.refresh_completion_info(manager, pty).await?;
    let id = continuation
        .binding()
        .map(PendingCreateBinding::session_id)?;
    // Start the work receipt only after its initial current-B checks. A
    // failed preflight has reached no bridge, settle or input effect.
    let effect = continuation.start_effect(LifecycleEffectSlot::WorkTransfer)?;
    Some((info, id, effect))
}

/// Completes the work-transfer receipt with `error` and records it as retained work.
fn retain_after_transfer_error(
    effect: crate::session::selection::LifecycleEffectGuard,
    continuation: &crate::session::selection::OwnedReplacementContinuation,
    error: String,
) {
    effect.complete(Err(error.clone()));
    continuation.note_retained_work(error);
}
