use super::*;
use crate::session::purge_guard::PurgeGuard;
use std::cell::{Cell, RefCell};
use std::future::ready;
use tokio::sync::Barrier;
use tokio::time::advance;

fn ticket(guard: &PurgeGuard, id: usize, timeout: u32, idle: u32) -> Ticket<usize> {
    guard
        .admit(Uuid::nil(), id, Timing::seconds(timeout, idle), false)
        .unwrap()
}

async fn run(ticket: Ticket<usize>) -> Result<Turn<usize>, Failure> {
    ticket
        .wait_ready(
            || ready(Ok(true)),
            |_| Sample::Idle(Duration::MAX, None),
            pending(),
        )
        .await
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_policies_across_pollers_and_instances() {
    use crate::config::settings::AppSettings;
    use crate::phone::mailbox::MailboxPoller;
    let guard = Arc::new(PurgeGuard::default());
    let mut settings = AppSettings::default();
    let s = &mut settings.session_fifo;
    s.message.queue_timeout_seconds = 1;
    s.handoff.queue_timeout_seconds = 2;
    s.close.queue_timeout_seconds = 3;
    s.purge.queue_timeout_seconds = 4;
    let (_app, host) = crate::pty::inject::fifo_app(guard.clone(), settings);
    let pollers = [
        MailboxPoller::delivery_only_for_tests(),
        MailboxPoller::delivery_only_for_tests(),
    ];
    let id = (Uuid::nil(), chrono::Utc::now(), Uuid::new_v4());
    let actions = [
        Action::Message,
        Action::Handoff,
        Action::Close,
        Action::Purge,
    ];
    let mut tickets = VecDeque::new();
    for (i, action) in actions.into_iter().enumerate() {
        let t = pollers[i % 2]
            .admit(&host, id, action, false)
            .await
            .unwrap();
        assert_eq!(
            t.timing,
            Timing::seconds(i as u32 + 1, if i == 1 { 30 } else { 0 })
        );
        assert_eq!(t.head.borrow().is_some(), i == 0);
        tickets.push_back(t);
    }
    let other = PurgeGuard::default();
    let independent = run(ticket(&other, 0, 0, 0)).await.unwrap();
    let second = guard
        .admit(Uuid::new_v4(), 1, Timing::seconds(0, 0), false)
        .unwrap();
    let parallel = run(second).await.unwrap();
    while let Some(t) = tickets.pop_front() {
        assert!(t.head.borrow().is_some());
        drop(t);
    }
    drop((independent, parallel));
    assert!(guard.fifo.lock().sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_cancel_middle_abort_head_and_keep_promotion() {
    let guard = PurgeGuard::default();
    let first = tokio::spawn(run(ticket(&guard, 1, 0, 30)));
    let middle = ticket(&guard, 2, 0, 0);
    let last = ticket(&guard, 3, 0, 1);
    tokio::task::yield_now().await;
    assert_eq!(middle.cancel(), Failure::Cancelled);
    assert!(last.head.borrow().is_none());
    first.abort();
    assert!(first.await.is_err_and(|e| e.is_cancelled()));
    let promoted = last.head.borrow().unwrap();
    advance(Duration::from_secs(60)).await;
    let turn = run(last).await.unwrap();
    assert_eq!(turn.identity, 3);
    assert_eq!(promoted.elapsed(), Duration::from_secs(61));
    drop(turn);
    assert!(guard.fifo.lock().sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_blocked_read_expires_before_release() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 1, 1);
    let next = ticket(&guard, 2, 0, 0);
    let barrier = Arc::new(Barrier::new(2));
    let entered = barrier.clone();
    let (release, released) = tokio::sync::oneshot::channel();
    let (send, receive) = tokio::sync::oneshot::channel();
    let reader = tokio::spawn(async move {
        released.await.unwrap();
        assert!(send.send(()).is_err());
    });
    let waiting = tokio::spawn(async move {
        let receive = Mutex::new(Some(receive));
        first
            .wait_ready(
                || {
                    let rx = receive.lock().unwrap().take();
                    let entered = entered.clone();
                    async move {
                        if let Some(rx) = rx {
                            entered.wait().await;
                            rx.await.unwrap();
                        }
                        Ok(true)
                    }
                },
                |_| Sample::Busy,
                pending(),
            )
            .await
    });
    barrier.wait().await;
    advance(Duration::from_secs(1)).await;
    assert_eq!(waiting.await.unwrap().err(), Some(Failure::QueueExpired));
    let turn = run(next).await.unwrap();
    release.send(()).unwrap();
    reader.await.unwrap();
    assert_eq!(turn.identity, 2);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_disappearance_and_expiration_during_settlement() {
    let guard = PurgeGuard::default();
    let first = run(ticket(&guard, 1, 1, 0)).await.unwrap();
    let second = tokio::spawn(run(ticket(&guard, 2, 1, 0)));
    let pending_ticket = ticket(&guard, 3, 0, 0);
    let next = ticket(&guard, 4, 0, 0);
    let alive = std::cell::Cell::new(true);
    let result = pending_ticket
        .wait_ready(
            || {
                ready(if alive.replace(false) {
                    Ok(true)
                } else {
                    Err(Failure::Gone)
                })
            },
            |_| unreachable!(),
            pending(),
        )
        .await;
    assert_eq!(result.err(), Some(Failure::Gone));
    assert_eq!(second.await.unwrap().err(), Some(Failure::QueueExpired));
    assert!(next.head.borrow().is_none());
    drop(first);
    assert_eq!(run(next).await.unwrap().identity, 4);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_deadline_wins_at_start_and_against_cancellation() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 1, 0);
    let second = ticket(&guard, 2, 1, 0);
    advance(Duration::from_secs(1)).await;
    assert_eq!(
        first.try_start(&mut |_| panic!()),
        Err(Failure::QueueExpired)
    );
    drop(first);
    let result = second
        .wait_ready(|| ready(Ok(true)), |_| unreachable!(), ready(()))
        .await;
    assert_eq!(result.err(), Some(Failure::QueueExpired));
    let exact = run(ticket(&guard, 3, 1, 1)).await;
    assert_eq!(exact.err(), Some(Failure::QueueExpired));
    assert!(guard.fifo.lock().sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_idle_unknown_activity_and_second_window() {
    let guard = PurgeGuard::default();
    let t = ticket(&guard, 1, 3, 1);
    let start = Instant::now();
    let ages = RefCell::new(
        [
            Some(Duration::MAX),
            None,
            Some(Duration::MAX),
            Some(Duration::from_millis(100)),
        ]
        .into_iter(),
    );
    let turn = t
        .wait_ready(
            || ready(Ok(true)),
            |_| match ages.borrow_mut().next().unwrap_or(Some(Duration::MAX)) {
                Some(age) => Sample::Idle(age, None),
                None => Sample::Busy,
            },
            pending(),
        )
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_millis(2400));
    turn.fresh_idle(|| ready(Ok(true)), |_| Sample::Idle(Duration::MAX, None))
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_millis(3400));
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_legacy_capture_and_panic_cleanup() {
    let guard = PurgeGuard::default();
    let saved = Timing::seconds(5, 0);
    let admit = |timing| guard.admit(Uuid::nil(), 42, timing, true);
    let turn = run(admit(saved).unwrap()).await.unwrap();
    assert_eq!(
        admit(Timing::seconds(0, 2)).err(),
        Some(Failure::LegacyReserved(saved))
    );
    let worker = tokio::spawn(async move {
        let _turn = turn;
        panic!("worker failed during settlement");
    });
    assert!(worker.await.is_err_and(|e| e.is_panic()));
    let t = admit(saved).unwrap();
    let failed = t
        .start(
            || ready(Ok(true)),
            |_| unreachable!(),
            || ready(Ok(41)),
            |identity, current| {
                if identity == current {
                    Ok(true)
                } else {
                    Err(Failure::Gone)
                }
            },
            pending(),
        )
        .await;
    assert_eq!(failed.err(), Some(Failure::Gone));
    assert!(guard.fifo.lock().sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_retry_preserves_slot_and_expiry_interrupts_permit() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 1, 0);
    let next = ticket(&guard, 2, 0, 0);
    let mut attempts = 0;
    let result = first
        .start(
            || ready(Ok(true)),
            |_| unreachable!(),
            || {
                attempts += 1;
                let attempt = attempts;
                async move {
                    if attempt == 2 {
                        pending::<()>().await;
                    }
                    Ok(())
                }
            },
            |id, _| {
                assert_eq!(*id, 1);
                assert!(next.head.borrow().is_none());
                Ok(false)
            },
            pending(),
        )
        .await;
    assert_eq!(attempts, 2);
    assert_eq!(result.err(), Some(Failure::QueueExpired));
    assert_eq!(run(next).await.unwrap().identity, 2);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_one_probe_while_blocked_and_cancel_interrupts_it() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 0, 0);
    let middle = ticket(&guard, 2, 0, 0);
    let last = ticket(&guard, 3, 0, 0);
    let probes = Cell::new(0);
    let result = middle
        .start(
            || {
                probes.set(probes.get() + 1);
                pending()
            },
            |_| unreachable!(),
            || ready(Ok(())),
            |_, _| Ok(true),
            sleep(Duration::from_secs(3)),
        )
        .await;
    assert_eq!(result.err(), Some(Failure::Cancelled));
    assert_eq!(probes.get(), 1);
    assert!(last.head.borrow().is_none());
    drop(first);
    assert_eq!(run(last).await.unwrap().identity, 3);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_resize_and_activity_during_observe_restart_both_windows() {
    use crate::phone::mailbox::MailboxPoller;
    use crate::pty::idle_detector::IdleDetector;
    use crate::session::profile::IdleTuning;

    let guard = PurgeGuard::default();
    enum Change {
        None,
        Resize,
        Activity,
    }
    for fresh in [false, true] {
        for change in [Change::None, Change::Resize, Change::Activity] {
            let id = Uuid::nil();
            let detector = IdleDetector::new(|_| {}, |_| {});
            let mut tuning = IdleTuning::DEFAULT;
            tuning.idle_threshold = Duration::from_secs(30);
            tuning.resize_grace = tuning.idle_threshold;
            detector.register_session(id, tuning);
            detector.set_pty_input_ready_for_test(id);

            let turn = if fresh {
                Some(run(ticket(&guard, 1, 0, 10)).await.unwrap())
            } else {
                None
            };
            let start = Instant::now();
            let barrier = Barrier::new(2);
            let blocked = Cell::new(false);
            let observe = || async {
                if start.elapsed() == Duration::from_millis(9500) {
                    if !blocked.replace(true) {
                        barrier.wait().await;
                    }
                    sleep_until(start + Duration::from_secs(10)).await;
                }
                Ok(true)
            };
            let observed = Cell::new(None);
            let sample = |mirror| {
                let current = MailboxPoller::sample(&detector, id, mirror);
                if matches!(change, Change::Activity) && start.elapsed() == Duration::from_secs(10)
                {
                    let Sample::Idle(age, _) = current else {
                        panic!("watcher should already be idle again");
                    };
                    assert!(age < start.elapsed());
                    observed.set(Some(age));
                }
                current
            };
            let inject = async {
                barrier.wait().await;
                sleep(Duration::from_millis(300)).await;
                assert_eq!(start.elapsed(), Duration::from_millis(9800));
                if matches!(change, Change::Resize) {
                    detector.record_resize(id);
                    // Advance the detector's independent std clock past grace before the next tick.
                    sleep(TICK).await;
                    let old = std::time::Instant::now() - Duration::from_secs(31);
                    detector.record_resize_at(id, Some(old));
                } else if matches!(change, Change::Activity) {
                    detector.record_activity(id);
                    let later = std::time::Instant::now() + Duration::from_secs(31);
                    detector.fifo_tick_for_test(later);
                    // After the real t=10 sample, let the std clock catch up to paused Tokio.
                    sleep(TICK).await;
                    detector.set_pty_input_ready_for_test(id);
                }
            };
            let wait = async {
                if let Some(turn) = turn {
                    turn.fresh_idle(observe, sample).await.unwrap();
                } else {
                    ticket(&guard, 2, 0, 10)
                        .wait_ready(observe, sample, pending())
                        .await
                        .unwrap();
                }
                start.elapsed()
            };
            let (elapsed, ()) = tokio::join!(wait, inject);
            match change {
                Change::None => assert_eq!(elapsed.as_millis(), 10000),
                Change::Resize => assert_eq!(elapsed.as_millis(), 20500),
                Change::Activity => {
                    let due = Duration::from_secs(20) - observed.get().unwrap();
                    assert!(elapsed >= due && elapsed <= due + Duration::from_millis(1));
                }
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_prepare_rechecks_activity_resize_and_contention() {
    let guard = PurgeGuard::default();
    for expected in [11000, 20200, 21000] {
        let start = Instant::now();
        let attempts = Cell::new(0);
        let sample = |_| {
            let now = start.elapsed();
            if now == Duration::from_millis(10500) {
                return Sample::Contended;
            }
            let age = now.saturating_sub(Duration::from_millis(10200));
            match expected {
                20200 if attempts.get() > 0 => Sample::Idle(age, None),
                21000 if attempts.get() > 0 => Sample::Idle(Duration::MAX, Some(age)),
                _ => Sample::Idle(Duration::MAX, None),
            }
        };
        let result = ticket(&guard, 1, 0, 10)
            .start(
                || ready(Ok(true)),
                sample,
                || async {
                    if attempts.replace(attempts.get() + 1) == 0 {
                        sleep(TICK).await;
                    }
                    Ok(())
                },
                |_, _| Ok(true),
                pending(),
            )
            .await;
        assert!(result.is_ok());
        assert_eq!(attempts.get(), 2);
        assert_eq!(start.elapsed().as_millis(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_fresh_idle_tracks_activity_across_contended_tick() {
    let guard = PurgeGuard::default();
    let turn = run(ticket(&guard, 1, 0, 10)).await.unwrap();
    let start = Instant::now();
    let sample = |_| {
        let now = start.elapsed();
        if now == Duration::from_secs(10) {
            Sample::Contended
        } else if now > Duration::from_secs(10) {
            Sample::Idle(now - Duration::from_millis(9800), None)
        } else {
            Sample::Idle(Duration::MAX, None)
        }
    };
    turn.fresh_idle(|| ready(Ok(true)), sample).await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_millis(19800));
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_false_mirror_during_prepare_invalidates_window() {
    let guard = PurgeGuard::default();
    let start = Instant::now();
    let barrier = Barrier::new(2);
    let attempts = Cell::new(0);
    let negatives = Cell::new(0);
    let probe = || {
        let busy = matches!(start.elapsed().as_millis(), 10500 | 11000);
        if busy {
            negatives.set(negatives.get() + 1);
        }
        ready(Ok(!busy))
    };
    let prepare = || async {
        if attempts.replace(attempts.get() + 1) == 0 {
            barrier.wait().await;
            barrier.wait().await;
        }
        Ok(())
    };
    let release = async {
        barrier.wait().await;
        assert_eq!(start.elapsed().as_secs(), 10);
        sleep(Duration::from_secs(2)).await;
        barrier.wait().await;
    };
    let wait = ticket(&guard, 1, 0, 10).start(
        probe,
        |_| Sample::Idle(Duration::MAX, None),
        prepare,
        |_, _| Ok(true),
        pending(),
    );
    let (result, ()) = tokio::join!(wait, release);
    assert!(result.is_ok());
    assert_eq!(negatives.get(), 2);
    assert_eq!(attempts.get(), 2);
    assert_eq!(start.elapsed(), Duration::from_secs(22));
}

#[tokio::test(start_paused = true)]
async fn session_fifo_turns_zero_fresh_idle_still_checks_identity() {
    let guard = PurgeGuard::default();
    let turn = run(ticket(&guard, 1, 0, 0)).await.unwrap();
    let start = Instant::now();
    let valid = turn
        .fresh_idle(|| ready(Ok(false)), |_| unreachable!())
        .await;
    assert_eq!(valid, Ok(()));
    let gone = turn
        .fresh_idle(|| ready(Err(Failure::Gone)), |_| unreachable!())
        .await;
    assert_eq!(gone, Err(Failure::Gone));
    assert_eq!(start.elapsed(), Duration::ZERO);
}

#[test]
fn session_fifo_turns_poisoned_detector_recovers_after_contention() {
    use crate::phone::mailbox::MailboxPoller;
    use crate::pty::idle_detector::IdleDetector;
    use std::sync::Barrier;

    let id = Uuid::nil();
    let barrier = Arc::new(Barrier::new(2));
    let callback = barrier.clone();
    let detector = IdleDetector::new(
        move |_| {
            callback.wait();
            callback.wait();
            panic!("idle callback failed");
        },
        |_| {},
    );
    detector.record_activity(id);
    let watcher = detector.clone();
    let worker = std::thread::spawn(move || {
        watcher.fifo_tick_for_test(std::time::Instant::now() + Duration::from_secs(31));
    });
    barrier.wait();
    let held = MailboxPoller::sample(&detector, id, true);
    barrier.wait();
    assert!(worker.join().is_err());
    assert!(matches!(held, Sample::Contended));
    assert!(matches!(
        MailboxPoller::sample(&detector, id, true),
        Sample::Idle(_, None)
    ));
}

fn settled(_: bool) -> Sample {
    Sample::Idle(Duration::MAX, None)
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_closed_channel_and_normal_promotion() {
    let (send, mut head) = watch::channel(None);
    drop(send);
    assert_eq!(wait_head(&mut head).await, Err(Failure::Cancelled));

    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 0, 0);
    let second = ticket(&guard, 2, 0, 1);
    let start = Instant::now();
    let promote = async {
        sleep(Duration::from_secs(60)).await;
        drop(first);
    };
    let write = second.write(
        || ready(Ok(true)),
        settled,
        pending(),
        |permit| ready(permit.authorize(|id| Ok(*id == 2), || true)),
    );
    let ((), (turn, _, result)) = tokio::join!(promote, write);
    assert_eq!(result, Ok(Ok(())));
    assert_eq!(turn.unwrap().identity, 2);
    assert_eq!(start.elapsed().as_secs(), 61);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_cancel_rejects_late_callback_without_revoking_successor() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 0, 0);
    let next = ticket(&guard, 2, 0, 0);
    let saved = RefCell::new(None);
    let (_, _, result) = first
        .write(
            || ready(Ok(true)),
            settled,
            sleep(TICK),
            |permit| {
                saved.replace(Some(permit));
                pending()
            },
        )
        .await;
    assert_eq!(result, Err(Failure::Cancelled));
    assert!(next.head.borrow().is_some());
    let turn = run(next).await.unwrap();
    let stale = saved.take().unwrap();
    assert!(stale.authorize(|_| panic!(), || panic!()).is_err());
    assert_eq!(turn.identity, 2);
    assert_eq!(guard.fifo.lock().sessions[&Uuid::nil()].len(), 1);
    drop(turn);
    assert!(guard.fifo.lock().sessions.is_empty());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_one_pending_probe_and_disappearance_behind_head() {
    let guard = PurgeGuard::default();
    let first = ticket(&guard, 1, 0, 0);
    let probes = Cell::new(0);
    let (_, _, result) = ticket(&guard, 2, 0, 0)
        .write(
            || async {
                probes.set(probes.get() + 1);
                sleep(Duration::from_secs(2)).await;
                Err(Failure::Gone)
            },
            |_| panic!(),
            pending(),
            |_| pending(),
        )
        .await;
    assert_eq!(result, Err(Failure::Gone));
    assert_eq!(probes.get(), 1);
    assert_eq!(guard.fifo.lock().sessions[&Uuid::nil()].len(), 1);
    drop(first);
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_expiry_ties_route_error_or_cancel_before_callback() {
    let guard = PurgeGuard::default();
    for cancel in [false, true] {
        let first = guard
            .admit(Uuid::nil(), 1, Timing::seconds(1, 0), true)
            .unwrap();
        let next = ticket(&guard, 2, 0, 0);
        let started = Cell::new(false);
        let deadline = first.deadline.unwrap();
        let (turn, diagnostic, result) = first
            .write(
                || ready(Ok(true)),
                settled,
                async {
                    if cancel {
                        sleep_until(deadline).await;
                    } else {
                        pending::<()>().await;
                    }
                },
                |_| async {
                    started.set(true);
                    sleep_until(deadline).await;
                    Err("route".into())
                },
            )
            .await;
        assert!(started.get());
        assert_eq!(result, Err(Failure::QueueExpired));
        assert!(turn.is_none() && diagnostic.is_none());
        assert!(next.head.borrow().is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_diagnostic_holds_only_live_legacy_without_starting() {
    let guard = PurgeGuard::default();
    for (legacy, live) in [(false, true), (true, false), (true, true)] {
        let first = guard
            .admit(Uuid::nil(), 1, Timing::seconds(1, 0), legacy)
            .unwrap();
        let next = ticket(&guard, 2, 0, 0);
        let initial = Cell::new(true);
        let (turn, diagnostic, result) = first
            .write(
                || {
                    let active = initial.replace(false) || live;
                    ready(active.then_some(true).ok_or(Failure::Gone))
                },
                settled,
                pending(),
                |_| ready(Err("route".into())),
            )
            .await;
        assert_eq!(result, Ok(Err("route".into())));
        assert!(turn.is_none());
        assert_eq!(diagnostic.is_some(), legacy && live);
        advance(Duration::from_secs(2)).await;
        assert_eq!(next.head.borrow().is_none(), legacy && live);
        if diagnostic.is_some() {
            let registry = guard.fifo.lock();
            assert!(registry.sessions[&Uuid::nil()][0].stage == Stage::Diagnostic);
        }
        drop(diagnostic);
        assert!(next.head.borrow().is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_validation_or_lost_cas_retires_without_bytes() {
    let guard = PurgeGuard::default();
    for valid in [false, true] {
        let first = ticket(&guard, 1, 0, 0);
        let next = ticket(&guard, 2, 0, 0);
        let attempted = Cell::new(false);
        let bytes = Cell::new(0);
        let (turn, _, result) = first
            .write(
                || ready(Ok(true)),
                settled,
                pending(),
                |permit| async {
                    permit.authorize(
                        |_| valid.then_some(true).ok_or(Failure::Gone),
                        || attempted.replace(true),
                    )?;
                    bytes.set(1);
                    Ok(())
                },
            )
            .await;
        let failure = if valid {
            Failure::Cancelled
        } else {
            Failure::Gone
        };
        assert_eq!(result, Err(failure));
        assert_eq!(attempted.get(), valid);
        assert_eq!(bytes.get(), 0);
        assert!(turn.is_none() && next.head.borrow().is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_persistent_window_during_writer_wait() {
    let guard = PurgeGuard::default();
    for expected in [1200, 1500, 2200, 2500, 2800] {
        let start = Instant::now();
        let attempts = Cell::new(0);
        let sample = |_| {
            let now = start.elapsed().as_millis();
            let age = Duration::from_millis(300);
            match expected {
                1200 if now == 1000 && attempts.get() == 1 => {
                    Sample::Idle(Duration::from_millis(800), None)
                }
                1500 if now == 1000 && attempts.get() == 1 => Sample::Contended,
                2200 if now == 1500 => Sample::Idle(age, None),
                2500 if now == 1500 => Sample::Idle(Duration::MAX, Some(age)),
                _ => settled(true),
            }
        };
        let (turn, _, result) = ticket(&guard, 1, 4, 1)
            .write(
                || ready(Ok(expected != 2800 || start.elapsed().as_millis() != 1500)),
                sample,
                pending(),
                |permit| async {
                    if attempts.replace(attempts.get() + 1) == 0 && expected > 1500 {
                        sleep(Duration::from_millis(800)).await;
                    }
                    permit.authorize(|_| Ok(true), || true)
                },
            )
            .await;
        assert_eq!(result, Ok(Ok(())));
        assert_eq!(turn.unwrap().identity, 1);
        assert_eq!(attempts.get(), 2);
        assert_eq!(start.elapsed().as_millis(), expected);
    }
}

// Activity at 800 ms moves the one-second threshold to 1800 ms, before the next full tick.
fn contended_before_attempt(start: Instant) -> impl Fn(bool) -> Sample {
    move |_| {
        let elapsed = start.elapsed();
        let activity = Duration::from_millis(800);
        if elapsed == Duration::from_millis(1500) {
            Sample::Contended
        } else if elapsed >= activity {
            Sample::Idle(elapsed - activity, None)
        } else {
            settled(true)
        }
    }
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_contended_threshold_before_start() {
    let guard = PurgeGuard::default();
    let first = guard
        .admit(Uuid::nil(), 1, Timing::seconds(2, 1), true)
        .unwrap();
    let start = Instant::now();
    let (turn, _, result) = first
        .write(
            || ready(Ok(true)),
            contended_before_attempt(start),
            pending(),
            |permit| {
                assert_eq!(start.elapsed().as_millis(), 1800);
                ready(permit.authorize(|_| Ok(true), || true))
            },
        )
        .await;
    assert_eq!((result, start.elapsed().as_millis()), (Ok(Ok(())), 1800));
    assert!(turn.is_some());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_contended_threshold_before_continuation() {
    let guard = PurgeGuard::default();
    let first = guard
        .admit(Uuid::nil(), 1, Timing::seconds(2, 1), true)
        .unwrap();
    let turn = run(first).await.unwrap();
    let start = Instant::now();
    let (turn, _, result) = turn
        .continue_write(
            Some(start + Duration::from_secs(2)),
            || ready(Ok(true)),
            contended_before_attempt(start),
            pending(),
            |permit| {
                assert_eq!(start.elapsed().as_millis(), 1800);
                ready(permit.authorize(|_| Ok(true), || true))
            },
        )
        .await;
    assert_eq!((result, start.elapsed().as_millis()), (Ok(Ok(())), 1800));
    assert!(turn.is_some());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_authorized_enter_and_independent_continuation() {
    let guard = PurgeGuard::default();
    let first = guard
        .admit(Uuid::nil(), 1, Timing::seconds(2, 1), true)
        .unwrap();
    let next = ticket(&guard, 2, 0, 0);
    let writes = Cell::new(0);
    let commit = || {
        writes.set(writes.get() + 1);
        true
    };
    let start = Instant::now();
    let (turn, _, result) = first
        .write(
            || ready(Ok(true)),
            settled,
            sleep(Duration::from_millis(1200)),
            |permit| async {
                permit.authorize(|_| Ok(true), commit)?;
                assert_eq!(start.elapsed().as_secs(), 1);
                sleep(Duration::from_secs(2)).await;
                assert!(next.head.borrow().is_none());
                Ok(())
            },
        )
        .await;
    assert_eq!(result, Ok(Ok(())));
    assert_eq!(writes.get(), 1);
    let limit = start + Duration::from_secs(5);
    let (turn, _, result) = turn
        .unwrap()
        .continue_write(
            Some(limit),
            || ready(Ok(true)),
            settled,
            pending(),
            |permit| async {
                permit.authorize(|_| Ok(true), commit)?;
                assert_eq!(start.elapsed().as_secs(), 4);
                sleep(Duration::from_secs(2)).await;
                Err("Enter".into())
            },
        )
        .await;
    assert_eq!(result, Ok(Err("Enter".into())));
    assert_eq!(start.elapsed().as_secs(), 6);
    let (turn, _, result) = turn
        .unwrap()
        .continue_write(
            None,
            || ready(Ok(true)),
            settled,
            pending(),
            |permit| ready(permit.authorize(|_| Ok(true), commit)),
        )
        .await;
    assert_eq!(result, Err(Failure::Cancelled));
    assert_eq!(writes.get(), 2);
    assert!(next.head.borrow().is_none());
    drop(turn);
    assert!(next.head.borrow().is_some());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_zero_idle_legacy_mirror_and_expired_continuation() {
    let guard = PurgeGuard::default();
    let first = guard
        .admit(Uuid::nil(), 1, Timing::seconds(0, 0), true)
        .unwrap();
    let next = ticket(&guard, 2, 0, 0);
    let start = Instant::now();
    let retry = Cell::new(true);
    let (turn, _, result) = first
        .write(
            || ready(Ok(start.elapsed() >= TICK)),
            |_| panic!(),
            pending(),
            |permit| ready(permit.authorize(|_| Ok(!retry.replace(false)), || true)),
        )
        .await;
    assert_eq!(result, Ok(Ok(())));
    assert_eq!(start.elapsed(), TICK * 2);
    let (turn, _, result) = turn
        .unwrap()
        .continue_write(
            Some(Instant::now() + TICK),
            || ready(Ok(true)),
            settled,
            pending(),
            |_| pending(),
        )
        .await;
    assert_eq!(result, Err(Failure::QueueExpired));
    assert!(turn.as_ref().unwrap().continuation.is_none());
    assert!(next.head.borrow().is_none());
    drop(turn);
    assert!(next.head.borrow().is_some());
}

#[tokio::test(start_paused = true)]
async fn session_fifo_inicio_clock_at_rejection_and_first_terminal_decision() {
    let guard = PurgeGuard::default();
    for tied in [false, true] {
        let mut attempt = Attempt::pending(ticket(&guard, 1, 1, 0));
        let next = ticket(&guard, 2, 0, 0);
        if tied {
            advance(Duration::from_secs(1)).await;
        }
        attempt.stop(None);
        assert!(next.head.borrow().is_some());
        advance(Duration::from_secs(1)).await;
        attempt.stop(Some(Failure::Cancelled));
        assert!(!attempt.authorize(|_| panic!(), &settled, || panic!()));
        let (_, _, result) = attempt.complete(Err("route".into()));
        if tied {
            assert_eq!(result, Err(Failure::QueueExpired));
        } else {
            assert_eq!(result, Ok(Err("route".into())));
        }
        drop(attempt);
        assert_eq!(run(next).await.unwrap().identity, 2);
    }
}
