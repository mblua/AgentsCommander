use super::*;

fn mirrored_screen(fanout: &SessionIoFanout, id: Uuid) -> Vec<u8> {
    let parsers = fanout.screen_parsers.lock().expect("parser state");
    parsers
        .get(&id)
        .expect("registered session")
        .parser
        .screen()
        .contents_formatted()
}

/// The ring stays under its limit, keeps the reserved capacity it was built with, and
/// starts on a line boundary. The capacity assert is the point: `len` is bounded by the
/// trim under every reserve variant, so without it this test passes just as happily with
/// a ring that quietly grew to twice its ceiling.
///
/// The oversized chunk covers the one case where the trim arithmetic gets written as a
/// plain subtraction. That panic would not be local: the caller flips the parser to
/// `Unavailable`, which leaves the console dead for the rest of the process.
///
/// The line length is load bearing and must stay a non divisor of the limit. With lines
/// of 128 bytes against a 65 536 byte ceiling the space trim lands on a line boundary by
/// arithmetic alone, so the front assert passes just as happily with the line-boundary
/// trim deleted: verified by mutation, both variants passed.
#[test]
fn history_ring_is_bounded_and_line_aligned() {
    let fanout = fanout();
    let id = session(&fanout);
    let mut line = [b'-'; 100];
    line[0] = b'>';
    line[99] = b'\n';
    let chunk: Vec<u8> = line.repeat(3);
    for _ in 0..512 {
        feed(&fanout, id, &[&chunk]);
    }
    {
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id).expect("registered session");
        assert!(state.history.len() <= UI_HISTORY_LIMIT_BYTES);
        assert_eq!(state.history.capacity(), UI_HISTORY_LIMIT_BYTES);
        assert_eq!(state.history.front().copied(), Some(b'>'));
    }

    let oversized = vec![b'x'; UI_HISTORY_LIMIT_BYTES + 4_096];
    feed(&fanout, id, &[&oversized]);
    let parsers = fanout.screen_parsers.lock().expect("parser state");
    let state = parsers.get(&id).expect("registered session");
    assert_eq!(state.history.len(), UI_HISTORY_LIMIT_BYTES);
    assert_eq!(state.history.capacity(), UI_HISTORY_LIMIT_BYTES);
    assert_eq!(state.parser_availability, ParserAvailability::Available);
}

/// A ring saturated by a newline-free stream (a coding agent's spinner rewriting one
/// line with `\r`) leaves the ring's front at an arbitrary byte offset, which lands inside an
/// escape sequence most of the time. The seed must never emit that sequence's literal tail;
/// with no `\n` anywhere in the ring there is nothing to realign to, so the attach takes the
/// parser mirror.
#[test]
fn a_newline_free_ring_seeds_the_mirror_instead_of_a_partial_sequence() {
    let fanout = fanout();
    let id = session(&fanout);
    // A realistic spinner frame: truecolor SGR, label, carriage return. No `\n`. 33 bytes, so
    // the steady-state front lands 2 bytes into the SGR, exactly where the incident cut.
    let frame = b"\x1b[38;2;153;153;153m* Drizzling..\r";
    for _ in 0..(UI_HISTORY_LIMIT_BYTES / frame.len() + 64) {
        feed(&fanout, id, &[frame]);
    }
    {
        // The precondition of the defect, asserted rather than assumed.
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id).expect("registered session");
        assert_eq!(state.history.len(), UI_HISTORY_LIMIT_BYTES);
        assert!(!state.history_aligned);
    }

    let expected = mirrored_screen(&fanout, id);
    let data = activation_data(&fanout, id, true);

    assert!(!data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(data, expected);
}

/// The healthy path must stay byte identical: when the capped trim did realign the
/// ring, the seed is the ring verbatim, from its very first byte. Asserting the whole body
/// against the ring is the point. An alignment scan applied unconditionally would silently
/// drop the ring's first line here, and a `starts_with` on the line's prefix would still pass,
/// because every line of such a replay begins with the same SGR bytes.
#[test]
fn a_line_aligned_ring_still_seeds_the_whole_ring() {
    let fanout = fanout();
    let id = session(&fanout);
    // 102 bytes per line, not a divisor of the 65 536 byte ring, so the space trim lands off a
    // line boundary and the realignment has to do real work: 50 bytes drained for space and 52
    // more to realign, on every overflow.
    for index in 0..2_000 {
        feed(
            &fanout,
            id,
            &[format!("\x1b[38;2;153;153;153m>{index:081}\n").as_bytes()],
        );
    }
    let expected = {
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id).expect("registered session");
        assert!(state.history_aligned);
        let (front, back) = state.history.as_slices();
        [front, back].concat()
    };

    let data = activation_data(&fanout, id, true);

    assert!(data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(
        &data[UI_HISTORY_REPLAY_PROLOGUE.len()..],
        expected.as_slice()
    );
}

