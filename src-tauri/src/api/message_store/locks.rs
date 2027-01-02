//! Locks and guards for PTY input work: `PtyInputActiveOperations`, `PtyInputTargetLocks`,
//! `PtyInputTargetGate` and `PtyInputStripeGuard`.
//! File-backed stripe leases come from `crate::filesystem::message_store`.

use super::types::MessageStoreError;
use crate::config::instance_artifacts::PTY_INPUT_LOCKS_DIR_NAME;
use crate::filesystem::message_store::{self, MessagePathError, MessageStripeLease};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PTY_INPUT_OPERATION_LOCK_STRIPES: usize = 4096;
pub const PTY_INPUT_TARGET_LOCK_STRIPES: usize = 1024;
pub(super) const STRIPE_LOCK_WARN_COOLDOWN: Duration = Duration::from_secs(60);

/// Stripe locks are tried in polling loops. This limits the log to one warning for each
/// cause in `STRIPE_LOCK_WARN_COOLDOWN`. The causes are a closed set, so the map stays small.
#[derive(Default)]
pub(super) struct StripeLockWarnThrottle {
    last_logged: Mutex<HashMap<(&'static str, &'static str), Instant>>,
}

impl StripeLockWarnThrottle {
    pub(super) fn should_log_at(
        &self,
        key: (&'static str, &'static str),
        now: Instant,
        cooldown: Duration,
    ) -> bool {
        let mut last_logged = self
            .last_logged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last_logged
            .get(&key)
            .is_some_and(|previous| now.saturating_duration_since(*previous) < cooldown)
        {
            return false;
        }
        last_logged.insert(key, now);
        true
    }

    pub(super) fn log_error_at(&self, error: &MessageStoreError, now: Instant, cooldown: Duration) {
        if self.should_log_at(error.safe_diagnostic(), now, cooldown) {
            error.log_safe_diagnostic("stripe_lock", "stripe_lock_failed");
        }
    }

    pub(super) fn log_error(&self, error: &MessageStoreError) {
        self.log_error_at(error, Instant::now(), STRIPE_LOCK_WARN_COOLDOWN);
    }
}

#[derive(Default)]
pub struct PtyInputActiveOperations {
    inner: Mutex<HashSet<String>>,
}

impl PtyInputActiveOperations {
    pub fn try_register(self: &Arc<Self>, injection_id: &str) -> Option<PtyInputActiveGuard> {
        let mut active = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !active.insert(injection_id.to_string()) {
            return None;
        }
        Some(PtyInputActiveGuard {
            owner: Arc::clone(self),
            injection_id: injection_id.to_string(),
        })
    }

    pub fn snapshot(&self) -> HashSet<String> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

pub struct PtyInputActiveGuard {
    owner: Arc<PtyInputActiveOperations>,
    injection_id: String,
}

impl Drop for PtyInputActiveGuard {
    fn drop(&mut self) {
        self.owner
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.injection_id);
    }
}

pub(super) struct TargetLockEntry {
    gate: Arc<tokio::sync::Mutex<()>>,
    reservations: AtomicUsize,
}

#[derive(Default)]
pub struct PtyInputTargetLocks {
    entries: Mutex<HashMap<String, Arc<TargetLockEntry>>>,
}

pub struct PtyInputTargetGuard {
    owner: Arc<PtyInputTargetLocks>,
    target: String,
    entry: Arc<TargetLockEntry>,
    _guard: tokio::sync::OwnedMutexGuard<()>,
}

pub(super) struct PtyInputTargetReservation {
    owner: Arc<PtyInputTargetLocks>,
    target: String,
    entry: Arc<TargetLockEntry>,
    transferred: bool,
}

pub(super) fn release_target_reservation(
    owner: &Arc<PtyInputTargetLocks>,
    target: &str,
    entry: &Arc<TargetLockEntry>,
) {
    if entry.reservations.fetch_sub(1, Ordering::AcqRel) != 1 {
        return;
    }
    let mut entries = owner
        .entries
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if entries
        .get(target)
        .is_some_and(|current| Arc::ptr_eq(current, entry))
        && entry.reservations.load(Ordering::Acquire) == 0
    {
        entries.remove(target);
    }
}

