//! One queue per live session. Only the owner of a slot can retire it.
use std::collections::{HashMap, VecDeque};
use std::future::{pending, Future};
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{watch, Notify};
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
    legacy: HashMap<Uuid, (u64, Timing)>,
    sessions: HashMap<Uuid, VecDeque<Entry>>,
}

struct Entry {
    id: u64,
    head: watch::Sender<Option<Instant>>,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pending,
    Started,
    Diagnostic,
}

struct Slot {
    owner: Arc<Queues>,
    sid: Uuid,
    id: u64,
    retired: bool,
    capture: Option<LegacyCapture>,
}

pub(crate) struct Ticket<I> {
    slot: Slot,
    pub(crate) identity: I,
    head: watch::Receiver<Option<Instant>>,
    deadline: Option<Instant>,
    timing: Timing,
    legacy: bool,
    window: Window,
}

pub(crate) struct Turn<I> {
    slot: Slot,
    continuation: Option<Window>,
    pub(crate) identity: I,
    idle: Duration,
}

// Owned by the slot until the mailbox takes responsibility for the reservation.
pub(crate) struct LegacyCapture(Arc<Queues>, Uuid, u64);

impl Drop for LegacyCapture {
    fn drop(&mut self) {
        let mut registry = self.0.lock();
        if registry
            .legacy
            .get(&self.1)
            .is_some_and(|&(id, _)| id == self.2)
        {
            registry.legacy.remove(&self.1);
        }
    }
}

impl Queues {
    pub(super) fn legacy_timing(&self, sid: Uuid) -> Option<Timing> {
        self.lock().legacy.get(&sid).map(|&(_, timing)| timing)
    }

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
        if legacy && let Some(&(_, saved)) = registry.legacy.get(&sid) {
            return Err(Failure::LegacyReserved(saved));
        }
        let id = registry.sequence.checked_add(1).ok_or(Failure::Overflow)?;
        let now = Instant::now();
        let deadline = if timing.timeout.is_zero() {
            None
        } else {
            Some(now.checked_add(timing.timeout).ok_or(Failure::Overflow)?)
        };
        registry.sequence = id;
        if legacy {
            registry.legacy.insert(sid, (id, timing));
        }
        let queue = registry.sessions.entry(sid).or_default();
        let (sender, head) = watch::channel(queue.is_empty().then_some(now));
        queue.push_back(Entry {
            id,
            head: sender,
            stage: Stage::Pending,
        });
        Ok(Ticket {
            slot: Slot {
                owner: self.clone(),
                sid,
                id,
                retired: false,
                capture: legacy.then(|| LegacyCapture(self.clone(), sid, id)),
            },
            identity,
            head,
            deadline,
            timing,
            legacy,
            window: Window::default(),
        })
    }
}

impl Slot {
    fn head<'a>(&self, registry: &'a mut Registry) -> Option<&'a mut Entry> {
        registry.sessions.get_mut(&self.sid)?.front_mut()
    }

    fn decide(
        &self,
        registry: &mut Registry,
        expected: Stage,
        deadline: Option<Instant>,
        validate: impl FnOnce() -> Result<bool, Failure>,
        commit: impl FnOnce() -> bool,
    ) -> Result<bool, Failure> {
        let expired = || deadline.is_some_and(|at| Instant::now() >= at);
        if expired() {
            return Err(Failure::QueueExpired);
        }
        let first = self.head(registry).ok_or(Failure::Gone)?;
        if first.id != self.id {
            return Ok(false);
        }
        if first.stage != expected {
            return Err(Failure::Cancelled);
        }
        let ready = validate();
        if expired() {
            return Err(Failure::QueueExpired);
        }
        if !ready? {
            return Ok(false);
        }
        if !commit() {
            return Err(Failure::Cancelled);
        }
        first.stage = Stage::Started;
        Ok(true)
    }

    fn retire(&mut self, registry: &mut Registry) {
        self.retired = true;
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

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.retired {
            let owner = self.owner.clone();
            self.retire(&mut owner.lock());
        }
    }
}

async fn wait_head(head: &mut watch::Receiver<Option<Instant>>) -> Result<Instant, Failure> {
    loop {
        if let Some(at) = *head.borrow_and_update() {
            return Ok(at);
        }
        if head.changed().await.is_err() {
            return Err(Failure::Cancelled);
        }
    }
}

#[derive(Default)]
struct Window {
    since: Option<Instant>,
}

impl Window {
    #[cfg(test)]
    fn after_probe(
        &mut self,
        required: Duration,
        observation: Sample,
        interrupted: &AtomicBool,
    ) -> Duration {
        if interrupted.swap(false, Ordering::Relaxed) {
            self.since = None;
        }
        self.remaining(required, observation)
    }

