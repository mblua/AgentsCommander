use super::*;

/// The size a real view fitted is handed down untouched. That is the whole point of
/// the type: the PTY opens at the size the terminal already is, so nothing has to resize it
/// during the child's startup.
#[test]
fn a_real_fitted_size_is_handed_down_as_is() {
    assert_eq!(
        PtyViewport::from_fit(74, 23),
        PtyViewport { cols: 74, rows: 23 }
    );
    // right on the floor, and still a real terminal
    assert_eq!(
        PtyViewport::from_fit(20, 5),
        PtyViewport { cols: 20, rows: 5 }
    );
}

/// The case a zero check misses. xterm clamps a collapsed container to 2x1 rather
/// than reporting a zero, so `2x1` is what a degenerate box actually looks like coming out
/// of `fit()` - well-formed, positive, and not a terminal anybody is looking at.
#[test]
fn a_collapsed_box_does_not_open_the_pty_at_two_by_one() {
    assert_eq!(PtyViewport::from_fit(2, 1), PtyViewport::DEFAULT);
    assert_eq!(PtyViewport::from_fit(19, 40), PtyViewport::DEFAULT);
    assert_eq!(PtyViewport::from_fit(80, 4), PtyViewport::DEFAULT);
    assert_eq!(PtyViewport::from_fit(0, 0), PtyViewport::DEFAULT);
}

/// With the child already gone, only the tree decides, and it can be asked again.
#[test]
fn issue_6153_settled_asks_the_tree_once_the_child_is_gone() {
    let evidence = |tree| KillEvidence {
        child: NativeExit::Observed,
        tree,
    };
    assert_eq!(evidence(None).settled(), Some(Ok(())));
    let gone = evidence(Some(Box::new(|| Ok(true))));
    assert_eq!({ gone }.settled(), Some(Ok(())));
    let unknown = evidence(Some(Box::new(|| Err("exit-job-query"))));
    assert_eq!({ unknown }.settled(), Some(Err("exit-job-query")));

    let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let job = std::sync::Arc::clone(&active);
    let mut busy = KillEvidence {
        child: NativeExit::Reaping(std::thread::spawn(|| Ok(()))),
        tree: Some(Box::new(move || Ok(job.load(Ordering::SeqCst) == 0))),
    };
    while matches!(&busy.child, NativeExit::Reaping(reaper) if !reaper.is_finished()) {
        std::thread::yield_now();
    }
    assert_eq!(busy.settled(), None, "the tree still has a process");
    active.store(0, Ordering::SeqCst);
    assert_eq!(busy.settled(), Some(Ok(())));
}
