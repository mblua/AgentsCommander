use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};
#[cfg(test)]
use uuid::Uuid;

pub(crate) const CONTAINER_SHUTDOWN_WORKER_CAPACITY: usize = 4;
pub(crate) const CONTAINER_SHUTDOWN_QUEUE_CAPACITY: usize = 64;
pub(crate) const CONTAINER_SHUTDOWN_FALLBACK_CAPACITY: usize = 1;
pub(crate) const CONTAINER_SHUTDOWN_POLL: Duration = Duration::from_millis(2);
pub(crate) const CONTAINER_SHUTDOWN_IDLE_RECHECK: Duration = Duration::from_secs(1);
pub(crate) const CONTAINER_SHUTDOWN_DROP_GRACE: Duration = Duration::from_secs(1);

type SweepNow = Arc<dyn Fn() -> Instant + Send + Sync>;
type SweepWait = Arc<dyn Fn(&'static str, Duration) + Send + Sync>;

/// Clock read and bounded wait of one global sweep invocation. Production uses
/// `Instant::now` and `std::thread::sleep`; tests pass a logical clock by invocation.
#[derive(Clone)]
pub(crate) struct ContainerSweepClock {
    now: SweepNow,
    wait: SweepWait,
    #[cfg(test)]
    probe: Option<Arc<dyn Fn(SweepProbe) + Send + Sync>>,
}

/// Test-only marks published by the sweep at its admission decisions.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SweepProbe {
    TransferCut,
    TransferAttempt(Uuid),
    DrainCut,
    EpochStartEntered,
    EpochOpened,
}

/// First idle decision a real worker takes in a `GlobalSweep` epoch, sent once per epoch.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SweepIdleAck {
    pub(crate) global_sweep: bool,
    pub(crate) observed: Instant,
    pub(crate) live: bool,
    pub(crate) terminating: bool,
    pub(crate) producers: usize,
    pub(crate) remaining: Option<Duration>,
}

#[cfg(test)]
pub(crate) struct SweepIdleObserver {
    pub(crate) sender: std::sync::mpsc::Sender<SweepIdleAck>,
    pub(crate) acked: bool,
}

impl ContainerSweepClock {
    pub(crate) fn native() -> Self {
        Self {
            now: Arc::new(Instant::now),
            wait: Arc::new(|_, step| std::thread::sleep(step)),
            #[cfg(test)]
            probe: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        now: SweepNow,
        wait: SweepWait,
        probe: Option<Arc<dyn Fn(SweepProbe) + Send + Sync>>,
    ) -> Self {
        Self { now, wait, probe }
    }

    pub(crate) fn now(&self) -> Instant {
        (self.now)()
    }

    /// Waits `step`, capped to what is left before `deadline`; `false` when nothing is left.
    pub(crate) fn wait_until(&self, site: &'static str, deadline: Instant, step: Duration) -> bool {
        let remaining = deadline.saturating_duration_since(self.now());
        if remaining.is_zero() {
            return false;
        }
        (self.wait)(site, step.min(remaining));
        true
    }

    #[cfg(test)]
    pub(crate) fn probe(&self, mark: SweepProbe) {
        if let Some(probe) = &self.probe {
            probe(mark);
        }
    }
}

pub(crate) fn lock_mutex_until<T>(
    mutex: &Mutex<T>,
    deadline: Instant,
) -> Option<MutexGuard<'_, T>> {
    lock_mutex_until_with_clock(mutex, deadline, &ContainerSweepClock::native())
}

pub(crate) fn lock_mutex_until_with_clock<'a, T>(
    mutex: &'a Mutex<T>,
    deadline: Instant,
    clock: &ContainerSweepClock,
) -> Option<MutexGuard<'a, T>> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(error)) => return Some(error.into_inner()),
            Err(TryLockError::WouldBlock) => {
                if !clock.wait_until("lockMutex", deadline, CONTAINER_SHUTDOWN_POLL) {
                    return None;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerShutdownReport {
    pub terminal: bool,
    pub retained: Vec<String>,
}
