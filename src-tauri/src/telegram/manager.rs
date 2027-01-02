//! Telegram reader manager: tracks running session readers and who needs
//! them. It does not talk to the Telegram API.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::capture::key::Cut;
use crate::capture::registry::CaptureRegistry;
use crate::errors::AppError;
use crate::network::OutboundNetwork;
use crate::pty::manager::PtyManager;
pub use crate::pty::output_senders::OutputSenderMap;
use crate::session::profile::CodingAgentKind;
use crate::telegram::bridge::{self, BridgeHandle, ReaderDest, ReaderDestSender, ReaderTask};
use crate::telegram::types::{BridgeInfo, BridgeStatus, TelegramBotConfig};

/// Who is asking for a session's transcript reader.
///
/// A demand is a `(session_id, consumer)` pair. Adding one **never** restarts a
/// running reader; releasing the last one cancels it and closes the session's
/// `CaptureRegistry` entry.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReaderConsumer {
    /// A Telegram bot is attached to the session.
    Bot,
    /// The room wants a reader because Co-managed is effective for the session.
    Room,
}

/// How many times a `(session_id, consumer)` demand has been released.
///
/// Every release moves it, including one that removed nothing, so a raise that
/// sampled it before resolving readiness can tell, under the bridge lock, that
/// a release overtook it. Distinct from `reader_id`, the other `u64` counter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DemandEpoch(u64);

impl DemandEpoch {
    /// The epoch of a demand that has never been released.
    pub const ZERO: Self = Self(0);
}

/// A live reader task and the demands keeping it alive.
///
/// The reader lives here and **not** in [`BridgeHandle::tasks`]: a room can ask
/// for a reader without a bot, and a bot can attach over a reader that is
/// already running.
pub struct ReaderEntry {
    /// Stable for the lifetime of the reader task. A demand added over a live
    /// reader leaves this value alone, which is what pins "adding a demand
    /// never restarts the reader".
    pub reader_id: u64,
    cancel: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
    dest: ReaderDestSender,
    frontier: Arc<Mutex<Option<Cut>>>,
    demands: BTreeSet<ReaderConsumer>,
}

impl ReaderEntry {
    /// Wrap a freshly spawned reader, with no demand yet: the caller records
    /// the demand that caused it through [`TelegramBridgeManager::reader_install`].
    pub fn new(reader_id: u64, spawned: ReaderTask) -> Self {
        Self {
            reader_id,
            cancel: spawned.cancel,
            tasks: spawned.tasks,
            dest: spawned.dest,
            frontier: spawned.frontier,
            demands: BTreeSet::new(),
        }
    }
}

#[cfg(test)]
type QueuedBridgeTaskFactory = Box<dyn FnOnce(CancellationToken) -> JoinHandle<()> + Send>;

#[cfg(test)]
type OnAttachProbe = Box<dyn FnMut(Uuid) + Send>;

pub struct TelegramBridgeManager {
    bridges: HashMap<Uuid, BridgeHandle>,
    bot_assignments: HashMap<String, Uuid>,
    /// Bots currently draining a detached bridge before re-attach or final
    /// detach completion. Checked under the same manager lock as
    /// `bot_assignments` to prevent concurrent hijack during the drain window.
    draining_bots: HashSet<String>,
    output_senders: OutputSenderMap,
    /// The per-session readers and their demands. Separate from
    /// `bridges`, because a reader outlives every bot attached to it.
    readers: HashMap<Uuid, ReaderEntry>,
    next_reader_id: u64,
    /// The single registry created in `lib.rs` (phase 3 section 5.1). The
    /// manager closes a session's entry when the last demand is released.
    captures: Arc<CaptureRegistry>,
    /// Release counters per `(session, consumer)`. Never pruned: pruning
    /// on `reader_release_all` would reset the epoch a racing raise sampled.
    demand_epochs: HashMap<(Uuid, ReaderConsumer), u64>,
    #[cfg(test)]
    detach_counts: HashMap<Uuid, usize>,
    #[cfg(test)]
    queued_test_bridge_tasks: HashMap<Uuid, QueuedBridgeTaskFactory>,
    #[cfg(test)]
    on_attach_probe: Option<OnAttachProbe>,
}

