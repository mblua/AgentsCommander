//! Unit tests for `EntryClaim`, `ReplacementProgress`, `ReplacementState`, and
//! `ReplacementFixtureOwnerObservation` projections.

use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::config::sessions_persistence::PublishedCarrier;
use crate::path_identity::verify_directory;
use crate::pty::backend::SessionBackendKind;
use crate::session::manager::SessionManager;
use crate::session::selection::envelope::OwnedReplacementContinuation;
use crate::session::selection::replacement_fixture::{shutdown_work, ReplacementFixtureControl};
use crate::session::selection::{port_test_binding, SelectionCoordinator};
use crate::session::session::Session;

struct TestReplacement {
    _cwd: TempDir,
    coordinator: SelectionCoordinator,
    previous: Session,
    binding: PendingCreateBinding,
    owner: Arc<ReplacementOwner>,
    executor_nonce: Uuid,
    continuation: OwnedReplacementContinuation,
}

async fn make_test_replacement() -> TestReplacement {
    let cwd = tempfile::tempdir().unwrap();
    let cwd_str = cwd.path().to_str().unwrap().to_string();
    let manager = SessionManager::new();
    let previous = manager
        .create_session(
            "shell".into(),
            Vec::new(),
            cwd_str.clone(),
            None,
            None,
            Vec::new(),
            false,
            SessionBackendKind::LocalProcess,
        )
        .await
        .unwrap();
    let coordinator = SelectionCoordinator::new(
        Arc::new(tokio::sync::RwLock::new(manager)),
        CancellationToken::new(),
    );
    coordinator.port_test_running_unstarted();
    let binding = port_test_binding(Uuid::new_v4());
    let descriptor = ResolvedReplacement {
        target: "replacement-test-target".into(),
        directory: cwd.path().to_path_buf(),
        carrier: PublishedCarrier::isolated_for_shutdown(previous.id, cwd.path().to_path_buf()),
        shell: previous.shell.clone(),
        shell_args: previous.shell_args.clone(),
        requested_agent_id: None,
        requested_profile: None,
        launch_recipe: serde_json::Value::Null,
        cwd_identity: verify_directory(cwd.path()).unwrap().into(),
        replica_identity: None,
        cwd: cwd_str,
        backend: previous.backend_kind,
        previous: previous.clone(),
        work: shutdown_work("test-msg".into()),
    };
    let prepared = coordinator.prepare_owned_replacement(descriptor, binding);
    let owner = prepared.owner;
    let executor_nonce = prepared.executor_nonce;
    let continuation = OwnedReplacementContinuation {
        owner: Arc::clone(&owner),
        coordinator: Arc::downgrade(&coordinator.inner),
        executor_nonce,
        source_validation: None,
        fixture: None,
    };
    TestReplacement {
        _cwd: cwd,
        coordinator,
        previous,
        binding,
        owner,
        executor_nonce,
        continuation,
    }
}

fn claim_flags(claim: EntryClaim) -> (bool, bool, bool) {
    (
        claim.reached(),
        claim.sidecar_released(),
        claim.is_released(),
    )
}

fn advance_commit_to_work_transferred(p: &mut ReplacementProgress) {
    p.phase = ReplacementPhase::Initial;
    assert!(p.phase.mark_activity_completed());
    assert!(p.phase.mark_retired());
    assert!(p.phase.mark_retirement_cleanup_completed());
    assert!(p.phase.mark_commit_preparing_released());
    assert!(p.phase.mark_work_transferred());
}

fn advance_commit_to_settled(p: &mut ReplacementProgress) {
    advance_commit_to_work_transferred(p);
    assert!(p.phase.mark_reservations_released());
}

fn advance_rollback_to_settled(p: &mut ReplacementProgress) {
    p.phase = ReplacementPhase::Initial;
    assert!(p.phase.mark_rollback_preparing_released());
    assert!(p.phase.mark_rolled_back());
    assert!(p.phase.mark_rollback_settled());
}

