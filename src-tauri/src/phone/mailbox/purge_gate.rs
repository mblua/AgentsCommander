//! Purge gate: decides from idle readings whether every peer of a room can be purged.
//! Entry point is `evaluate_gate`, pure, from `PurgeGatePeer` inputs to a `PurgeDecision`.
//! Session requests build the inputs and turn the decision into the response.

use crate::pty::idle_detector::PurgeReadiness;
use std::time::Duration;
use uuid::Uuid;

/// (#885) One peer's correlated gate input. Built from the three snapshots
/// (mirror `Vec<SessionInfo>`, `pty_live: HashSet<Uuid>`,
/// `Vec<PurgeReadiness>`) before `evaluate_gate` is called.
#[derive(Debug, Clone)]
pub(crate) struct PurgeGatePeer {
    pub fqn: String,
    pub all_session_ids: Vec<String>,
    pub live: Vec<PurgeGateSession>,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgeGateSession {
    pub session_id: Uuid,
    pub readiness: PurgeReadiness,
    pub mirror_idle: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgeDecision {
    pub passed: bool,
    pub peers: Vec<PurgePeerResult>,
}

#[derive(Debug, Clone)]
pub(crate) struct PurgePeerResult {
    pub fqn: String,
    pub outcome: PurgePeerOutcome,
    pub idle_ms: Option<u128>,
    pub silence_ms: Option<u128>,
    pub watcher_idle: bool,
    pub mirror_idle: bool,
    pub resize_settled: bool,
    pub session_ids: Vec<String>,
}

impl PurgePeerResult {
    pub(crate) fn purgeable(&self) -> bool {
        self.outcome == PurgePeerOutcome::Skipped
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PurgePeerOutcome {
    /// The gate does not stop the purge of this peer.
    Skipped,
    Untracked,
    Busy,
    ResizeUnsettled,
}

impl PurgePeerOutcome {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Skipped => "skipped",
            Self::Untracked => "untracked",
            Self::Busy => "busy",
            Self::ResizeUnsettled => "resize_unsettled",
        }
    }
}

/// (#885) Pure gate evaluator. Called by both the dry-run and the real path,
/// so a dry-run cannot lie (§3.3). A peer is purgeable iff it has no live
/// sessions (vacuously purgeable) or ALL of its live sessions pass the
/// four-leg test:
///   1. `activity_age >= effective_quiet` (printable silence)
///   2. `watcher_idle` (watcher agreement)
///   3. `mirror_idle` (`SessionManager` agreement)
///   4. `resize_settled` (F-1: activity readings are trustworthy)
pub(crate) fn evaluate_gate(peers: &[PurgeGatePeer], quiet: Duration) -> PurgeDecision {
    let mut passed = true;
    let mut results = Vec::with_capacity(peers.len());

    for peer in peers {
        let result = evaluate_peer(peer, quiet);
        if !result.purgeable() {
            passed = false;
        }
        results.push(result);
    }

    PurgeDecision {
        passed,
        peers: results,
    }
}

fn evaluate_peer(peer: &PurgeGatePeer, quiet: Duration) -> PurgePeerResult {
    if peer.live.is_empty() {
        return PurgePeerResult {
            fqn: peer.fqn.clone(),
            outcome: PurgePeerOutcome::Skipped,
            idle_ms: None,
            silence_ms: None,
            watcher_idle: false,
            mirror_idle: true,
            resize_settled: true,
            session_ids: peer.all_session_ids.clone(),
        };
    }

    let mut peer_purgeable = true;
    let mut saw_untracked_failure = false;
    let mut saw_busy_failure = false;
    let mut saw_resize_only_failure = false;
    let mut idle_ms: Option<u128> = None;
    let mut silence_ms: Option<u128> = None;
    let mut watcher_idle = true;
    let mut mirror_idle = true;
    let mut resize_settled = true;

    for session in &peer.live {
        let r = &session.readiness;
        let effective_quiet = quiet.max(r.idle_threshold);
        let m_idle = session.mirror_idle;
        let r_settled = match r.last_resize_age {
            None => true,
            Some(a) => a >= r.resize_grace + effective_quiet,
        };
        let activity_ok = matches!(r.activity_age, Some(a) if a >= effective_quiet);
        let purgeable = activity_ok && r.watcher_idle && m_idle && r_settled;

        if !purgeable {
            peer_purgeable = false;
            if r.activity_age.is_none() {
                saw_untracked_failure = true;
            } else if !r_settled && activity_ok && r.watcher_idle && m_idle {
                saw_resize_only_failure = true;
            } else {
                saw_busy_failure = true;
            }
        }

        if let Some(a) = r.activity_age {
            idle_ms = Some(idle_ms.map_or(a.as_millis(), |m: u128| m.min(a.as_millis())));
        }
        if let Some(s) = r.silence_age {
            silence_ms = Some(silence_ms.map_or(s.as_millis(), |m: u128| m.min(s.as_millis())));
        }
        if !r.watcher_idle {
            watcher_idle = false;
        }
        if !m_idle {
            mirror_idle = false;
        }
        if !r_settled {
            resize_settled = false;
        }
    }

    let failures = (
        saw_untracked_failure,
        saw_busy_failure,
        saw_resize_only_failure,
    );
    let outcome = peer_outcome(peer_purgeable, failures);

    PurgePeerResult {
        fqn: peer.fqn.clone(),
        outcome,
        idle_ms,
        silence_ms,
        watcher_idle,
        mirror_idle,
        resize_settled,
        session_ids: peer.all_session_ids.clone(),
    }
}

// (#885 E-5) Distinguish resize-unsettled from busy, but aggregate
// across all live sessions for the peer. `resize_unsettled` is only
// honest when resize is the sole failing leg for every failing live
// session. Unknown liveness is more important than either diagnostic.
fn peer_outcome(peer_purgeable: bool, failures: (bool, bool, bool)) -> PurgePeerOutcome {
    let (saw_untracked_failure, saw_busy_failure, saw_resize_only_failure) = failures;
    if peer_purgeable {
        PurgePeerOutcome::Skipped
    } else if saw_untracked_failure {
        PurgePeerOutcome::Untracked
    } else if saw_busy_failure {
        PurgePeerOutcome::Busy
    } else if saw_resize_only_failure {
        PurgePeerOutcome::ResizeUnsettled
    } else {
        PurgePeerOutcome::Busy
    }
}