pub type TelegramBridgeState = Arc<tokio::sync::Mutex<TelegramBridgeManager>>;

#[must_use = "BridgeShutdown must be consumed with spawn_wait_or_abort() or abort_now() \
              after releasing TelegramBridgeState"]
pub struct BridgeShutdown {
    session_id: Uuid,
    tasks: Vec<JoinHandle<()>>,
}

/// The line of a bridge task that did not end well, or `None` for a cancelled
/// one. The message of the panic can carry text of the session, so it stays out.
fn panicked_task_line(session_id: Uuid, error: &tokio::task::JoinError) -> Option<String> {
    (!error.is_cancelled())
        .then(|| format!("[telegram] Bridge task for session {session_id} panicked"))
}

fn warn_if_panicked(session_id: Uuid, error: &tokio::task::JoinError) {
    if let Some(line) = panicked_task_line(session_id, error) {
        log::warn!("{line}");
    }
}

impl BridgeShutdown {
    pub fn abort_now(self) {
        for task in self.tasks {
            task.abort();
        }
    }

    pub(crate) async fn wait_or_abort(self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        for mut task in self.tasks {
            if Instant::now() >= deadline {
                task.abort();
                continue;
            }

            match timeout_at(deadline, &mut task).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => warn_if_panicked(self.session_id, &e),
                Err(_) => {
                    task.abort();
                    log::warn!(
                        "[telegram] Bridge task for session {} did not stop within timeout",
                        self.session_id
                    );
                }
            }
        }
    }

    /// Proof variant of `wait_or_abort`: same deadline, but an aborted task is
    /// then awaited too. True only if every task ended `Ok` or cancelled; a panicked task
    /// is false. Never returns while a task still runs.
    pub(crate) async fn wait_until_stopped(self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut stopped = true;
        for mut task in self.tasks {
            let mut finished = None;
            if Instant::now() < deadline {
                match timeout_at(deadline, &mut task).await {
                    Ok(joined) => finished = Some(joined),
                    Err(_) => log::warn!(
                        "[telegram] Bridge task for session {} did not stop within timeout",
                        self.session_id
                    ),
                }
            }
            let joined = match finished {
                Some(joined) => joined,
                None => {
                    task.abort();
                    (&mut task).await
                }
            };
            if let Err(e) = &joined {
                warn_if_panicked(self.session_id, e);
            }
            stopped &= joined.is_ok() || joined.as_ref().is_err_and(|e| e.is_cancelled());
        }
        stopped
    }
}

impl TelegramBridgeManager {
    /// Every caller outside `lib.rs` gets a private registry: only the single
    /// app-wide one, created in `lib.rs` and stored in Tauri state (phase 3
    /// section 5.1), is shared, and it arrives through
    /// [`Self::with_captures`]. Keeping this signature stable is what holds
    /// phase 4's diff to its ten paths.
    pub fn new(output_senders: OutputSenderMap) -> Self {
        Self::with_captures(output_senders, Arc::new(CaptureRegistry::new()))
    }

    pub fn with_captures(output_senders: OutputSenderMap, captures: Arc<CaptureRegistry>) -> Self {
        Self {
            bridges: HashMap::new(),
            bot_assignments: HashMap::new(),
            draining_bots: HashSet::new(),
            output_senders,
            readers: HashMap::new(),
            next_reader_id: 1,
            captures,
            demand_epochs: HashMap::new(),
            #[cfg(test)]
            detach_counts: HashMap::new(),
            #[cfg(test)]
            queued_test_bridge_tasks: HashMap::new(),
            #[cfg(test)]
            on_attach_probe: None,
        }
    }