fn completed_effect(outcome: Result<Option<&str>, &str>) -> OwnedEffectState {
    OwnedEffectState::Completed {
        attempt: Uuid::new_v4(),
        outcome: outcome
            .map(|value| value.map(str::to_owned))
            .map_err(str::to_owned),
    }
}

async fn init_wake_rollback_case() -> (TestReplacement, Uuid, LifecycleEffectGuard) {
    let tr = make_test_replacement().await;
    let claim = Uuid::new_v4();
    {
        let mut state = tr.owner.state.lock().unwrap();
        state.stage = ReplacementStage::PendingCreate;
        state.completion = Some(Err("x".into()));
        let p = state.replacement.as_mut().unwrap();
        p.cleanup = ReplacementCleanupAuthority::Claimed(claim);
        p.source_executor = SourceExecutorObservation::Active;
        assert!(p.phase.mark_rollback_preparing_released());
    }
    let effect = tr
        .continuation
        .start_effect(LifecycleEffectSlot::PendingRollback)
        .unwrap();
    (tr, claim, effect)
}

fn assert_claim_row(
    initial: EntryClaim,
    base: (bool, bool, bool),
    claim_exp: (bool, bool, bool),
    sidecar_exp: (bool, bool, bool),
    settle_exp: (bool, bool, bool),
) {
    assert_eq!(claim_flags(initial), base);
    let mut c = initial;
    c.record_claim(false);
    assert_eq!(claim_flags(c), base);
    c.record_claim(true);
    assert_eq!(claim_flags(c), claim_exp);

    let mut s = initial;
    s.record_sidecar_release(false);
    assert_eq!(claim_flags(s), base);
    s.record_sidecar_release(true);
    assert_eq!(claim_flags(s), sidecar_exp);

    let mut t = initial;
    t.settle();
    assert_eq!(claim_flags(t), settle_exp);
}

#[test]
fn entry_claim_state_machine_covers_all_transitions_and_post_settle_immutability() {
    use EntryClaim as C;
    let sr = |claim_reached| C::SidecarReleased { claim_reached };
    let rel = |sidecar_released| C::Released { sidecar_released };

    let default = C::default();
    assert!(matches!(default, C::Unclaimed));
    assert_eq!(claim_flags(default), (false, false, false));

    let fff = (false, false, false);
    let tff = (true, false, false);
    let ftf = (false, true, false);
    let ttf = (true, true, false);
    let fft = (false, false, true);
    let ftt = (false, true, true);
    assert_claim_row(C::Unclaimed, fff, tff, ftf, fft);
    assert_claim_row(C::Claimed, tff, tff, ttf, tff);
    assert_claim_row(sr(false), ftf, ttf, ftf, ftt);
    assert_claim_row(sr(true), ttf, ttf, ttf, ftt);
    assert_claim_row(rel(false), fft, fft, ftt, fft);
    assert_claim_row(rel(true), ftt, ftt, ftt, ftt);

    let mut settled = C::Unclaimed;
    settled.settle();
    assert!(matches!(
        settled,
        C::Released {
            sidecar_released: false
        }
    ));
    settled.record_claim(true);
    settled.settle();
    assert!(settled.is_released() && !settled.sidecar_released() && !settled.reached());
    settled.record_sidecar_release(true);
    settled.record_claim(true);
    settled.settle();
    assert!(settled.is_released() && settled.sidecar_released() && !settled.reached());
}

