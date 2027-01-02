use super::*;
use crate::config::coordinator_clocks::{CoordinatorClocks, CoordinatorClocksState};
use std::sync::Mutex;

const MIRROR_CWD: &str = "/ac-test/project/.ac/room-01-team/__agent_coord";
const UNMARKED_CWD: &str = "/ac-test/project/.ac/room-01-team/__agent_other";

#[test]
fn mirror_fresh_intent_with_managed_clocks_respects_pending_mark() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let clocks: CoordinatorClocksState = Arc::new(Mutex::new(CoordinatorClocks::default()));
    let fqn = crate::config::teams::agent_fqn_from_path(MIRROR_CWD);
    assert_eq!(fqn, "project:room-01-team/coord");
    let ts = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid timestamp");
    assert!(clocks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .mark_start_fresh(&fqn, ts));
    app.manage(clocks);

    let cases = [
        (
            MIRROR_CWD,
            true,
            false,
            LaunchResumeMode::FreshForcedByMirror,
        ),
        (MIRROR_CWD, true, true, LaunchResumeMode::Fresh),
        (MIRROR_CWD, false, false, LaunchResumeMode::Resume),
        (MIRROR_CWD, false, true, LaunchResumeMode::Fresh),
        (UNMARKED_CWD, true, false, LaunchResumeMode::Resume),
        (UNMARKED_CWD, true, true, LaunchResumeMode::Fresh),
    ];

    for (cwd, is_coordinator, skip_auto_resume, expected) in cases {
        assert_eq!(
            mirror_fresh_intent(app.handle(), cwd, is_coordinator, skip_auto_resume),
            expected,
            "cwd={cwd} is_coordinator={is_coordinator} skip_auto_resume={skip_auto_resume}"
        );
    }
}

#[test]
fn mirror_fresh_intent_without_managed_clocks_follows_skip_flag() {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let cases = [
        (true, false, LaunchResumeMode::Resume),
        (true, true, LaunchResumeMode::Fresh),
        (false, false, LaunchResumeMode::Resume),
        (false, true, LaunchResumeMode::Fresh),
    ];

    for (is_coordinator, skip_auto_resume, expected) in cases {
        assert_eq!(
            mirror_fresh_intent(app.handle(), MIRROR_CWD, is_coordinator, skip_auto_resume),
            expected,
            "unmanaged is_coordinator={is_coordinator} skip_auto_resume={skip_auto_resume}"
        );
    }
}

#[test]
fn prompt_is_fresh_covers_all_resume_modes_and_gates() {
    let cases = [
        (false, true, LaunchResumeMode::Resume, None, false),
        (false, true, LaunchResumeMode::Fresh, None, true),
        (
            false,
            true,
            LaunchResumeMode::FreshForcedByMirror,
            None,
            true,
        ),
        (
            false,
            true,
            LaunchResumeMode::MirrorFreshOverriddenToResume,
            None,
            true,
        ),
        (false, true, LaunchResumeMode::Resume, Some(true), true),
        (false, true, LaunchResumeMode::Resume, Some(false), false),
        (false, false, LaunchResumeMode::Resume, None, true),
        (
            true,
            false,
            LaunchResumeMode::FreshForcedByMirror,
            Some(true),
            false,
        ),
        (
            true,
            true,
            LaunchResumeMode::MirrorFreshOverriddenToResume,
            Some(true),
            false,
        ),
    ];

    for (configured_identity, effective_continuation, resume, pending_start_fresh, expected) in
        cases
    {
        assert_eq!(
            prompt_is_fresh(
                configured_identity,
                effective_continuation,
                resume,
                pending_start_fresh,
            ),
            expected,
            "cfg={configured_identity} cont={effective_continuation} \
             resume={resume:?} pending={pending_start_fresh:?}"
        );
    }
}