    fn remaining(&mut self, required: Duration, observation: Sample) -> Duration {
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

    fn remaining_for_write(
        &mut self,
        idle: Duration,
        ready: bool,
        sample: &impl Fn(bool) -> Sample,
    ) -> Duration {
        if idle.is_zero() && ready {
            return Duration::ZERO;
        }
        let current = if ready { sample(true) } else { Sample::Busy };
        self.remaining(idle, current)
    }

    #[cfg(test)]
    async fn wait<P: Future<Output = Result<bool, Failure>>>(
        &mut self,
        required: Duration,
        interrupted: &AtomicBool,
        probe: impl Fn() -> P,
        sample: impl Fn(bool) -> Sample,
    ) -> Result<(), Failure> {
        while !required.is_zero() {
            let mirror = probe().await?;
            let remaining = self.after_probe(required, sample(mirror), interrupted);
            if remaining.is_zero() {
                break;
            }
            sleep(TICK.min(remaining)).await;
        }
        Ok(())
    }
}

impl<I> Ticket<I> {
    pub(crate) fn take_capture(&mut self) -> Option<LegacyCapture> {
        self.slot.capture.take()
    }

    #[cfg(test)]
    fn expired(&self) -> bool {
        self.deadline.is_some_and(|at| Instant::now() >= at)
    }

    #[cfg(test)]
    pub(crate) fn cancel(self) -> Failure {
        let _registry = self.slot.owner.lock();
        if self.expired() {
            Failure::QueueExpired
        } else {
            Failure::Cancelled
        }
    }

    // Only inspect acquired state or try-lock the detector. Never block on another lock.
    #[cfg(test)]
    fn try_start(
        &self,
        validate: &mut impl FnMut(&I) -> Result<bool, Failure>,
    ) -> Result<bool, Failure> {
        self.slot.decide(
            &mut self.slot.owner.lock(),
            Stage::Pending,
            self.deadline,
            || validate(&self.identity),
            || true,
        )
    }

    fn into_turn(self) -> Turn<I> {
        Turn {
            slot: self.slot,
            continuation: Some(Window::default()),
            identity: self.identity,
            idle: self.timing.idle,
        }
    }

    #[cfg(test)]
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

    #[cfg(test)]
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
                Ok(window.after_probe(idle, current, &interrupted).is_zero())
            })? {
                return Ok((self.into_turn(), value));
            }
            retry = true;
        }
    }
}

impl<I> Turn<I> {
    #[cfg(test)]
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

// The inner result is the injector's actual return, including errors after the first byte.
// A failed reset can retain the queue for its diagnostic without granting a continuation.
pub(crate) struct Diagnostic {
    _slot: Slot,
}

type Injection = Result<(), String>;
type Completion<I> = (
    Option<Turn<I>>,
    Option<Diagnostic>,
    Result<Injection, Failure>,
);

enum Decision {
    Pending,
    Retry,
    Authorized,
    Failed(Failure),
    Rejected,
}

struct Attempt<I> {
    ticket: Option<Ticket<I>>,
    turn: Option<Turn<I>>,
    deadline: Option<Instant>,
    decision: Decision,
    eligible: bool,
}

// A callback cannot keep the owner alive or authorize twice.
pub(crate) struct Permit<I, S> {
    state: std::sync::Weak<Mutex<Attempt<I>>>,
    sample: Arc<S>,
}

impl<I> Ticket<I> {
    fn wait_eligible(&mut self, mirror: bool, sample: &impl Fn(bool) -> Sample) -> Duration {
        let ready = mirror || (!self.legacy && self.timing.idle.is_zero());
        self.window
            .remaining_for_write(self.timing.idle, ready, sample)
    }

    fn try_start_now(
        ticket: &mut Option<Self>,
        registry: &mut Registry,
        validate: impl FnOnce(&I) -> Result<bool, Failure>,
        sample: &impl Fn(bool) -> Sample,
        commit: impl FnOnce() -> bool,
    ) -> Result<Option<Turn<I>>, Failure> {
        let t = ticket.as_mut().ok_or(Failure::Cancelled)?;
        let started = t.slot.decide(
            registry,
            Stage::Pending,
            t.deadline,
            || {
                let ready = validate(&t.identity)?;
                let left = t.window.remaining_for_write(t.timing.idle, ready, sample);
                Ok(left.is_zero())
            },
            commit,
        )?;
        if started {
            Ok(ticket.take().map(Self::into_turn))
        } else {
            Ok(None)
        }
    }