    // ── Reader demands (phase 4 section 5) ──────────────────────────

    /// The shared capture registry, so the supervisor can `open` a session's
    /// endpoints before spawning its reader.
    pub fn captures(&self) -> &Arc<CaptureRegistry> {
        &self.captures
    }

    /// True when a reader task already exists for `session_id`.
    pub fn reader_is_running(&self, session_id: Uuid) -> bool {
        self.readers.contains_key(&session_id)
    }

    /// The reader's stable identity, or `None` when no reader is running.
    pub fn reader_id(&self, session_id: Uuid) -> Option<u64> {
        self.readers.get(&session_id).map(|entry| entry.reader_id)
    }

    /// The release epoch of `consumer`'s demand on `session_id`;
    /// [`DemandEpoch::ZERO`] when it has never been released.
    pub fn demand_epoch(&self, session_id: Uuid, consumer: ReaderConsumer) -> DemandEpoch {
        DemandEpoch(
            self.demand_epochs
                .get(&(session_id, consumer))
                .copied()
                .unwrap_or(0),
        )
    }

    fn bump_demand_epoch(&mut self, session_id: Uuid, consumer: ReaderConsumer) {
        let epoch = self
            .demand_epochs
            .entry((session_id, consumer))
            .or_insert(0);
        *epoch = epoch.wrapping_add(1);
    }

    /// The demands currently keeping `session_id`'s reader alive.
    pub fn reader_demands(&self, session_id: Uuid) -> BTreeSet<ReaderConsumer> {
        self.readers
            .get(&session_id)
            .map(|entry| entry.demands.clone())
            .unwrap_or_default()
    }

    /// Hand out the next reader identity. Callers spawn the task, then pass the
    /// resulting [`ReaderEntry`] to [`Self::reader_install`], all while holding
    /// this manager's lock, so no second demand can race the spawn.
    pub fn next_reader_id(&mut self) -> u64 {
        let id = self.next_reader_id;
        self.next_reader_id += 1;
        id
    }

    /// Install a freshly spawned reader together with the demand that caused it.
    pub fn reader_install(
        &mut self,
        session_id: Uuid,
        entry: ReaderEntry,
        consumer: ReaderConsumer,
    ) {
        debug_assert!(
            !self.readers.contains_key(&session_id),
            "callers check reader_is_running under this lock before spawning"
        );
        if let Some(stale) = self.readers.insert(session_id, entry) {
            // Defensive: never leak a task. Adding a demand must not restart a
            // running reader, so reaching here is a caller bug.
            stale.cancel.cancel();
        }
        if let Some(entry) = self.readers.get_mut(&session_id) {
            entry.demands.insert(consumer);
        }
    }

    /// Register `consumer` against a **running** reader.
    ///
    /// Idempotent, and the reader is never restarted: the new consumer simply
    /// joins it. For [`ReaderConsumer::Bot`] the destination is switched, which
    /// is what runs the three §6 transitions inside the reader task. Repeating
    /// the same Bot destination is **not** a transition: no watch update, no
    /// preamble and no buffer discard (section 5). Returns `false` when no
    /// reader is running for `session_id`.
    pub fn reader_demand_add(
        &mut self,
        session_id: Uuid,
        consumer: ReaderConsumer,
        dest: Option<ReaderDest>,
    ) -> bool {
        let Some(entry) = self.readers.get_mut(&session_id) else {
            return false;
        };
        let joined = entry.demands.insert(consumer);
        if joined {
            // The new consumer joins a reader that was already running, so the
            // records it already produced are not candidates for it: record a
            // cut at the reader's current frontier (section 5, phase 3
            // section 7). Nothing is restarted.
            if let Some(slot) = self.captures.slot(&session_id.to_string()) {
                if let Some(cut) = entry.frontier.lock().ok().and_then(|f| f.clone()) {
                    slot.set_cut(cut);
                }
            }
        }
        if consumer == ReaderConsumer::Bot {
            // A repeated demand with the same destination is a no-op: sending
            // it again would make the watcher discard its pending buffer and
            // re-run the preamble for no reason.
            let unchanged = !joined && entry.dest.current() == dest;
            if !unchanged {
                entry.dest.send(dest);
            }
        }
        true
    }

