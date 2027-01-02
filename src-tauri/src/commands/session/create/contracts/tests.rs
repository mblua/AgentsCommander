use super::*;

#[test]
fn launch_role_from_flags_and_predicates_cover_all_four_states() {
    let cases = [
        (false, false, LaunchRole::Standard),
        (true, false, LaunchRole::Coordinator),
        (false, true, LaunchRole::RootAgent),
        (true, true, LaunchRole::RootAgentAndCoordinator),
    ];

    for (is_coordinator, is_root_agent, expected) in cases {
        let role = LaunchRole::from_flags(is_coordinator, is_root_agent);
        assert_eq!(
            role, expected,
            "from_flags({is_coordinator}, {is_root_agent})"
        );
        assert_eq!(
            role.is_coordinator(),
            is_coordinator,
            "is_coordinator({role:?})"
        );
        assert_eq!(
            role.is_root_agent(),
            is_root_agent,
            "is_root_agent({role:?})"
        );
    }
}

#[test]
fn launch_resume_mode_predicates_cover_all_four_states() {
    let cases = [
        (LaunchResumeMode::Resume, false, false),
        (LaunchResumeMode::Fresh, true, false),
        (LaunchResumeMode::FreshForcedByMirror, true, true),
        (LaunchResumeMode::MirrorFreshOverriddenToResume, false, true),
    ];

    for (mode, expected_skip, expected_mirror) in cases {
        assert_eq!(
            mode.skip_auto_resume(),
            expected_skip,
            "skip_auto_resume({mode:?})"
        );
        assert_eq!(
            mode.fresh_forced_by_mirror(),
            expected_mirror,
            "fresh_forced_by_mirror({mode:?})"
        );
    }
}

#[test]
fn launch_resume_mode_with_previous_start_fresh_covers_all_eight_transitions() {
    let cases = [
        (LaunchResumeMode::Resume, false, LaunchResumeMode::Resume),
        (LaunchResumeMode::Resume, true, LaunchResumeMode::Fresh),
        (LaunchResumeMode::Fresh, false, LaunchResumeMode::Resume),
        (LaunchResumeMode::Fresh, true, LaunchResumeMode::Fresh),
        (
            LaunchResumeMode::FreshForcedByMirror,
            false,
            LaunchResumeMode::MirrorFreshOverriddenToResume,
        ),
        (
            LaunchResumeMode::FreshForcedByMirror,
            true,
            LaunchResumeMode::FreshForcedByMirror,
        ),
        (
            LaunchResumeMode::MirrorFreshOverriddenToResume,
            false,
            LaunchResumeMode::MirrorFreshOverriddenToResume,
        ),
        (
            LaunchResumeMode::MirrorFreshOverriddenToResume,
            true,
            LaunchResumeMode::FreshForcedByMirror,
        ),
    ];

    for (initial, start_fresh, expected) in cases {
        assert_eq!(
            initial.with_previous_start_fresh(start_fresh),
            expected,
            "{initial:?}.with_previous_start_fresh({start_fresh})"
        );
    }
}