    pub(crate) async fn write<P, S, W>(
        self,
        probe: impl Fn() -> P,
        sample: S,
        cancel: impl Future<Output = ()>,
        write: impl FnMut(Permit<I, S>) -> W,
    ) -> Completion<I>
    where
        P: Future<Output = Result<bool, Failure>>,
        S: Fn(bool) -> Sample,
        W: Future<Output = Injection>,
    {
        let head = self.head.clone();
        Attempt::pending(self)
            .supervise(Some(head), probe, sample, cancel, write)
            .await
    }
}

impl<I> Turn<I> {
    fn wait_eligible(&mut self, mirror: bool, sample: &impl Fn(bool) -> Sample) -> Duration {
        self.continuation.as_mut().map_or(TICK, |window| {
            window.remaining_for_write(self.idle, mirror, sample)
        })
    }

    fn try_continue_now(
        &mut self,
        registry: &mut Registry,
        deadline: Option<Instant>,
        validate: impl FnOnce(&I) -> Result<bool, Failure>,
        sample: &impl Fn(bool) -> Sample,
        commit: impl FnOnce() -> bool,
    ) -> Result<bool, Failure> {
        let window = self.continuation.as_mut().ok_or(Failure::Cancelled)?;
        let result = self.slot.decide(
            registry,
            Stage::Started,
            deadline,
            || {
                let mirror = validate(&self.identity)?;
                let left = window.remaining_for_write(self.idle, mirror, sample);
                Ok(left.is_zero())
            },
            commit,
        );
        if !matches!(result, Ok(false)) {
            self.continuation = None;
        }
        result
    }

    // Keep this same window while the caller archives once and then waits for the writer.
    pub(crate) async fn wait_for_archive<P: Future<Output = Result<bool, Failure>>>(
        &mut self,
        deadline: Instant,
        probe: &impl Fn() -> P,
        sample: &impl Fn(bool) -> Sample,
        cancel: impl Future<Output = ()>,
    ) -> Result<(), Failure> {
        let wait = async {
            loop {
                let mirror = probe().await?;
                let left = self.wait_eligible(mirror, sample);
                if Instant::now() >= deadline {
                    return Err(Failure::QueueExpired);
                }
                if left.is_zero() {
                    return Ok(());
                }
                sleep(left.min(TICK)).await;
            }
        };
        tokio::select! {
            biased;
            _ = sleep_until(deadline) => Err(Failure::QueueExpired),
            _ = cancel => Err(Failure::Cancelled),
            result = wait => result,
        }
    }

    // Called at Cleared. The reset's deadline and observed inactivity no longer apply.
    pub(crate) async fn continue_write<P, S, W>(
        self,
        deadline: Option<Instant>,
        probe: impl Fn() -> P,
        sample: S,
        cancel: impl Future<Output = ()>,
        write: impl FnMut(Permit<I, S>) -> W,
    ) -> Completion<I>
    where
        P: Future<Output = Result<bool, Failure>>,
        S: Fn(bool) -> Sample,
        W: Future<Output = Injection>,
    {
        if self.continuation.is_none() {
            return (Some(self), None, Err(Failure::Cancelled));
        }
        Attempt {
            deadline,
            ticket: None,
            turn: Some(self),
            decision: Decision::Pending,
            eligible: false,
        }
        .supervise(None, probe, sample, cancel, write)
        .await
    }
}

impl<I> Attempt<I> {
    fn pending(ticket: Ticket<I>) -> Self {
        Self {
            deadline: ticket.deadline,
            ticket: Some(ticket),
            turn: None,
            decision: Decision::Pending,
            eligible: false,
        }
    }

    fn slot(&self) -> &Slot {
        if let Some(ticket) = &self.ticket {
            &ticket.slot
        } else {
            &self
                .turn
                .as_ref()
                .expect("write owns a ticket or turn")
                .slot
        }
    }

    fn retire(&mut self, registry: &mut Registry, failure: Failure) {
        if let Some(ticket) = &mut self.ticket {
            ticket.slot.retire(registry);
        }
        if let Some(turn) = &mut self.turn {
            turn.continuation = None;
        }
        self.decision = Decision::Failed(failure);
    }