    /// Release `consumer`'s demand.
    ///
    /// Releasing the **bot** demand while a room demand remains keeps the
    /// reader running and stops Telegram sends. Releasing the **last** demand
    /// cancels the reader, drops its state and closes the session's
    /// `CaptureRegistry` entry; the returned shutdown must be awaited outside
    /// `TelegramBridgeState` (section 9).
    #[must_use = "the reader shutdown must be consumed after releasing TelegramBridgeState"]
    pub fn reader_demand_release(
        &mut self,
        session_id: Uuid,
        consumer: ReaderConsumer,
    ) -> Option<BridgeShutdown> {
        self.bump_demand_epoch(session_id, consumer);
        let entry = self.readers.get_mut(&session_id)?;
        let removed = entry.demands.remove(&consumer);
        // Releasing an **absent** Bot demand must not send a `None` transition:
        // the reader keeps sending until its demand is genuinely released.
        if consumer == ReaderConsumer::Bot && removed {
            entry.dest.send(None);
        }
        if !entry.demands.is_empty() {
            return None;
        }
        let entry = self.readers.remove(&session_id)?;
        entry.cancel.cancel();
        self.captures.close(&session_id.to_string());
        Some(BridgeShutdown {
            session_id,
            tasks: entry.tasks,
        })
    }

    /// Release **every** demand for `session_id`. Destroy and shutdown do this;
    /// a persistence rollback releases only the bot demand (section 5).
    #[must_use = "the reader shutdown must be consumed after releasing TelegramBridgeState"]
    pub fn reader_release_all(&mut self, session_id: Uuid) -> Option<BridgeShutdown> {
        self.bump_demand_epoch(session_id, ReaderConsumer::Bot);
        self.bump_demand_epoch(session_id, ReaderConsumer::Room);
        let entry = self.readers.remove(&session_id)?;
        entry.cancel.cancel();
        self.captures.close(&session_id.to_string());
        Some(BridgeShutdown {
            session_id,
            tasks: entry.tasks,
        })
    }

