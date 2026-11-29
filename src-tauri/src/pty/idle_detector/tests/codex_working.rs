use super::*;

// -----------------------------------------------------------------
// The Codex Working detector, driven through `evaluate_tick`
// with injected instants, so no test sleeps.
// -----------------------------------------------------------------

type RecordedEdges = Arc<Mutex<Vec<(&'static str, Uuid, usize)>>>;

fn codex_working_tuning() -> IdleTuning {
    IdleTuning {
        activity_detector: ActivityDetectorKind::CodexWorking,
        ..IdleTuning::DEFAULT
    }
}

/// A detector whose callbacks record `(edge, id, global order)`.
fn edge_recording_detector() -> (
    Arc<IdleDetector>,
    RecordedEdges,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let edges: RecordedEdges = Arc::new(Mutex::new(Vec::new()));
    let order = Arc::new(AtomicUsize::new(0));
    let (idle_edges, busy_edges) = (Arc::clone(&edges), Arc::clone(&edges));
    let (idle_order, busy_order) = (Arc::clone(&order), Arc::clone(&order));
    let detector = IdleDetector::new(
        move |id| {
            let n = idle_order.fetch_add(1, Ordering::SeqCst);
            idle_edges.lock().unwrap().push(("idle", id, n));
        },
        move |id| {
            let n = busy_order.fetch_add(1, Ordering::SeqCst);
            busy_edges.lock().unwrap().push(("busy", id, n));
        },
    );
    (detector, edges, order)
}

fn edge_kinds_and_ids(edges: &RecordedEdges) -> Vec<(&'static str, Uuid)> {
    edges
        .lock()
        .unwrap()
        .iter()
        .map(|(edge, id, _)| (*edge, *id))
        .collect()
}

fn activity_timestamp(detector: &IdleDetector, id: Uuid) -> Instant {
    *detector
        .activity
        .lock()
        .unwrap()
        .timestamps
        .get(&id)
        .expect("seeded")
}

/// `(kind, attached, last_valid)` of the current registration.
fn semantic_registration_state(
    detector: &IdleDetector,
    id: Uuid,
) -> Option<(ActivityDetectorKind, bool, Option<bool>)> {
    detector
        .activity
        .lock()
        .unwrap()
        .semantic
        .get(&id)
        .map(|r| (r.kind, r.observation.is_some(), r.last_valid))
}

/// A visible indicator keeps a Codex session busy long after the threshold, with no
/// bytes and no refresh of any clock; the Timed control on the same instants goes idle.
#[test]
fn codex_positive_prevents_idle_without_refreshing_clocks() {
    let (detector, edges, _) = edge_recording_detector();
    let codex = Uuid::new_v4();
    let timed = Uuid::new_v4();
    detector.register_session(codex, codex_working_tuning());
    detector.register_session(timed, IdleTuning::DEFAULT);
    let t0 = activity_timestamp(&detector, codex);
    detector
        .activity
        .lock()
        .unwrap()
        .timestamps
        .insert(timed, t0);
    let silence = *detector.silence.lock().unwrap().get(&codex).unwrap();

    let handle = detector.activity_consumer(codex).expect("Codex attaches");
    assert!((handle.observe)(Some(true)));

    let threshold = codex_working_tuning().idle_threshold;
    for after in [
        threshold + Duration::from_millis(1),
        threshold * 4,
        Duration::from_hours(10),
    ] {
        assert!(detector.evaluate_tick(Some(t0 + after), false).is_none());
        // An Unchanged frame or a validation delivers nothing new and keeps the evidence.
        assert!((handle.observe)(None));
    }

    assert_eq!(
        edge_kinds_and_ids(&edges),
        vec![("idle", timed)],
        "the Timed control idles once; the visible indicator never lets Codex idle"
    );
    assert!(!detector.idle_set.lock().unwrap().contains(&codex));
    assert_eq!(
        activity_timestamp(&detector, codex),
        t0,
        "no activity refresh"
    );
    assert_eq!(
        *detector.silence.lock().unwrap().get(&codex).unwrap(),
        silence,
        "no silence refresh"
    );
    assert_eq!(
        semantic_registration_state(&detector, codex),
        Some((ActivityDetectorKind::CodexWorking, true, Some(true)))
    );
}

/// Without positive evidence - none yet, an initial Unavailable, or a valid negative -
/// Codex is exactly Timed on both sides of the threshold; a positive followed by a
/// negative never ends the turn before the timed clock does.
#[test]
fn codex_without_current_positive_follows_timed_threshold() {
    let threshold = codex_working_tuning().idle_threshold;
    for case in ["none", "unavailable", "negative", "positive-then-negative"] {
        let (detector, edges, _) = edge_recording_detector();
        let id = Uuid::new_v4();
        detector.register_session(id, codex_working_tuning());
        let t0 = activity_timestamp(&detector, id);
        let handle = detector.activity_consumer(id).expect("Codex attaches");
        match case {
            "none" => {}
            "unavailable" => assert!((handle.observe)(None)),
            "negative" => assert!((handle.observe)(Some(false))),
            _ => {
                assert!((handle.observe)(Some(true)));
                detector.evaluate_tick(Some(t0 + Duration::from_millis(1)), false);
                assert!((handle.observe)(Some(false)));
            }
        }
        detector.evaluate_tick(Some(t0 + threshold), false);
        assert!(
            edge_kinds_and_ids(&edges).is_empty(),
            "{case}: not past the threshold"
        );
        detector.evaluate_tick(Some(t0 + threshold + Duration::from_millis(1)), false);
        detector.evaluate_tick(Some(t0 + Duration::from_secs(3600)), false);
        assert_eq!(edge_kinds_and_ids(&edges), vec![("idle", id)], "{case}");
    }

    // The control: the same instants with positive evidence never idle.
    let (detector, edges, _) = edge_recording_detector();
    let id = Uuid::new_v4();
    detector.register_session(id, codex_working_tuning());
    let t0 = activity_timestamp(&detector, id);
    let handle = detector.activity_consumer(id).expect("Codex attaches");
    assert!((handle.observe)(Some(true)));
    detector.evaluate_tick(Some(t0 + threshold + Duration::from_millis(1)), false);
    assert!(edge_kinds_and_ids(&edges).is_empty());
}

/// From idle, a positive under a resize grace and an unconfirmed burst - output that
/// moves no clock - emits `on_busy` exactly once through the real commit, and the
/// observation itself touches no output or silence clock.
#[test]
fn codex_positive_emits_busy_once_after_suppressed_output() {
    let (detector, edges, _) = edge_recording_detector();
    let id = Uuid::new_v4();
    detector.register_session(
        id,
        IdleTuning {
            activity_detector: ActivityDetectorKind::CodexWorking,
            ..IdleTuning::AGENT_DEFAULT
        },
    );
    detector.set_auto_close_ages_for_test(id, Duration::from_mins(30), Duration::from_mins(31));
    detector.set_pty_input_ready_for_test(id);
    let stamp = activity_timestamp(&detector, id);
    let silence = *detector.silence.lock().unwrap().get(&id).unwrap();

    detector.record_resize(id);
    detector.record_activity_with_bytes(id, 500);
    detector.record_output_at(id, 64, true, Instant::now());
    assert!(
        detector.burst.lock().unwrap().contains_key(&id),
        "burst pending"
    );
    detector.evaluate_tick(Some(stamp + Duration::from_secs(3600)), false);
    assert!(
        edge_kinds_and_ids(&edges).is_empty(),
        "suppressed output and no evidence: still idle, no edge"
    );

    let handle = detector.activity_consumer(id).expect("Codex attaches");
    assert!((handle.observe)(Some(true)));
    assert!(
        edge_kinds_and_ids(&edges).is_empty(),
        "observing alone emits nothing"
    );
    detector.evaluate_tick(Some(stamp + Duration::from_secs(3600)), false);
    detector.evaluate_tick(Some(stamp + Duration::from_secs(7200)), false);
    assert_eq!(
        edge_kinds_and_ids(&edges),
        vec![("busy", id)],
        "exactly once"
    );
    assert!(!detector.idle_set.lock().unwrap().contains(&id));
    assert_eq!(
        activity_timestamp(&detector, id),
        stamp,
        "activity clock untouched"
    );
    assert_eq!(
        *detector.silence.lock().unwrap().get(&id).unwrap(),
        silence,
        "silence clock untouched"
    );
}

/// Token identity: a new attach, a retire, `remove_session` and a re-registration each
/// reject every older handle without mutating anything, and nothing positive is
/// inherited by a re-registration or a new UUID. Timed registrations never attach.
#[test]
fn stale_attach_handles_are_rejected_and_reregistration_clears_evidence() {
    let (detector, edges, _) = edge_recording_detector();
    let id = Uuid::new_v4();
    detector.register_session(id, codex_working_tuning());

    let first = detector.activity_consumer(id).expect("Codex attaches");
    assert!((first.observe)(Some(true)));
    let second = detector.activity_consumer(id).expect("a new attach");
    assert!(
        !(first.observe)(Some(false)),
        "a replaced attach is rejected"
    );
    assert!(
        !(first.retire)(),
        "a late retire of a replaced attach is rejected"
    );
    assert_eq!(
        semantic_registration_state(&detector, id),
        Some((ActivityDetectorKind::CodexWorking, true, Some(true))),
        "the rejected calls mutated nothing and the new attach kept the evidence"
    );
    assert!((second.observe)(None));

    assert!((second.retire)(), "the current attach retires");
    assert_eq!(
        semantic_registration_state(&detector, id),
        Some((ActivityDetectorKind::CodexWorking, false, None)),
        "retire releases the evidence and keeps the registration"
    );
    assert!(
        !(second.observe)(Some(true)),
        "a retired attach is rejected"
    );
    assert!(!(second.retire)());

    // Removal (a confirmed Gone or a destroy) invalidates the current attach.
    let third = detector.activity_consumer(id).expect("re-attach");
    assert!((third.observe)(Some(true)));
    detector.remove_session(id);
    assert!(!(third.observe)(Some(true)));
    assert!(!(third.retire)());
    assert!(semantic_registration_state(&detector, id).is_none());
    assert!(
        detector.activity_consumer(id).is_none(),
        "nothing to attach to"
    );

    // Re-registration of the same UUID starts clean and rejects the old handle.
    detector.register_session(id, codex_working_tuning());
    assert!(
        !(third.observe)(Some(true)),
        "late callback after re-registration"
    );
    assert_eq!(
        semantic_registration_state(&detector, id),
        Some((ActivityDetectorKind::CodexWorking, false, None))
    );
    let fourth = detector.activity_consumer(id).expect("attach");
    assert!((fourth.observe)(Some(true)));
    detector.register_session(id, codex_working_tuning());
    assert!(!(fourth.observe)(Some(true)));
    assert!(!(fourth.retire)());
    assert_eq!(
        semantic_registration_state(&detector, id),
        Some((ActivityDetectorKind::CodexWorking, false, None)),
        "no positive is inherited"
    );

    // A new UUID never sees another session's evidence; Timed never attaches.
    let other = Uuid::new_v4();
    detector.register_session(other, codex_working_tuning());
    assert_eq!(
        semantic_registration_state(&detector, other),
        Some((ActivityDetectorKind::CodexWorking, false, None))
    );
    let timed = Uuid::new_v4();
    detector.register_session(timed, IdleTuning::DEFAULT);
    assert!(detector.activity_consumer(timed).is_none());
    assert_eq!(
        semantic_registration_state(&detector, timed),
        Some((ActivityDetectorKind::Timed, false, None)),
        "a refused attach mutates nothing"
    );

    // With all evidence gone, the re-registered session follows the timed clock.
    let t0 = activity_timestamp(&detector, id);
    detector.evaluate_tick(Some(t0 + Duration::from_secs(3600)), false);
    assert!(edge_kinds_and_ids(&edges).contains(&("idle", id)));
}

/// The commit order: every edge is emitted under `activity -> idle_set`, so an edge
/// recorded after an observation returned saw that observation. Deterministic phases
/// first, then a real concurrent interleaving of observation and ticks.
#[test]
fn codex_edges_respect_observation_order() {
    use std::sync::atomic::Ordering;
    let (detector, edges, order) = edge_recording_detector();
    let id = Uuid::new_v4();
    detector.register_session(id, codex_working_tuning());
    let t0 = activity_timestamp(&detector, id);
    let threshold = codex_working_tuning().idle_threshold;
    let handle = detector.activity_consumer(id).expect("Codex attaches");
    let far = || Instant::now() + Duration::from_secs(3600);

    detector.evaluate_tick(Some(t0 + threshold + Duration::from_millis(1)), false);
    detector.record_activity_with_bytes(id, 3); // input re-opens the turn
    assert!((handle.observe)(Some(true)));
    detector.evaluate_tick(Some(far()), false); // positive vetoes idle
    assert!((handle.observe)(Some(false)));
    detector.evaluate_tick(Some(far()), false); // negative: timed idle
    assert!((handle.observe)(Some(true)));
    detector.evaluate_tick(Some(far()), false); // positive re-opens, once
    detector.evaluate_tick(Some(far()), false);
    detector.record_activity_with_bytes(id, 3); // already busy: no edge
    assert_eq!(
        edge_kinds_and_ids(&edges),
        vec![("idle", id), ("busy", id), ("idle", id), ("busy", id)]
    );

    // Concurrent: a tick thread races one observation. No idle may be ordered after
    // the observation's commit returned.
    let racing = Uuid::new_v4();
    detector.register_session(racing, codex_working_tuning());
    let racing_handle = detector.activity_consumer(racing).expect("attach");
    edges.lock().unwrap().clear();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let ticker = {
        let detector = Arc::clone(&detector);
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            for _ in 0..500 {
                detector.evaluate_tick(Some(Instant::now() + Duration::from_secs(3600)), false);
            }
        })
    };
    barrier.wait();
    assert!((racing_handle.observe)(Some(true)));
    let committed = order.fetch_add(1, Ordering::SeqCst);
    ticker.join().expect("ticker");
    detector.evaluate_tick(Some(far()), false);

    let racing_edges: Vec<(&str, usize)> = edges
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, edge_id, _)| *edge_id == racing)
        .map(|(edge, _, n)| (*edge, *n))
        .collect();
    assert!(
        racing_edges
            .iter()
            .all(|(edge, n)| *edge != "idle" || *n < committed),
        "an idle edge after a committed positive: {racing_edges:?} committed={committed}"
    );
    assert!(racing_edges.iter().filter(|(e, _)| *e == "idle").count() <= 1);
    if racing_edges.iter().any(|(e, _)| *e == "idle") {
        assert_eq!(racing_edges.last().map(|(e, _)| *e), Some("busy"));
    }
    assert!(!detector.idle_set.lock().unwrap().contains(&racing));
}