impl PtyInputTargetReservation {
    fn finish(mut self, guard: tokio::sync::OwnedMutexGuard<()>) -> PtyInputTargetGuard {
        self.transferred = true;
        PtyInputTargetGuard {
            owner: Arc::clone(&self.owner),
            target: self.target.clone(),
            entry: Arc::clone(&self.entry),
            _guard: guard,
        }
    }
}

impl Drop for PtyInputTargetReservation {
    fn drop(&mut self) {
        if !self.transferred {
            release_target_reservation(&self.owner, &self.target, &self.entry);
        }
    }
}

impl PtyInputTargetLocks {
    pub async fn acquire(self: &Arc<Self>, target: &str) -> PtyInputTargetGuard {
        let entry = {
            let mut entries = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = entries
                .entry(target.to_string())
                .or_insert_with(|| {
                    Arc::new(TargetLockEntry {
                        gate: Arc::new(tokio::sync::Mutex::new(())),
                        reservations: AtomicUsize::new(0),
                    })
                })
                .clone();
            entry.reservations.fetch_add(1, Ordering::AcqRel);
            entry
        };
        let reservation = PtyInputTargetReservation {
            owner: Arc::clone(self),
            target: target.to_string(),
            entry: Arc::clone(&entry),
            transferred: false,
        };
        let guard = Arc::clone(&entry.gate).lock_owned().await;
        reservation.finish(guard)
    }

    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
}

impl Drop for PtyInputTargetGuard {
    fn drop(&mut self) {
        release_target_reservation(&self.owner, &self.target, &self.entry);
    }
}

/// DB-independent universal target ownership. The fixed target stripe lives
/// below the installation config directory, while the exact keyed guard is
/// shared by every create path in this process. This remains usable when the
/// privileged SQLite store is missing, corrupt, or otherwise unavailable.
pub struct PtyInputTargetGate {
    lock_root: PathBuf,
    exact_locks: Arc<PtyInputTargetLocks>,
    stripe_lock_warn_throttle: Arc<StripeLockWarnThrottle>,
}

impl PtyInputTargetGate {
    pub fn new(lock_root: PathBuf) -> Result<Self, MessageStoreError> {
        message_store::ensure_message_directory(&lock_root).map_err(|error| match error {
            MessagePathError::Io(error) => MessageStoreError::Io(error),
            MessagePathError::UnsafePath(cause) => MessageStoreError::UnsafePath(cause.into()),
        })?;
        Ok(Self {
            lock_root,
            exact_locks: Arc::new(PtyInputTargetLocks::default()),
            stripe_lock_warn_throttle: Arc::new(StripeLockWarnThrottle::default()),
        })
    }

    pub fn try_target_lock(
        &self,
        target_key: &str,
    ) -> Result<Option<PtyInputStripeGuard>, MessageStoreError> {
        try_stripe_lock_throttled(
            &self.lock_root,
            target_key,
            false,
            &self.stripe_lock_warn_throttle,
        )
    }

    pub async fn acquire_target_lock(
        &self,
        target_key: &str,
    ) -> Result<PtyInputStripeGuard, MessageStoreError> {
        loop {
            if let Some(guard) = self.try_target_lock(target_key)? {
                return Ok(guard);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn acquire_exact(&self, target_key: &str) -> PtyInputTargetGuard {
        self.exact_locks.acquire(target_key).await
    }

    #[expect(
        clippy::unused_self,
        reason = "API del gate de ownership: preservar la llamada sobre el gate y las \
            vidas/guards existentes; no convertir a API estática en este cambio."
    )]
    pub(crate) fn target_ownership<'a>(
        &self,
        target: &'a str,
        stripe: &'a PtyInputStripeGuard,
        exact: &'a PtyInputTargetGuard,
    ) -> Result<PtyInputTargetOwnership<'a>, MessageStoreError> {
        if exact.target != target {
            return Err(MessageStoreError::corrupt(
                "the guard belongs to another target",
            ));
        }
        Ok(PtyInputTargetOwnership {
            target,
            _stripe: stripe,
            _exact: exact,
        })
    }

    #[cfg(test)]
    pub(crate) fn exact_entry_count(&self) -> usize {
        self.exact_locks.entry_count()
    }
}