/// Edge case. A ring whose only `\n` is its last byte does have a line start, but has
/// nothing after it: aligning to it would seed the prologue and zero bytes of content, which
/// blanks the attaching terminal. That case must take the mirror, exactly like a ring with no
/// `\n` at all.
#[test]
fn a_ring_whose_only_newline_is_its_last_byte_seeds_the_mirror() {
    let fanout = fanout();
    let id = session(&fanout);
    let frame = b"\x1b[38;2;153;153;153m* Drizzling..\r";
    for _ in 0..(UI_HISTORY_LIMIT_BYTES / frame.len() + 64) {
        feed(&fanout, id, &[frame]);
    }
    // One frame that ends in the ring's only newline. The capped trim scan still sees no `\n`
    // in the first 4 KiB, so the ring stays flagged unaligned.
    feed(&fanout, id, &[b"\x1b[38;2;153;153;153m* Drizzling..\n"]);
    {
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id).expect("registered session");
        assert!(!state.history_aligned);
        assert_eq!(state.history.back().copied(), Some(b'\n'));
        assert_eq!(
            state.history.iter().filter(|byte| **byte == b'\n').count(),
            1
        );
    }

    let expected = mirrored_screen(&fanout, id);
    let data = activation_data(&fanout, id, true);

    assert!(!data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(data, expected);
}

/// The recovering case, and the only one that exercises `history_from_first_line`'s
/// `Some` arm: an unaligned ring that still holds lines must seed from the byte after its
/// first `\n`, not fall back to the mirror. Asserting the whole body is the point; a stub
/// helper that always returns `None` passes every other test in this file.
#[test]
fn an_unaligned_ring_with_a_later_newline_seeds_from_that_line() {
    let fanout = fanout();
    let id = session(&fanout);
    let frame = b"\x1b[38;2;153;153;153m* Drizzling..\r"; // 33 bytes, no `\n`
    for _ in 0..(UI_HISTORY_LIMIT_BYTES / frame.len() + 64) {
        feed(&fanout, id, &[frame]);
    }
    for index in 0..40 {
        feed(
            &fanout,
            id,
            &[format!("\x1b[38;2;153;153;153mrecovered line {index:03}\n").as_bytes()],
        );
    }
    let expected = {
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id).expect("registered session");
        // The 4 KiB hot scan still sees only spinner at the front, so the flag stays false
        // even though the ring now holds 40 newlines further in.
        assert!(!state.history_aligned);
        let (front, back) = state.history.as_slices();
        let ring = [front, back].concat();
        let newline = ring
            .iter()
            .position(|byte| *byte == b'\n')
            .expect("a newline");
        ring[newline + 1..].to_vec()
    };

    let data = activation_data(&fanout, id, true);

    assert!(data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(
        &data[UI_HISTORY_REPLAY_PROLOGUE.len()..],
        expected.as_slice()
    );
}

/// The helper's four decided branches, pinned without a fixture because which half of
/// the ring holds the first `\n` is a `VecDeque` layout detail no fanout test can choose.
/// Covers 7.2 rows 8, 9 and 10 and the both-halves emptiness check.
#[test]
fn history_from_first_line_decides_every_branch() {
    // A newline in `front`, content behind it: seed from the byte after it, keep all of `back`.
    assert_eq!(
        history_from_first_line(b"ab\ncd", b""),
        Some((&b"cd"[..], &b""[..]))
    );
    // The newline is `front`'s last byte but `back` is not empty: still a normal seed. The
    // emptiness check is on BOTH halves for exactly this row.
    assert_eq!(
        history_from_first_line(b"ab\n", b"cd"),
        Some((&b""[..], &b"cd"[..]))
    );
    // No newline in `front`, one in `back` with content behind it: the whole of `front` is
    // unreplayable and is dropped. Deleting the second scan makes this row dead.
    assert_eq!(
        history_from_first_line(b"ab", b"cd\nef"),
        Some((&b""[..], &b"ef"[..]))
    );
    // The ring's only newline is its last byte: nothing survives it, so the caller must take
    // the mirror rather than seed a prologue and zero bytes.
    assert_eq!(history_from_first_line(b"ab", b"cd\n"), None);
    // No newline anywhere: the reported incident.
    assert_eq!(history_from_first_line(b"ab", b"cd"), None);
}

