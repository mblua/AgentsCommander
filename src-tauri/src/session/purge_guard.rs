//! `purge-wg` gate: `PurgeGuard` and its `PurgeLease` block input and wakes to the
//! sessions and agents being purged, while sessions outside the purge keep working.
//! `acquire` waits behind any in-flight purge; dropping the lease clears the targets.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;
mod fifo;
pub(crate) use fifo::{
    Action, Diagnostic, Failure, LegacyCapture, Permit, Sample, Ticket, Timing, Turn,
};

/// Cross-cutting gate for `purge-wg`. Two jobs:
///
/// J1: no daemon-mediated input reaches a peer between the readiness snapshot
///     and that peer's destroy.
/// J2: no in-flight wake resurrects a peer the purge already destroyed.
///     `deliver_wake` falls through to spawn-persistent when a peer has no
///     `SessionManager` record, so a wake landing mid-loop would cold-spawn an
///     agent we are purging and the verb would report a success it did not
///     achieve. J2 alone justifies this type.
///
/// The `tokio::sync::Mutex` serializes concurrent purges. The `AtomicBool`
/// lets the actuation choke points do a non-blocking load and refuse fast,
/// rather than parking a Tauri command behind the destroy loop.
///
/// The target sets are carried so that sessions OUTSIDE the purge scope keep
/// working. A global block held across a `--graceful --timeout 30` purge would
/// freeze typing app-wide for 30 seconds.
#[derive(Default)]
pub struct PurgeGuard {
    fifo: std::sync::Arc<fifo::Queues>,
    admission: std::sync::Mutex<()>,
    active: AtomicBool,
    target_sids: std::sync::RwLock<HashSet<Uuid>>,
    target_fqns: std::sync::RwLock<HashSet<String>>,
    lock: tokio::sync::Mutex<()>,
}

pub struct PurgeLease<'a> {
    guard: &'a PurgeGuard,
    _mutex: tokio::sync::MutexGuard<'a, ()>,
}

impl PurgeGuard {
    pub(crate) fn legacy_admission(&self) -> std::sync::MutexGuard<'_, ()> {
        self.admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn legacy_timing(&self, sid: Uuid) -> Option<Timing> {
        self.fifo.legacy_timing(sid)
    }

    pub(crate) fn admit<I>(
        &self,
        sid: Uuid,
        identity: I,
        timing: Timing,
        legacy: bool,
    ) -> Result<Ticket<I>, Failure> {
        self.fifo.admit(sid, identity, timing, legacy)
    }

    /// True while any purge holds a lease. Used by the DB dispatcher,
    /// which must skip its tick BEFORE leasing a row and therefore does not
    /// yet know the row's target (§5.5e, F-5).
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// Fast path: one atomic load when no purge is running.
    pub fn blocks_session(&self, sid: Uuid) -> bool {
        self.is_active()
            && self
                .target_sids
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&sid)
    }

    /// Wake delivery targets an FQN, and J2 is precisely the case where the
    /// session record is already gone, so this cannot be keyed on a Uuid.
    pub fn blocks_agent(&self, fqn: &str) -> bool {
        self.is_active()
            && self
                .target_fqns
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(fqn)
    }

    /// Acquire exclusive purge rights. Blocks behind any in-flight purge.
    pub async fn acquire(&self, sids: HashSet<Uuid>, fqns: HashSet<String>) -> PurgeLease<'_> {
        let mutex = self.lock.lock().await;
        *self
            .target_sids
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sids;
        *self
            .target_fqns
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = fqns;
        self.active.store(true, Ordering::SeqCst);
        PurgeLease {
            guard: self,
            _mutex: mutex,
        }
    }
}

impl Drop for PurgeLease<'_> {
    fn drop(&mut self) {
        self.guard.active.store(false, Ordering::SeqCst);
        self.guard
            .target_sids
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.guard
            .target_fqns
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

#[cfg(test)]
mod tests;