    // Also arbitrate a menu/route/session rejection that never reached the callback.
    fn stop(&mut self, failure: Option<Failure>) {
        if !matches!(self.decision, Decision::Pending | Decision::Retry) {
            return;
        }
        let owner = self.slot().owner.clone();
        let mut registry = owner.lock();
        let slot = self.slot();
        let head = slot.head(&mut registry).filter(|entry| entry.id == slot.id);
        if self.deadline.is_some_and(|at| Instant::now() >= at) {
            self.retire(&mut registry, Failure::QueueExpired);
        } else if let Some(reason) = failure {
            self.retire(&mut registry, reason);
        } else if let Some(first) = head {
            if first.stage == Stage::Pending && self.ticket.as_ref().is_some_and(|t| t.legacy) {
                first.stage = Stage::Diagnostic;
                self.deadline = None;
            } else if let Some(ticket) = &mut self.ticket {
                ticket.slot.retire(&mut registry);
            } else if let Some(turn) = &mut self.turn {
                turn.continuation = None;
            }
            self.decision = Decision::Rejected;
        } else {
            self.retire(&mut registry, Failure::Gone);
        }
    }

    fn authorize(
        &mut self,
        validate: impl FnOnce(&I) -> Result<bool, Failure>,
        sample: &impl Fn(bool) -> Sample,
        commit: impl FnOnce() -> bool,
    ) -> bool {
        if !matches!(self.decision, Decision::Pending) {
            return false;
        }
        let owner = self.slot().owner.clone();
        let mut registry = owner.lock();
        let slot = self.slot();
        if slot
            .head(&mut registry)
            .is_none_or(|head| head.id != slot.id)
        {
            let failure = if self.deadline.is_some_and(|at| Instant::now() >= at) {
                Failure::QueueExpired
            } else {
                Failure::Gone
            };
            self.retire(&mut registry, failure);
            return false;
        }
        let verdict = if let Some(turn) = &mut self.turn {
            turn.try_continue_now(&mut registry, self.deadline, validate, sample, commit)
        } else {
            let ticket = &mut self.ticket;
            Ticket::try_start_now(ticket, &mut registry, validate, sample, commit).map(|turn| {
                self.turn = turn;
                self.turn.is_some()
            })
        };
        match verdict {
            Ok(true) => self.decision = Decision::Authorized,
            Ok(false) => self.decision = Decision::Retry,
            Err(failure) => self.retire(&mut registry, failure),
        }
        matches!(self.decision, Decision::Authorized)
    }
}

impl<I, S: Fn(bool) -> Sample> Permit<I, S> {
    // Validate identity and authority against protected facts. Err is terminal, false
    // means not ready (including the Legacy mirror even at zero idle). No I/O or waits.
    pub(crate) fn authorize(
        self,
        validate: impl FnOnce(&I) -> Result<bool, Failure>,
        commit: impl FnOnce() -> bool,
    ) -> Injection {
        if let Some(state) = self.state.upgrade() {
            if lock_attempt(&state).authorize(validate, &*self.sample, commit) {
                return Ok(());
            }
        }
        Err("FIFO write not authorized".into())
    }
}

fn lock_attempt<I>(state: &Mutex<Attempt<I>>) -> MutexGuard<'_, Attempt<I>> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl<I> Attempt<I> {
    fn observe(&mut self, mirror: bool, sample: &impl Fn(bool) -> Sample) -> Duration {
        let left = if let Some(ticket) = &mut self.ticket {
            ticket.wait_eligible(mirror, sample)
        } else if let Some(turn) = &mut self.turn {
            turn.wait_eligible(mirror, sample)
        } else {
            return TICK;
        };
        self.eligible = left.is_zero();
        if self.eligible {
            TICK
        } else {
            left.min(TICK)
        }
    }

    fn threshold(&self) -> Option<Instant> {
        if let Some(ticket) = &self.ticket {
            ticket.window.since?.checked_add(ticket.timing.idle)
        } else {
            let turn = self.turn.as_ref()?;
            turn.continuation.as_ref()?.since?.checked_add(turn.idle)
        }
    }

    async fn monitor<P>(
        state: &Mutex<Self>,
        mut head: Option<watch::Receiver<Option<Instant>>>,
        probe: &impl Fn() -> P,
        sample: &impl Fn(bool) -> Sample,
        ready: &Notify,
        retry: &Notify,
    ) -> Result<(), Failure>
    where
        P: Future<Output = Result<bool, Failure>>,
    {
        loop {
            let promoted = head.as_ref().is_none_or(|rx| rx.borrow().is_some());
            let read = probe();
            tokio::pin!(read);
            let mirror = loop {
                tokio::select! {
                    biased;
                    result = &mut read => break result?,
                    _ = sleep(TICK) => {
                        // One slow read stays pending. Unknown time earns no credit.
                        if promoted {
                            lock_attempt(state).observe(false, sample);
                        }
                    }
                }
            };
            if !promoted {
                if let Some(rx) = &mut head {
                    tokio::select! {
                        result = wait_head(rx) => { result?; }
                        _ = sleep(TICK) => {}
                    }
                }
                continue;
            }
            let (delay, threshold) = {
                let mut attempt = lock_attempt(state);
                if !matches!(attempt.decision, Decision::Pending | Decision::Retry) {
                    return Ok(());
                }
                let delay = attempt.observe(mirror, sample);
                if attempt.eligible {
                    ready.notify_one();
                }
                (delay, attempt.threshold())
            };
            // Contention preserves the window even before the first writer attempt.
            // Once its threshold has passed, keep the normal delay to avoid spinning.
            let now = Instant::now();
            let next = match threshold {
                Some(at) if at > now => at.min(now + delay),
                _ => now + delay,
            };
            // A final sample under the writer can reveal newer activity.
            tokio::select! {
                _ = sleep_until(next) => {}
                _ = retry.notified() => {
                    let due = lock_attempt(state).threshold().unwrap_or(next);
                    sleep_until(due.min(next)).await;
                }
            }
        }
    }