#[tokio::test]
async fn complete_wake_rollback_rejects_unproven_state_without_mutating_rollback_flag() {
    let (tr1, claim1, effect1) = init_wake_rollback_case().await;
    let attempt1 = effect1.attempt;
    assert_eq!(
        tr1.continuation
            .complete_wake_rollback(Ok(()), effect1, tr1.binding, claim1),
        Ok(())
    );
    {
        let state1 = tr1.owner.state.lock().unwrap();
        assert!(state1.replacement.as_ref().unwrap().is_rollback_completed());
        assert_eq!(
            state1.wake_rollback(tr1.executor_nonce, tr1.binding, None),
            Some((claim1, attempt1))
        );
    }

    let (tr2, claim2, effect2) = init_wake_rollback_case().await;
    tr2.owner
        .state
        .lock()
        .unwrap()
        .replacement
        .as_mut()
        .unwrap()
        .source_executor = SourceExecutorObservation::Stopped;
    assert_eq!(
        tr2.continuation
            .complete_wake_rollback(Ok(()), effect2, tr2.binding, claim2),
        Err("rollback-proof")
    );
    {
        let mut state2 = tr2.owner.state.lock().unwrap();
        let p = state2.replacement.as_mut().unwrap();
        assert!(!p.is_rollback_completed() && p.is_preparing_released());
        p.source_executor = SourceExecutorObservation::Active;
        assert!(state2
            .wake_rollback(tr2.executor_nonce, tr2.binding, None)
            .is_none());
    }

    let (tr3, claim3, effect3) = init_wake_rollback_case().await;
    assert_eq!(
        tr3.continuation
            .complete_wake_rollback(Err("abort"), effect3, tr3.binding, claim3),
        Err("abort")
    );
    let state3 = tr3.owner.state.lock().unwrap();
    assert!(matches!(
        &state3.effects[LifecycleEffectSlot::PendingRollback as usize],
        OwnedEffectState::Completed { outcome: Err(e), .. } if e == "abort"
    ));
    assert!(!state3.replacement.as_ref().unwrap().is_rollback_completed());
}

#[tokio::test]
async fn replacement_proof_distinguishes_milestones_and_rejects_cross_track_states() {
    let tr = make_test_replacement().await;
    let mut state = tr.owner.state.lock().unwrap();
    state.publication_observed = true;
    state.envelope_released = true;

    state.stage = ReplacementStage::Completed;
    assert_eq!(state.replacement_proof(), Err("work-not-transferred"));

    advance_commit_to_work_transferred(state.replacement.as_mut().unwrap());
    assert_eq!(state.replacement_proof(), Err("reservations-held"));

    advance_rollback_to_settled(state.replacement.as_mut().unwrap());
    assert_eq!(state.replacement_proof(), Err("not-retired"));

    state.stage = ReplacementStage::RolledBack;
    state.completion = Some(Err("x".into()));
    {
        let p = state.replacement.as_mut().unwrap();
        p.committed = None;
        advance_commit_to_settled(p);
    }
    assert_eq!(state.replacement_proof(), Err("rollback-incomplete"));

    state.stage = ReplacementStage::Completed;
    assert_eq!(state.replacement_proof(), Ok(()));
    let p = state.replacement.as_ref().unwrap();
    assert!(p.is_settled_for_transfer() && p.is_commit_preparing_released());

    state.stage = ReplacementStage::RolledBack;
    state.completion = Some(Err("x".into()));
    {
        let p = state.replacement.as_mut().unwrap();
        p.committed = None;
        advance_rollback_to_settled(p);
    }
    assert_eq!(state.replacement_proof(), Ok(()));
    let p = state.replacement.as_ref().unwrap();
    assert!(!p.is_settled_for_transfer() && !p.is_commit_preparing_released());

    let p = state.replacement.as_mut().unwrap();
    p.phase = ReplacementPhase::Initial;
    assert!(p.phase.mark_activity_completed());
    assert!(p.phase.mark_retired());
    assert!(p.phase.mark_retirement_cleanup_completed());
    assert!(!p.is_commit_preparing_released());
    assert!(p.phase.mark_commit_preparing_released());
    assert!(p.is_commit_preparing_released());
}