/// The regression the issue reports: a session that produced output while another one was
/// selected must come back with history, not with a single viewport.
#[test]
fn activation_payload_replays_history_for_background_session() {
    let fanout = fanout();
    let foreground = session(&fanout);
    let background = session(&fanout);
    activation_data(&fanout, foreground, false);

    for index in 0..200 {
        let line = format!("history line {index}\r\n");
        feed(&fanout, background, &[line.as_bytes()]);
    }

    // The first line scrolled out of the 30 row mirror, so it is only reachable through
    // the ring. Without this the payload assert could pass on the viewport alone.
    let mirror = String::from_utf8_lossy(&mirrored_screen(&fanout, background)).into_owned();
    assert!(!mirror.contains("history line 0\r\n"));

    let data = activation_data(&fanout, background, true);
    // Asserting the prologue keeps a silent fallback to `contents_formatted()` from
    // passing this test for the wrong reason.
    assert!(data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let replayed = String::from_utf8_lossy(&data);
    assert!(replayed.contains("history line 0\r\n"));
    assert!(replayed.contains("history line 199"));
}

#[test]
fn activation_payload_falls_back_to_screen_when_history_empty() {
    let fanout = fanout();
    let id = session(&fanout);
    let expected = mirrored_screen(&fanout, id);

    let data = activation_data(&fanout, id, true);
    assert_eq!(data, expected);
    assert!(!data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
}

/// Pins the parameter's contract: `false` is the mirrored viewport, never the ring. The
/// frontend asks for the ring on every attach and applies it after a reset, which is what
/// makes the replay safe there, but the viewport-only read stays addressable.
#[test]
fn activation_payload_ignores_history_when_not_requested() {
    let fanout = fanout();
    let id = session(&fanout);
    for index in 0..200 {
        let line = format!("history line {index}\r\n");
        feed(&fanout, id, &[line.as_bytes()]);
    }
    let expected = mirrored_screen(&fanout, id);

    let data = activation_data(&fanout, id, false);
    assert_eq!(data, expected);
    assert!(!data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
}

type RecordedEmit = (Vec<String>, Vec<u8>, Option<u64>);

fn session_with_emit_probe(
    fanout: &SessionIoFanout,
    assert_unlocked: bool,
) -> (Uuid, Arc<Mutex<Vec<RecordedEmit>>>) {
    let id = Uuid::new_v4();
    let emits = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&emits);
    let parsers = Arc::clone(&fanout.screen_parsers);
    let target = PtyOutputTarget::new(
        move |labels, payload| {
            if assert_unlocked {
                assert!(
                    parsers.try_lock().is_ok(),
                    "emit must run after screen_parsers is unlocked"
                );
            }
            recorded.lock().expect("recorded emits").push((
                labels.to_vec(),
                payload.data,
                payload.sequence,
            ));
            Ok(())
        },
        drop,
    );
    fanout
        .register_session(id, IdleTuning::DEFAULT, 30, 120, target)
        .expect("register probe session");
    (id, emits)
}

fn saturate_spinner_ring(fanout: &SessionIoFanout, id: Uuid) {
    let frame = b"\x1b[38;2;153;153;153m* Drizzling..\r";
    for _ in 0..(UI_HISTORY_LIMIT_BYTES / frame.len() + 64) {
        feed(fanout, id, &[frame]);
    }
}

fn assert_replay_fault_flushes_outside_lock(desync_grid: bool) {
    let fanout = fanout();
    let (id, emits) = session_with_emit_probe(&fanout, true);
    fanout
        .activate_terminal_output(id, WINDOW, true)
        .expect("attach");
    feed(&fanout, id, &[b"before-fault"]);

    // Positive control: pending bytes stay buffered until the fault triggers flush.
    assert_eq!(fanout.pending_output_bytes_for_test(id), Some(12));
    assert!(emits.lock().expect("emits").is_empty());

    let snapshot = if desync_grid {
        // Desync AFTER initial attach so attach does not reconcile the grid first.
        fanout.desync_screen_size_for_test(id, 50, 132);
        fanout.get_replay_snapshot_with_reconcile_panic_for_test(id)
    } else {
        fanout.get_replay_snapshot_with_render_panic_for_test(id)
    };
    assert!(snapshot.is_none());
    {
        let parsers = fanout.screen_parsers.lock().expect("parser state");
        assert_eq!(
            parsers
                .get(&id)
                .expect("registered session")
                .parser_availability,
            ParserAvailability::Unavailable
        );
    }
    assert_eq!(fanout.attached_labels_for_test(id), vec![WINDOW]);

    // Mutation probe: moving flush inside `screen_parsers` fails `try_lock()`,
    // and omitting flush leaves `emits` empty.
    assert_eq!(
        *emits.lock().expect("emits"),
        vec![(vec![WINDOW.to_string()], b"before-fault".to_vec(), Some(1))]
    );

    feed(&fanout, id, &[b"after-fault"]);
    fanout.flush_terminal_output_for_test(id);
    assert_eq!(
        *emits.lock().expect("emits"),
        vec![
            (vec![WINDOW.to_string()], b"before-fault".to_vec(), Some(1)),
            (vec![WINDOW.to_string()], b"after-fault".to_vec(), None),
        ]
    );
}

#[test]
fn get_replay_snapshot_replays_history_without_attaching_while_screen_snapshot_stays_viewport_only()
{
    let fanout = fanout();
    let id = session(&fanout);
    for index in 0..200 {
        let line = format!("history line {index}\r\n");
        feed(&fanout, id, &[line.as_bytes()]);
    }

    // Positive control: `get_screen_snapshot` remains strictly viewport-only.
    let viewport = fanout.get_screen_snapshot(id).expect("viewport snapshot");
    assert!(!viewport.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let viewport_text = String::from_utf8_lossy(&viewport.data);
    assert!(!viewport_text.contains("history line 0\r\n"));

    // Mutation probe: `get_replay_snapshot` replays 64 KiB history without attaching.
    let replay = fanout.get_replay_snapshot(id).expect("replay snapshot");
    assert!(replay.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    let replay_text = String::from_utf8_lossy(&replay.data);
    assert!(replay_text.contains("history line 0\r\n"));
    assert!(replay_text.contains("history line 199"));
    assert_eq!((replay.rows, replay.cols, replay.sequence), (30, 120, 200));
    assert!(fanout.attached_labels_for_test(id).is_empty());
}

#[test]
fn get_replay_snapshot_handles_unaligned_ring_spinner_fallback_and_empty_history() {
    // (a) Unaligned ring with later `\n` replays prologue + bytes after first `\n`.
    let fanout_a = fanout();
    let id_a = session(&fanout_a);
    saturate_spinner_ring(&fanout_a, id_a);
    for index in 0..40 {
        let line = format!("\x1b[38;2;153;153;153mrecovered line {index:03}\n");
        feed(&fanout_a, id_a, &[line.as_bytes()]);
    }
    let expected_a = {
        let parsers = fanout_a.screen_parsers.lock().expect("parser state");
        let state = parsers.get(&id_a).expect("registered session");
        assert!(!state.history_aligned);
        let (front, back) = state.history.as_slices();
        let ring = [front, back].concat();
        let nl = ring.iter().position(|b| *b == b'\n').expect("newline");
        ring[nl + 1..].to_vec()
    };
    let replay_a = fanout_a.get_replay_snapshot(id_a).expect("replay");
    assert!(replay_a.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(
        &replay_a.data[UI_HISTORY_REPLAY_PROLOGUE.len()..],
        expected_a.as_slice()
    );
    assert!(fanout_a.attached_labels_for_test(id_a).is_empty());

    // (b) Newline-free `\r` spinner saturation falls back to mirrored screen.
    let fanout_b = fanout();
    let id_b = session(&fanout_b);
    saturate_spinner_ring(&fanout_b, id_b);
    let expected_b = mirrored_screen(&fanout_b, id_b);
    let replay_b = fanout_b.get_replay_snapshot(id_b).expect("replay");
    assert!(!replay_b.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(replay_b.data, expected_b);

    // (c) Trailing-`\n`-only ring falls back to mirrored screen.
    let fanout_c = fanout();
    let id_c = session(&fanout_c);
    saturate_spinner_ring(&fanout_c, id_c);
    feed(&fanout_c, id_c, &[b"\x1b[38;2;153;153;153m* Drizzling..\n"]);
    let expected_c = mirrored_screen(&fanout_c, id_c);
    let replay_c = fanout_c.get_replay_snapshot(id_c).expect("replay");
    assert!(!replay_c.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(replay_c.data, expected_c);

    // (d) Empty ring falls back to mirrored screen.
    let fanout_d = fanout();
    let id_d = session(&fanout_d);
    let expected_d = mirrored_screen(&fanout_d, id_d);
    let replay_d = fanout_d.get_replay_snapshot(id_d).expect("replay");
    assert!(!replay_d.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert_eq!(replay_d.data, expected_d);
}

#[test]
fn get_replay_snapshot_converges_diverged_grid_and_replays_on_next_read() {
    let fanout = fanout();
    let id = session(&fanout);
    fanout.resize_screen_and_broadcast(id, 80, 24);
    feed(&fanout, id, &[b"after-resize\r\n"]);
    fanout.desync_screen_size_for_test(id, 50, 132);

    assert!(fanout.get_replay_snapshot(id).is_none());
    assert_eq!(fanout.get_pty_size(id), Some((24, 80)));

    let replay = fanout
        .get_replay_snapshot(id)
        .expect("replay after converge");
    assert_eq!((replay.rows, replay.cols), (24, 80));
    assert!(replay.data.starts_with(UI_HISTORY_REPLAY_PROLOGUE));
    assert!(String::from_utf8_lossy(&replay.data).contains("after-resize\r\n"));
    assert!(fanout.attached_labels_for_test(id).is_empty());
}

#[test]
fn get_replay_snapshot_fault_flushes_desktop_attachments_outside_lock_on_both_panic_paths() {
    assert_replay_fault_flushes_outside_lock(true);
    assert_replay_fault_flushes_outside_lock(false);
}

/// B1 TOCTOU race proof: `handle_output` after an out-of-band `Available -> Unavailable`
/// transition never mixes unsequenced bytes with a pending sequenced batch.
#[test]
fn handle_output_after_unavailable_never_mixes_unsequenced_with_pending_sequenced_batch() {
    let fanout = fanout();
    let (id, emits) = session_with_emit_probe(&fanout, false);
    fanout
        .activate_terminal_output(id, WINDOW, true)
        .expect("attach");
    feed(&fanout, id, &[b"before-fault"]);
    assert_eq!(fanout.pending_output_bytes_for_test(id), Some(12));
    assert!(emits.lock().expect("emits").is_empty());

    // Simulate the exact mid-window TOCTOU state before `finalize_snapshot_outcome` flushes.
    {
        let mut parsers = fanout.screen_parsers.lock().expect("parser state");
        parsers
            .get_mut(&id)
            .expect("registered session")
            .parser_availability = ParserAvailability::Unavailable;
    }

    feed(&fanout, id, &[b"after-fault"]);

    // Mutation probe: removing `(pending.sequence.is_some() && sequence.is_none())`
    // in `attachments.rs` leaves `emits` empty and mixes both chunks into one batch.
    assert_eq!(
        *emits.lock().expect("emits"),
        vec![(vec![WINDOW.to_string()], b"before-fault".to_vec(), Some(1))]
    );
    assert_eq!(fanout.pending_output_bytes_for_test(id), Some(11));

    fanout.flush_terminal_output_for_test(id);
    assert_eq!(
        *emits.lock().expect("emits"),
        vec![
            (vec![WINDOW.to_string()], b"before-fault".to_vec(), Some(1)),
            (vec![WINDOW.to_string()], b"after-fault".to_vec(), None),
        ]
    );
}

#[test]
fn get_replay_snapshot_returns_none_for_unknown_unavailable_and_poisoned_parser() {
    let fanout = fanout();
    assert!(fanout.get_replay_snapshot(Uuid::new_v4()).is_none());

    let id = session(&fanout);
    feed(&fanout, id, &[b"hello\r\n"]);
    {
        let mut parsers = fanout.screen_parsers.lock().expect("parser state");
        parsers
            .get_mut(&id)
            .expect("registered session")
            .parser_availability = ParserAvailability::Unavailable;
    }
    assert!(fanout.get_replay_snapshot(id).is_none());

    fanout.poison_screen_parsers_for_test();
    assert!(fanout.get_replay_snapshot(id).is_none());
}
