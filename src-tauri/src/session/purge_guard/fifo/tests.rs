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
    use crate::config::settings::{new_settings_state, AppSettings};
    use crate::phone::mailbox::MailboxPoller;
    let guard = Arc::new(PurgeGuard::default());
    let mut settings = AppSettings::default();
    let s = &mut settings.session_fifo;
    s.message.queue_timeout_seconds = 1;
    s.handoff.queue_timeout_seconds = 2;
    s.close.queue_timeout_seconds = 3;
    s.purge.queue_timeout_seconds = 4;
    let app = tauri::test::mock_builder()
        .manage(guard.clone())
        .manage(new_settings_state(settings))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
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
            .admit(app.handle(), id, action, false)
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