#[tokio::test]
async fn record_retirement_requires_previous_row_removal() {
    let tr = make_test_replacement().await;
    assert!(tr
        .owner
        .state
        .lock()
        .unwrap()
        .replacement
        .as_mut()
        .unwrap()
        .phase
        .mark_activity_completed());

    assert_eq!(
        tr.continuation
            .record_retirement(CommitResult::default(), tr.previous.id),
        None
    );
    {
        let state = tr.owner.state.lock().unwrap();
        let p = state.replacement.as_ref().unwrap();
        assert!(!p.phase.retired() && p.retirement_result.is_some());
    }

    let removed = CommitResult {
        removed_rows: vec![SessionInfo::from(&tr.previous)],
        ..CommitResult::default()
    };
    assert_eq!(
        tr.continuation.record_retirement(removed, tr.previous.id),
        Some(())
    );
    assert!(tr
        .owner
        .state
        .lock()
        .unwrap()
        .replacement
        .as_ref()
        .unwrap()
        .phase
        .retired());
}

fn phase_flags(p: ReplacementPhase) -> [bool; 7] {
    [
        p.activity_completed(),
        p.retired(),
        p.retirement_cleanup_completed(),
        p.preparing_released(),
        p.rollback_completed(),
        p.work_transferred(),
        p.reservations_released(),
    ]
}

#[tokio::test]
async fn replacement_phase_enforces_exact_order_and_matches_seven_bool_projections() {
    use ReplacementPhase as P;
    assert_eq!(P::default(), P::Initial);
    let tr = make_test_replacement().await;
    let mut state = tr.owner.state.lock().unwrap();
    let p = state.replacement.as_mut().unwrap();
    let (f, t) = (false, true);
    let rows = [
        (P::Initial, [f, f, f, f, f, f, f], f, f),
        (P::ActivityCompleted, [t, f, f, f, f, f, f], f, f),
        (P::Retired, [t, t, f, f, f, f, f], f, f),
        (P::RetirementCleaned, [t, t, t, f, f, f, f], f, f),
        (P::PreparingReleased, [t, t, t, t, f, f, f], f, t),
        (P::WorkTransferred, [t, t, t, t, f, t, f], f, t),
        (P::Settled, [t, t, t, t, f, t, t], t, t),
        (P::RollbackPreparingReleased, [f, f, f, t, f, f, f], f, f),
        (P::RolledBack, [f, f, f, t, t, f, f], f, f),
        (P::RollbackSettled, [f, f, f, t, t, t, t], f, f),
    ];
    for (phase, flags, settled, commit_prep) in rows {
        assert_eq!(phase_flags(phase), flags, "flags for {phase:?}");
        p.phase = phase;
        assert_eq!(p.is_settled_for_transfer(), settled, "settled {phase:?}");
        assert_eq!(p.is_commit_preparing_released(), commit_prep, "{phase:?}");
    }
    type Step = fn(&mut ReplacementPhase) -> bool;
    let steps: [(Step, P, P); 9] = [
        (P::mark_activity_completed, P::Initial, P::ActivityCompleted),
        (P::mark_retired, P::ActivityCompleted, P::Retired),
        (
            P::mark_retirement_cleanup_completed,
            P::Retired,
            P::RetirementCleaned,
        ),
        (
            P::mark_commit_preparing_released,
            P::RetirementCleaned,
            P::PreparingReleased,
        ),
        (
            P::mark_work_transferred,
            P::PreparingReleased,
            P::WorkTransferred,
        ),
        (
            P::mark_reservations_released,
            P::WorkTransferred,
            P::Settled,
        ),
        (
            P::mark_rollback_preparing_released,
            P::Initial,
            P::RollbackPreparingReleased,
        ),
        (
            P::mark_rolled_back,
            P::RollbackPreparingReleased,
            P::RolledBack,
        ),
        (P::mark_rollback_settled, P::RolledBack, P::RollbackSettled),
    ];
    let (mut valid, mut invalid) = (0usize, 0usize);
    for (start, ..) in rows {
        for (i, &(step, from, to)) in steps.iter().enumerate() {
            let mut cur = start;
            let ok = step(&mut cur);
            if start == from {
                assert!(ok && cur == to, "{start:?} step {i} -> {to:?}");
                valid += 1;
            } else {
                assert!(!ok && cur == start, "{start:?} step {i} stayed {cur:?}");
                invalid += 1;
            }
        }
    }
    assert_eq!((valid, invalid), (9, 81));
}