#[derive(Clone)]
pub struct PtyInputTargetGateState {
    pub gate: Result<Arc<PtyInputTargetGate>, String>,
}

impl PtyInputTargetGateState {
    pub fn at_config_dir() -> Self {
        let gate = crate::config::config_dir()
            .ok_or(MessageStoreError::MissingConfigDir)
            .and_then(PtyInputTargetGate::new)
            .map(Arc::new)
            .map_err(|error| {
                error.log_safe_diagnostic("target_gate_init", "target_gate_unavailable");
                "target_gate_unavailable".to_string()
            });
        Self { gate }
    }

    pub fn for_root(lock_root: PathBuf) -> Self {
        let gate = PtyInputTargetGate::new(lock_root)
            .map(Arc::new)
            .map_err(|error| {
                error.log_safe_diagnostic("target_gate_for_root", "target_gate_unavailable");
                "target_gate_unavailable".to_string()
            });
        Self { gate }
    }
}

pub(crate) fn target_locks_for_gate(
    target_gate: &Result<Arc<PtyInputTargetGate>, String>,
) -> Arc<PtyInputTargetLocks> {
    target_gate.as_ref().map_or_else(
        |_| Arc::new(PtyInputTargetLocks::default()),
        |gate| Arc::clone(&gate.exact_locks),
    )
}

pub struct PtyInputStripeGuard {
    _lease: MessageStripeLease,
}

pub(crate) struct PtyInputTargetOwnership<'a> {
    target: &'a str,
    _stripe: &'a PtyInputStripeGuard,
    _exact: &'a PtyInputTargetGuard,
}

impl PtyInputTargetOwnership<'_> {
    pub(crate) fn proves(&self, target: &str) -> bool {
        self.target == target && self._exact.target == target
    }
}

#[cfg(test)]
pub(super) fn sqlite_sidecar_paths(path: &Path) -> [PathBuf; 3] {
    message_store::sqlite_sidecar_paths(path)
}

#[cfg(test)]
pub(super) fn verify_existing_sqlite_files(path: &Path) -> Result<(), MessageStoreError> {
    message_store::verify_existing_message_sqlite_files(path).map_err(|error| match error {
        MessagePathError::Io(error) => MessageStoreError::Io(error),
        MessagePathError::UnsafePath(cause) => MessageStoreError::UnsafePath(cause.into()),
    })
}

pub(super) fn try_stripe_lock_at(
    parent: &Path,
    value: &str,
    operation: bool,
) -> Result<Option<PtyInputStripeGuard>, MessageStoreError> {
    let lease = message_store::try_message_stripe_lock(parent, PTY_INPUT_LOCKS_DIR_NAME, || {
        let digest = Sha256::digest(value.as_bytes());
        let (count, prefix, index) = if operation {
            (
                PTY_INPUT_OPERATION_LOCK_STRIPES,
                "operation",
                (((digest[0] as usize) << 4) | ((digest[1] as usize) >> 4)),
            )
        } else {
            (
                PTY_INPUT_TARGET_LOCK_STRIPES,
                "target",
                (((digest[0] as usize) << 2) | ((digest[1] as usize) >> 6)),
            )
        };
        let width = if operation { 4 } else { 3 };
        let index = index % count;
        format!("{prefix}-{index:0width$x}.lock")
    })
    .map_err(|error| match error {
        MessagePathError::Io(error) => MessageStoreError::Io(error),
        MessagePathError::UnsafePath(cause) => MessageStoreError::UnsafePath(cause.into()),
    })?;
    Ok(lease.map(|lease| PtyInputStripeGuard { _lease: lease }))
}

/// [`try_stripe_lock_at`], with the cause of a failure in the log.
pub(super) fn try_stripe_lock_throttled(
    parent: &Path,
    value: &str,
    operation: bool,
    throttle: &StripeLockWarnThrottle,
) -> Result<Option<PtyInputStripeGuard>, MessageStoreError> {
    try_stripe_lock_at(parent, value, operation).inspect_err(|error| throttle.log_error(error))
}
