//! One queue per live session. Only the owner of a slot can retire it.
use std::collections::{HashMap, VecDeque};
use std::future::{pending, Future};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{sleep, sleep_until, Instant};
use uuid::Uuid;

const TICK: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing {
    pub timeout: Duration,
    pub idle: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    QueueExpired,
    Cancelled,
    Gone,
    Overflow,
    MissingPolicy,
    LegacyReserved(Timing),
}

impl Timing {
    pub(crate) fn seconds(timeout: u32, idle: u32) -> Self {
        Self {
            timeout: Duration::from_secs(timeout.into()),
            idle: Duration::from_secs(idle.into()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Message,
    Handoff,
    Close,
    Purge,
}

impl Action {
    pub(crate) fn select<T>(
        self,
        message: T,
        handoff: T,
        close: T,
        purge: T,
    ) -> Result<T, Failure> {
        [
            (Self::Message, message),
            (Self::Handoff, handoff),
            (Self::Close, close),
            (Self::Purge, purge),
        ]
        .into_iter()
        .find_map(|(action, policy)| (action == self).then_some(policy))
        .ok_or(Failure::MissingPolicy)
    }
}

pub(crate) enum Sample {
    Busy,
    Contended,
    Idle(Duration, Option<Duration>),
}

#[derive(Default)]
pub(super) struct Queues(Mutex<Registry>);

#[derive(Default)]
struct Registry {
    sequence: u64,
    sessions: HashMap<Uuid, VecDeque<Entry>>,
}

struct Entry {
    id: u64,
    legacy: Option<Timing>,
    head: watch::Sender<Option<Instant>>,
    started: bool,
}

struct Slot {
    owner: Arc<Queues>,
    sid: Uuid,
    id: u64,
}

pub(crate) struct Ticket<I> {
    slot: Slot,
    pub(crate) identity: I,
    head: watch::Receiver<Option<Instant>>,
    deadline: Option<Instant>,
    timing: Timing,
}

pub(crate) struct Turn<I> {
    _slot: Slot,
    pub(crate) identity: I,
    idle: Duration,
}

impl Queues {
    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn admit<I>(
        self: &Arc<Self>,
        sid: Uuid,
        identity: I,
        timing: Timing,
        legacy: bool,
    ) -> Result<Ticket<I>, Failure> {
        let mut registry = self.lock();
        if legacy {
            if let Some(saved) = registry
                .sessions
                .get(&sid)
                .and_then(|q| q.iter().find_map(|entry| entry.legacy))
            {
                return Err(Failure::LegacyReserved(saved));
            }
        }
        let id = registry.sequence.checked_add(1).ok_or(Failure::Overflow)?;
        let now = Instant::now();
        let deadline = if timing.timeout.is_zero() {
            None
        } else {
            Some(now.checked_add(timing.timeout).ok_or(Failure::Overflow)?)
        };
        registry.sequence = id;
        let queue = registry.sessions.entry(sid).or_default();
        let (sender, head) = watch::channel(queue.is_empty().then_some(now));
        queue.push_back(Entry {
            id,
            legacy: legacy.then_some(timing),
            head: sender,
            started: false,
        });
        Ok(Ticket {
            slot: Slot {
                owner: self.clone(),
                sid,
                id,
            },
            identity,
            head,
            deadline,
            timing,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut registry = self.owner.lock();
        let Some(queue) = registry.sessions.get_mut(&self.sid) else {
            return;
        };
        let Some(index) = queue.iter().position(|entry| entry.id == self.id) else {
            return;
        };
        queue.remove(index);
        if index == 0 {
            if let Some(next) = queue.front() {
                next.head.send_replace(Some(Instant::now()));
            } else {
                registry.sessions.remove(&self.sid);
            }
        }
    }
}

async fn wait_head(head: &mut watch::Receiver<Option<Instant>>) -> Result<Instant, Failure> {
    loop {
        if let Some(at) = *head.borrow_and_update() {
            return Ok(at);
        }
        head.changed().await.map_err(|_| Failure::Cancelled)?;
    }
}

#[derive(Default)]
struct Window {
    since: Option<Instant>,
}

impl Window {
    fn remaining(
        &mut self,
        required: Duration,
        observation: Sample,
        interrupted: &AtomicBool,
    ) -> Duration {
        if interrupted.swap(false, Ordering::Relaxed) {
            self.since = None;
        }
        let now = Instant::now();
        match observation {
            Sample::Busy => self.since = None,
            Sample::Contended => return TICK,
            Sample::Idle(activity, resize) => {
                let start = self.since.get_or_insert(now);
                let elapsed = now.duration_since(*start);
                if resize.is_some_and(|age| age < elapsed) {
                    // Even a completed grace period invalidates the old window.
                    *start = now;
                } else if activity < elapsed {
                    *start = now - activity;
                }
                return required.saturating_sub(now.duration_since(*start));
            }
        }
        TICK
    }

    async fn wait<P: Future<Output = Result<bool, Failure>>>(
        &mut self,
        required: Duration,
        interrupted: &AtomicBool,
        probe: impl Fn() -> P,
        sample: impl Fn(bool) -> Sample,
    ) -> Result<(), Failure> {
        while !required.is_zero() {
            let mirror = probe().await?;
            let remaining = self.remaining(required, sample(mirror), interrupted);
            if remaining.is_zero() {
                break;
            }
            sleep(TICK.min(remaining)).await;
        }
        Ok(())
    }
}

impl<I> Ticket<I> {
    fn expired(&self) -> bool {
        self.deadline.is_some_and(|at| Instant::now() >= at)
    }

    pub(crate) fn cancel(self) -> Failure {
        let _registry = self.slot.owner.lock();
        if self.expired() {
            Failure::QueueExpired
        } else {
            Failure::Cancelled
        }
    }

    // Only inspect acquired state or try-lock the detector. Never block on another lock.
    fn try_start(
        &self,
        validate: &mut impl FnMut(&I) -> Result<bool, Failure>,
    ) -> Result<bool, Failure> {
        let mut registry = self.slot.owner.lock();
        if self.expired() {
            return Err(Failure::QueueExpired);
        }
        let Some(first) = registry
            .sessions
            .get_mut(&self.slot.sid)
            .and_then(|queue| queue.front_mut())
        else {
            return Err(Failure::Gone);
        };
        if first.id != self.slot.id {
            return Ok(false);
        }
        if first.started {
            return Err(Failure::Cancelled);
        }
        let ready = validate(&self.identity);
        if self.expired() {
            return Err(Failure::QueueExpired);
        }
        first.started = ready?;
        Ok(first.started)
    }

    pub(crate) async fn wait_ready<P>(
        self,
        probe: impl Fn() -> P,
        sample: impl Fn(bool) -> Sample,
        cancel: impl Future<Output = ()>,
    ) -> Result<Turn<I>, Failure>
    where
        P: Future<Output = Result<bool, Failure>>,
    {
        let idle = self.timing.idle;
        let validate = |_: &I, mirror: &bool| Ok(idle.is_zero() || *mirror);
        let (turn, _) = self.start(&probe, sample, &probe, validate, cancel).await?;
        Ok(turn)
    }

    pub(crate) async fn start<P, R, V>(
        mut self,
        probe: impl Fn() -> P,
        sample: impl Fn(bool) -> Sample,
        mut prepare: impl FnMut() -> R,
        mut validate: impl FnMut(&I, &V) -> Result<bool, Failure>,
        cancel: impl Future<Output = ()>,
    ) -> Result<(Turn<I>, V), Failure>
    where
        P: Future<Output = Result<bool, Failure>>,
        R: Future<Output = Result<V, Failure>>,
    {
        let deadline = self.deadline;
        let expiry = async move {
            match deadline {
                Some(at) => sleep_until(at).await,
                None => pending().await,
            }
        };
        // Keep a single probe alive across ticks, independent of slow permission or PTY reads.
        // Both futures run in this task. Keep a negative mirror even across a slow prepare.
        let interrupted = AtomicBool::new(false);
        let disappearance = async {
            while let Ok(mirror) = probe().await {
                if !mirror {
                    interrupted.store(true, Ordering::Relaxed);
                }
                sleep(TICK).await;
            }
        };
        tokio::pin!(expiry, cancel, disappearance);
        // One window per ticket, first sampled only after promotion.
        let mut window = Window::default();
        let idle = self.timing.idle;
        let mut retry = false;
        loop {
            let work = async {
                wait_head(&mut self.head).await?;
                if retry {
                    sleep(TICK).await;
                }
                window.wait(idle, &interrupted, &probe, &sample).await?;
                prepare().await
            };
            let value = tokio::select! {
                biased;
                _ = &mut expiry => return Err(Failure::QueueExpired),
                _ = &mut cancel => return Err(self.cancel()),
                _ = &mut disappearance => return Err(Failure::Gone),
                result = work => result?,
            };
            if self.try_start(&mut |identity| {
                let ready = validate(identity, &value)?;
                if idle.is_zero() {
                    return Ok(ready);
                }
                let current = if ready { sample(true) } else { Sample::Busy };
                Ok(window.remaining(idle, current, &interrupted).is_zero())
            })? {
                return Ok((
                    Turn {
                        _slot: self.slot,
                        identity: self.identity,
                        idle: self.timing.idle,
                    },
                    value,
                ));
            }
            retry = true;
        }
    }
}

impl<I> Turn<I> {
    pub(crate) async fn fresh_idle<P: Future<Output = Result<bool, Failure>>>(
        &self,
        probe: impl Fn() -> P,
        sample: impl Fn(bool) -> Sample,
    ) -> Result<(), Failure> {
        if self.idle.is_zero() {
            return probe().await.map(|_| ());
        }
        Window::default()
            .wait(self.idle, &AtomicBool::new(false), probe, sample)
            .await
    }
}

#[cfg(test)]
mod tests;