fn assert_source_and_cleanup_projections(
    tr: &TestReplacement,
    control: &ReplacementFixtureControl,
) {
    use ReplacementCleanupAuthority as A;
    use SourceExecutorObservation as S;
    let observe = || control.observe_owner(&tr.coordinator).unwrap();

    for (source, expected) in [
        (S::NotStarted, (false, false, false, None)),
        (S::Active, (false, false, true, None)),
        (S::Stopped, (true, true, false, None)),
        (
            S::Returned { failed: false },
            (false, false, false, Some(false)),
        ),
        (
            S::Returned { failed: true },
            (false, true, false, Some(true)),
        ),
    ] {
        tr.owner
            .state
            .lock()
            .unwrap()
            .replacement
            .as_mut()
            .unwrap()
            .source_executor = source;
        let o = observe();
        let actual = (
            o.source_unwound(),
            o.source_stopped(),
            o.source_active(),
            o.source_returned_failed(),
        );
        assert_eq!(actual, expected);
    }

    for (cleanup, expected) in [
        (A::Executor(tr.executor_nonce), (false, false)),
        (A::Claimed(Uuid::new_v4()), (false, true)),
        (A::Disarmed, (true, false)),
        (A::Unknown, (false, false)),
    ] {
        tr.owner
            .state
            .lock()
            .unwrap()
            .replacement
            .as_mut()
            .unwrap()
            .cleanup = cleanup;
        let o = observe();
        assert_eq!((o.cleanup_disarmed(), o.cleanup_claimed()), expected);
    }
}

fn assert_effect_projections(tr: &TestReplacement, control: &ReplacementFixtureControl) {
    let observe = || control.observe_owner(&tr.coordinator).unwrap();
    for (carry, expected) in [
        (OwnedEffectState::NotStarted, (0, false, 0)),
        (completed_effect(Ok(None)), (1, false, 1)),
        (completed_effect(Err("other")), (1, false, 1)),
        (
            completed_effect(Err("carry recapture: newer B preserved")),
            (1, true, 1),
        ),
    ] {
        tr.owner.state.lock().unwrap().effects[LifecycleEffectSlot::Carry as usize] = carry;
        let o = observe();
        let actual = (
            o.carry_attempts(),
            o.carry_recaptured(),
            o.effects_started(),
        );
        assert_eq!(actual, expected);
    }

    for (rename, expected) in [
        (OwnedEffectState::NotStarted, (false, 1)),
        (completed_effect(Ok(Some("ok"))), (false, 2)),
        (completed_effect(Err("rename-err")), (true, 2)),
    ] {
        tr.owner.state.lock().unwrap().effects[LifecycleEffectSlot::CarrierRename as usize] =
            rename;
        let o = observe();
        assert_eq!((o.rename_failed(), o.effects_started()), expected);
    }
}

#[tokio::test]
async fn observe_owner_projects_source_cleanup_phase_and_effects() {
    let tr = make_test_replacement().await;
    tr.coordinator.insert_lifecycle_entry(&tr.owner).unwrap();
    let control = ReplacementFixtureControl::default();
    *control.identity.lock().unwrap() = Some((tr.owner.operation, tr.executor_nonce, tr.binding));
    let observe = || control.observe_owner(&tr.coordinator).unwrap();

    assert_source_and_cleanup_projections(&tr, &control);

    let o = observe();
    assert!(!o.preparing_released() && !o.rollback_completed() && !o.transferred());
    {
        let mut state = tr.owner.state.lock().unwrap();
        let p = state.replacement.as_mut().unwrap();
        assert!(p.phase.mark_rollback_preparing_released());
        assert!(p.phase.mark_rolled_back());
    }
    let o = observe();
    assert!(o.preparing_released() && o.rollback_completed() && !o.transferred());
    advance_commit_to_work_transferred(
        tr.owner.state.lock().unwrap().replacement.as_mut().unwrap(),
    );
    let o = observe();
    assert!(o.preparing_released() && !o.rollback_completed() && o.transferred());

    assert_effect_projections(&tr, &control);
}
