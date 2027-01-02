use super::*;
use crate::phone::mailbox::purge_gate::evaluate_gate;
use crate::pty::idle_detector::PurgeReadiness;
use serde_json::{json, Value};

const QUIET: Duration = Duration::from_millis(3000);

fn session(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn live_peer(
    name: &str,
    n: u128,
    activity_ms: Option<u64>,
    watcher_idle: bool,
    resize_ms: Option<u64>,
) -> PurgeGatePeer {
    PurgeGatePeer {
        fqn: format!("proj:room-1/{name}"),
        all_session_ids: vec![session(n).to_string()],
        live: vec![PurgeGateSession {
            session_id: session(n),
            readiness: PurgeReadiness {
                session_id: session(n),
                activity_age: activity_ms.map(Duration::from_millis),
                watcher_idle,
                last_resize_age: resize_ms.map(Duration::from_millis),
                resize_grace: QUIET,
                idle_threshold: Duration::from_millis(2500),
                silence_age: activity_ms.map(|ms| Duration::from_millis(ms + 1)),
            },
            mirror_idle: watcher_idle,
        }],
    }
}

/// One peer for each gate outcome, and two for `skipped`: with and without a live session.
fn every_gate_outcome() -> PurgeDecision {
    let no_live = PurgeGatePeer {
        fqn: "proj:room-1/no-live".to_string(),
        all_session_ids: vec![session(1).to_string()],
        live: Vec::new(),
    };
    evaluate_gate(
        &[
            no_live,
            live_peer("quiet", 2, Some(5000), true, None),
            live_peer("untracked", 3, None, false, None),
            live_peer("busy", 4, Some(100), false, None),
            live_peer("resized", 5, Some(4000), true, Some(3100)),
        ],
        QUIET,
    )
}

fn request() -> OutboxMessage {
    serde_json::from_value(json!({
        "id": "purge-1",
        "from": "proj:room-1/lead",
        "to": "",
        "body": "",
        "timestamp": "2027-01-02T00:00:00Z",
    }))
    .unwrap()
}

/// The diagnostic rows of the dry-run response, in the order of `every_gate_outcome`.
fn diagnostic_rows() -> Vec<Value> {
    vec![
        json!({
            "name": "proj:room-1/no-live",
            "purgeable": true,
            "idle_ms": null,
            "silence_ms": null,
            "watcher_idle": false,
            "mirror_idle": true,
            "resize_settled": true,
            "session_ids": ["00000000-0000-0000-0000-000000000001"],
        }),
        json!({
            "name": "proj:room-1/quiet",
            "purgeable": true,
            "idle_ms": 5000,
            "silence_ms": 5001,
            "watcher_idle": true,
            "mirror_idle": true,
            "resize_settled": true,
            "session_ids": ["00000000-0000-0000-0000-000000000002"],
        }),
        json!({
            "name": "proj:room-1/untracked",
            "purgeable": false,
            "idle_ms": null,
            "silence_ms": null,
            "watcher_idle": false,
            "mirror_idle": false,
            "resize_settled": true,
            "session_ids": ["00000000-0000-0000-0000-000000000003"],
        }),
        json!({
            "name": "proj:room-1/busy",
            "purgeable": false,
            "idle_ms": 100,
            "silence_ms": 101,
            "watcher_idle": false,
            "mirror_idle": false,
            "resize_settled": true,
            "session_ids": ["00000000-0000-0000-0000-000000000004"],
        }),
        json!({
            "name": "proj:room-1/resized",
            "purgeable": false,
            "idle_ms": 4000,
            "silence_ms": 4001,
            "watcher_idle": true,
            "mirror_idle": true,
            "resize_settled": false,
            "session_ids": ["00000000-0000-0000-0000-000000000005"],
        }),
    ]
}

#[test]
fn dry_run_response_has_the_complete_json_for_every_gate_outcome() {
    let response = dry_run_response("proj", "room-1", &request(), QUIET, &every_gate_outcome());

    assert_eq!(
        response,
        json!({
            "action": "purge-wg",
            "workgroup": "proj:room-1",
            "status": "dry_run_blocked",
            "requested_by": "proj:room-1/lead",
            "quiet_period_ms": 3000,
            "dry_run": true,
            "would_purge": false,
            "peers": diagnostic_rows(),
        })
    );
}

#[test]
fn busy_response_has_the_complete_json_for_every_gate_outcome() {
    let response = busy_response("proj", "room-1", &request(), QUIET, &every_gate_outcome());

    let outcomes = [
        "skipped",
        "skipped",
        "untracked",
        "busy",
        "resize_unsettled",
    ];
    let mut peers = diagnostic_rows();
    for (peer, outcome) in peers.iter_mut().zip(outcomes) {
        peer["outcome"] = json!(outcome);
    }
    assert_eq!(
        response,
        json!({
            "action": "purge-wg",
            "workgroup": "proj:room-1",
            "status": "rejected_busy",
            "requested_by": "proj:room-1/lead",
            "quiet_period_ms": 3000,
            "peers": peers,
        })
    );
}

#[test]
fn completion_response_has_the_complete_json_for_every_gate_outcome() {
    let snapshot = teardown::PurgeSnapshot {
        phase: teardown::PurgePhase::Started(session(4)),
        results: vec![
            (session(1), teardown::TeardownOutcome::AlreadyGone),
            (session(2), teardown::TeardownOutcome::Closed),
            (
                session(3),
                teardown::TeardownOutcome::Failed("close failed".to_string()),
            ),
        ],
        ids: (1..=5).map(session).collect(),
        stop: true,
        granted: true,
        started: true,
        deadline: tokio::time::Instant::now(),
        reason: Some("window ended".to_string()),
    };

    let response = completion_response(
        "proj",
        "room-1",
        &request(),
        QUIET,
        &every_gate_outcome(),
        &snapshot,
    );

    let [gone, closed, failed, current, waiting] = [1, 2, 3, 4, 5].map(|n| session(n).to_string());
    assert_eq!(
        response,
        json!({
            "action": "purge-wg",
            "workgroup": "proj:room-1",
            "status": "partial_failure",
            "requested_by": "proj:room-1/lead",
            "quiet_period_ms": 3000,
            "dry_run": false,
            "purged": 1,
            "already_closed": 1,
            "failed": 1,
            "session_ids": [closed],
            "already_closed_ids": [gone],
            "failed_ids": [failed],
            "current_uncertain_id": current,
            "unattempted_ids": [waiting],
            "reason": "window ended",
            "failure_reasons": [{"session_id": failed, "reason": "close failed"}],
            "outcome_unknown": true,
            "may_complete_later": true,
            "peers": [
                {
                    "name": "proj:room-1/no-live",
                    "outcome": "already_closed",
                    "session_ids": [gone],
                    "purgeable": true,
                },
                {
                    "name": "proj:room-1/quiet",
                    "outcome": "closed",
                    "session_ids": [closed],
                    "purgeable": true,
                },
                {
                    "name": "proj:room-1/untracked",
                    "outcome": "failed",
                    "session_ids": [failed],
                    "purgeable": false,
                },
                {
                    "name": "proj:room-1/busy",
                    "outcome": "uncertain",
                    "session_ids": [current],
                    "purgeable": false,
                },
                {
                    "name": "proj:room-1/resized",
                    "outcome": "no_match",
                    "session_ids": [waiting],
                    "purgeable": false,
                },
            ],
        })
    );
}