    async fn supervise<P, S, W>(
        self,
        head: Option<watch::Receiver<Option<Instant>>>,
        probe: impl Fn() -> P,
        sample: S,
        cancel: impl Future<Output = ()>,
        mut write: impl FnMut(Permit<I, S>) -> W,
    ) -> Completion<I>
    where
        P: Future<Output = Result<bool, Failure>>,
        S: Fn(bool) -> Sample,
        W: Future<Output = Injection>,
    {
        let deadline = self.deadline;
        let state = Arc::new(Mutex::new(self));
        let sample = Arc::new(sample);
        let ready = Notify::new();
        let retry = Notify::new();
        let work = async {
            loop {
                ready.notified().await;
                if !lock_attempt(&state).eligible {
                    continue;
                }
                let result = write(Permit {
                    state: Arc::downgrade(&state),
                    sample: sample.clone(),
                })
                .await;
                let mut attempt = lock_attempt(&state);
                if !matches!(attempt.decision, Decision::Retry) {
                    attempt.stop(result.is_ok().then_some(Failure::Cancelled));
                    break result;
                }
                attempt.eligible = false;
                attempt.decision = Decision::Pending;
                if attempt.threshold().is_some_and(|at| at > Instant::now()) {
                    retry.notify_one();
                }
            }
        };
        let expiry = async {
            match deadline {
                Some(at) => sleep_until(at).await,
                None => pending().await,
            }
        };
        tokio::pin!(work);
        // Leave the race on the very poll that grants permission, even when the
        // injector has already suspended on Enter. Only the owner polls this future.
        let until_start = std::future::poll_fn(|cx| {
            use std::task::Poll;
            match work.as_mut().poll(cx) {
                Poll::Ready(result) => Poll::Ready(Some(result)),
                Poll::Pending if matches!(lock_attempt(&state).decision, Decision::Authorized) => {
                    Poll::Ready(None)
                }
                Poll::Pending => Poll::Pending,
            }
        });
        let stop = tokio::select! {
            biased;
            _ = expiry => Err(Failure::QueueExpired),
            _ = cancel => Err(Failure::Cancelled),
            result = Self::monitor(&state, head, &probe, &*sample, &ready, &retry) => {
                Err(result.err().unwrap_or(Failure::Cancelled))
            }
            result = until_start => Ok(result),
        };
        let result = match stop {
            Ok(Some(result)) => result,
            Ok(None) => work.await,
            Err(reason) => {
                // Check the decision again before dropping a pending injector.
                let authorized = {
                    let mut attempt = lock_attempt(&state);
                    attempt.stop(Some(reason));
                    matches!(attempt.decision, Decision::Authorized)
                };
                if !authorized {
                    return lock_attempt(&state).complete(Ok(()));
                }
                work.await
            }
        };
        let (turn, mut diagnostic, result) = lock_attempt(&state).complete(result);
        // A route error has no protected session snapshot. Confirm the destination
        // before handing the diagnostic guard to the caller, preserving the error.
        if diagnostic.is_some() && probe().await.is_err() {
            diagnostic = None;
        }
        (turn, diagnostic, result)
    }

    fn complete(&mut self, result: Injection) -> Completion<I> {
        let decision = std::mem::replace(&mut self.decision, Decision::Rejected);
        let result = match decision {
            Decision::Failed(failure) => Err(failure),
            Decision::Authorized | Decision::Rejected => Ok(result),
            Decision::Pending | Decision::Retry => Err(Failure::Cancelled),
        };
        let diagnostic = self
            .ticket
            .take()
            .filter(|t| !t.slot.retired)
            .map(|t| Diagnostic { _slot: t.slot });
        (self.turn.take(), diagnostic, result)
    }
}

#[cfg(test)]
mod tests;