    // The 8-argument signature is the frozen plan spec (§5.4): the PTY-bridge
    // chain threads `agent_kind` as a loose parameter by design (no struct grouping).
    #[allow(
        clippy::too_many_arguments,
        reason = "attach forwards bot, PTY, network, ports and mode to spawn_bridge"
    )]
    pub(crate) fn attach(
        &mut self,
        session_id: Uuid,
        bot: &TelegramBotConfig,
        pty_mgr: Arc<Mutex<PtyManager>>,
        network: OutboundNetwork,
        event_port: Arc<dyn crate::telegram::output::TelegramEvents>,
        runtime: Arc<dyn bridge::TelegramRuntime>,
        reader_mode: bool,
        agent_kind: Option<CodingAgentKind>,
    ) -> Result<BridgeInfo, AppError> {
        // Phase 4 section 5: attaching is **idempotent**. A persisted bot
        // re-attaching and a local auto-attach no longer treat "a bridge
        // already exists" as an error when it is the same bot on the same
        // session; they simply re-register the same demand.
        if let Some(existing) = self.bridges.get(&session_id) {
            if existing.info.bot_id == bot.id {
                return Ok(existing.info.clone());
            }
            return Err(AppError::Telegram(format!(
                "Session {session_id} already has a bridge attached"
            )));
        }

        // Exclusivity: one bot can only be attached to one session
        if let Some(existing) = self.bot_assignments.get(&bot.id) {
            return Err(AppError::Telegram(format!(
                "Bot '{}' already attached to session {}",
                bot.label, existing
            )));
        }

        if self.draining_bots.contains(&bot.id) {
            return Err(AppError::Telegram(format!(
                "Bot '{}' is currently transferring or detaching; retry shortly",
                bot.label
            )));
        }

        let info = BridgeInfo {
            bot_id: bot.id.clone(),
            bot_label: bot.label.clone(),
            session_id: session_id.to_string(),
            status: BridgeStatus::Active,
            color: bot.color.clone(),
        };

        #[cfg(test)]
        if let Some(probe) = self.on_attach_probe.as_mut() {
            probe(session_id);
        }

        let handle = bridge::spawn_bridge(
            bot.token.clone(),
            bot.chat_id,
            session_id,
            info.clone(),
            pty_mgr,
            network,
            event_port,
            runtime,
            reader_mode,
            agent_kind,
        );
        #[cfg(test)]
        let handle = self.apply_queued_test_bridge_task(session_id, handle);

        // Only register output sender for PTY mode.
        // In reader mode, the watcher reads directly from file — no PTY byte feed needed.
        if !reader_mode {
            if let Ok(mut senders) = self.output_senders.lock() {
                senders.insert(session_id, handle.output_sender.clone());
            }
        }

        self.bot_assignments.insert(bot.id.clone(), session_id);
        self.bridges.insert(session_id, handle);

        Ok(info)
    }

    pub fn detach(&mut self, session_id: Uuid) -> Result<BridgeShutdown, AppError> {
        let handle = self.bridges.remove(&session_id).ok_or_else(|| {
            AppError::Telegram(format!("No bridge attached to session {session_id}"))
        })?;

        handle.cancel.cancel();

        if let Ok(mut senders) = self.output_senders.lock() {
            senders.remove(&session_id);
        }

        self.bot_assignments.retain(|_, sid| *sid != session_id);
        #[cfg(test)]
        {
            *self.detach_counts.entry(session_id).or_default() += 1;
        }

        Ok(BridgeShutdown {
            session_id,
            tasks: handle.tasks,
        })
    }

    pub fn list_bridges(&self) -> Vec<BridgeInfo> {
        self.bridges.values().map(|h| h.info.clone()).collect()
    }

    pub fn get_bridge(&self, session_id: Uuid) -> Option<BridgeInfo> {
        self.bridges.get(&session_id).map(|h| h.info.clone())
    }

    pub fn has_bridge(&self, session_id: Uuid) -> bool {
        self.bridges.contains_key(&session_id)
    }

    pub fn session_for_bot(&self, bot_id: &str) -> Option<Uuid> {
        self.bot_assignments.get(bot_id).copied()
    }

    pub fn is_bot_draining(&self, bot_id: &str) -> bool {
        self.draining_bots.contains(bot_id)
    }

    pub fn is_bot_busy(&self, bot_id: &str) -> bool {
        self.bot_assignments.contains_key(bot_id) || self.draining_bots.contains(bot_id)
    }

    pub fn detach_and_reserve_bot(
        &mut self,
        session_id: Uuid,
        expected_bot_id: &str,
    ) -> Result<BridgeShutdown, AppError> {
        if !self
            .bridges
            .get(&session_id)
            .is_some_and(|handle| handle.info.bot_id == expected_bot_id)
        {
            return Err(AppError::Telegram(format!(
                "Session {session_id} does not have bot '{expected_bot_id}' attached"
            )));
        }
        let shutdown = self.detach(session_id)?;
        self.draining_bots.insert(expected_bot_id.to_string());
        Ok(shutdown)
    }

    pub fn reserve_draining_bot(&mut self, bot_id: &str) {
        self.draining_bots.insert(bot_id.to_string());
    }

    pub fn release_draining_bot(&mut self, bot_id: &str) {
        self.draining_bots.remove(bot_id);
    }

    #[cfg(test)]
    fn apply_queued_test_bridge_task(
        &mut self,
        session_id: Uuid,
        mut handle: BridgeHandle,
    ) -> BridgeHandle {
        if let Some(factory) = self.queued_test_bridge_tasks.remove(&session_id) {
            for task in handle.tasks.drain(..) {
                task.abort();
            }
            handle.tasks = vec![factory(handle.cancel.clone())];
        }
        handle
    }

    #[cfg(test)]
    pub(crate) fn test_bridge_cancel_token(&self, session_id: Uuid) -> Option<CancellationToken> {
        self.bridges.get(&session_id).map(|h| h.cancel.clone())
    }

    #[cfg(test)]
    pub(crate) fn test_bridge_tasks(&self, session_id: Uuid) -> Vec<tokio::task::AbortHandle> {
        let tasks = self.bridges.get(&session_id).map(|h| h.tasks.iter());
        tasks
            .into_iter()
            .flatten()
            .map(JoinHandle::abort_handle)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn queue_test_bridge_task_on_attach(
        &mut self,
        session_id: Uuid,
        factory: impl FnOnce(CancellationToken) -> JoinHandle<()> + Send + 'static,
    ) {
        self.queued_test_bridge_tasks
            .insert(session_id, Box::new(factory));
    }

    #[cfg(test)]
    pub(crate) fn set_test_on_attach_probe(&mut self, f: impl FnMut(Uuid) + Send + 'static) {
        self.on_attach_probe = Some(Box::new(f));
    }

    #[cfg(test)]
    pub(crate) fn insert_test_bridge(&mut self, session_id: Uuid, bot_id: &str) {
        let (output_sender, _output_receiver) = tokio::sync::mpsc::channel(1);
        let info = BridgeInfo {
            bot_id: bot_id.to_string(),
            bot_label: bot_id.to_string(),
            session_id: session_id.to_string(),
            status: BridgeStatus::Active,
            color: "#000000".to_string(),
        };
        self.bot_assignments.insert(bot_id.to_string(), session_id);
        self.bridges.insert(
            session_id,
            BridgeHandle {
                info,
                cancel: tokio_util::sync::CancellationToken::new(),
                output_sender,
                tasks: Vec::new(),
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn insert_test_bridge_task_for_test(
        &mut self,
        session_id: Uuid,
        task: JoinHandle<()>,
    ) {
        self.bridges
            .get_mut(&session_id)
            .expect("insert_test_bridge first")
            .tasks
            .push(task);
    }

    #[cfg(test)]
    pub(crate) fn test_detach_count(&self, session_id: Uuid) -> usize {
        self.detach_counts
            .get(&session_id)
            .copied()
            .unwrap_or_default()
    }

    /// Cancel all active bridges. Called during app shutdown.
    pub fn cancel_all(&mut self) -> Vec<BridgeShutdown> {
        let mut shutdowns = Vec::new();
        for (session_id, handle) in self.bridges.drain() {
            handle.cancel.cancel();
            shutdowns.push(BridgeShutdown {
                session_id,
                tasks: handle.tasks,
            });
        }
        if let Ok(mut senders) = self.output_senders.lock() {
            senders.clear();
        }
        self.bot_assignments.clear();
        self.draining_bots.clear();
        // Phase 4 section 5: shutdown releases **both** demands, so every
        // reader is cancelled and its capture entry dropped.
        for (session_id, entry) in self.readers.drain() {
            entry.cancel.cancel();
            self.captures.close(&session_id.to_string());
            shutdowns.push(BridgeShutdown {
                session_id,
                tasks: entry.tasks,
            });
        }
        if !shutdowns.is_empty() {
            log::info!(
                "[telegram] Cancelled {} active bridges and readers for shutdown",
                shutdowns.len()
            );
        }
        shutdowns
    }
}

#[cfg(test)]
mod tests;
