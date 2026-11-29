// @vitest-environment jsdom
//
// The frontend attachment surface. Three properties the restored fix
// seed/reconcile suite does not cover, because F introduces them:
//
//   1. ORDERING. Attach and detach are async invokes whose completion order is
//      not their call order. A `detach(A)` from an earlier transition landing
//      after a later `attach(A)` would leave the window displaying a session
//      it is no longer attached to: a silent freeze indistinguishable from
//      the original bug. The per-window promise chain plus the desired-state check
//      after every await is what prevents it, and it is load-bearing, not
//      belt-and-braces (plan 5.1).
//   2. A REJECTED INVOKE MUST NOT POISON the chain, or one transport failure
//      freezes every later transition for the life of the window.
//   3. RE-ATTACH CONTENT. Every attach re-seeds with a reset, so the output a
//      session produced while this window was detached appears — contiguously,
//      with no gap and no duplicated block (plan 3.4.2).
//
// Plus the per-window write filter with two mounted views, which is as much of
// the two-window criterion as one jsdom process can honestly express: see the
// comment on that test.
import { describe, expect, it, vi } from "vitest";
// Import the helper before TerminalView: it registers the module mocks.
import {
  xterm,
  fitViewport,
  SNAP,
  GONE,
  LIVE,
  deferred,
  flushPromises,
  completeWriteCallbacks,
  simulateParsedHistory,
  passTwoAnimationFrames,
  setupTransport,
  instancesFor,
  attachedSessionIds,
  detachedSessionIds,
  installAttachmentHooks,
} from "../../shared/testing/terminal-view-attachment";
import TerminalView from "./TerminalView";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import {
  executeUiTerminalController,
  rememberSpawnViewport,
} from "../../shared/terminal-viewport";
import { terminalStore } from "../stores/terminal";
import { SESSION_A, SESSION_B } from "../../shared/testing/session-selection";
import type { PtyScreenSnapshot } from "../../shared/types";

describe("TerminalView attachment", () => {
  let debug: ReturnType<typeof vi.spyOn>;

  installAttachmentHooks({
    onSpies: (spies) => {
      debug = spies.debug;
    },
  });

  // A -> B -> A with the detach of A still in flight when the selection comes
  // back. Without the desired-state check after the await, B's transition would
  // resume and attach B — the window would end up attached to a session it is
  // not displaying, and A's stream would stop arriving.
  it("never attaches a superseded target and ends attached to the last selection", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const detachGate = deferred<void>();
    let detachCalls = 0;
    fake.onInvoke("detach_terminal_output", () => {
      detachCalls += 1;
      return detachCalls === 1 ? detachGate.promise : undefined;
    });

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));

      // Switch away: the detach of A is issued and stays in flight.
      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(detachCalls).toBe(1));

      // Switch back before the detach settles, then let it settle.
      terminalStore.setActiveSessionForTests(SESSION_A);
      detachGate.resolve();
      await waitFor(() =>
        expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_A])
      );

      // B was visible for a moment but never attached: its transition was
      // superseded before it could issue one.
      expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_A]);
      expect(detachedSessionIds(fake)).toEqual([SESSION_A]);
    } finally {
      rendered.cleanup();
    }
  });

  // One rejected invoke must cost exactly one transition, not the window.
  it("keeps transitioning after a rejected attach, and owes no detach for it", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    let attachCalls = 0;
    fake.onInvoke("activate_terminal_output", (args) => {
      attachCalls += 1;
      if (attachCalls === 1) {
        throw "sessionUnavailable";
      }
      return {
        sessionId: String(args.sessionId),
        data: SNAP,
        rows: null,
        cols: null,
        sequence: 0,
      };
    });

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));
      await flushPromises();
      expect(instancesFor(SESSION_A)[0].writes).toHaveLength(0);

      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(instancesFor(SESSION_B)[0]?.writes).toHaveLength(1));

      expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B]);
      // Criterion L: a rejected attach left the backend map unchanged, so this
      // window owes no detach for A.
      expect(detachedSessionIds(fake)).toEqual([]);
    } finally {
      rendered.cleanup();
    }
  });

  // Criterion P's frontend half, and the reason it is a SEPARATE assertion from
  // anything about bytes: the backend emits with `emit_to(label, ...)`, but
  // Tauri short-circuits that label filter for a listener registered as
  // `EventTarget::Any` (`tauri-2.10.3/src/event/listener.rs:306-311`), and
  // `Any` is the JS `listen()` default (`@tauri-apps/api/event.js:69-73`). A
  // regression to the default is INVISIBLE downstream — no wrong byte is ever
  // written, because the visibility filter at the single writer drops the
  // foreign session — so the only thing that can catch it is the registration
  // itself. What it costs is the bridge multiplier of plan 7.4: every attached
  // window deserializing every other attached window's flush.
  it("registers the pty_output listener scoped to this window", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(fake.listensFor("pty_output")).toHaveLength(1));

      const [registration] = fake.listensFor("pty_output");
      expect(registration.options?.scopeToCurrentWindow).toBe(true);
      // Spelled out separately: an absent option is the `Any` default, which is
      // exactly the regression this test exists to fail on. The flag becoming
      // a concrete window label is pinned in `transport-tauri.test.ts`.
      expect(registration.options).not.toBeUndefined();
    } finally {
      rendered.cleanup();
    }
  });

  it("executes all visible-terminal operations through public xterm APIs with no PTY effects", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1));
      const terminal = instancesFor(SESSION_A)[0];
      terminal.buffer.active.length = 124;
      terminal.buffer.active.baseY = 100;
      terminal.buffer.active.viewportY = 100;
      terminal.scrollOperations.length = 0;
      const ptyWritesBefore = fake.callsFor("pty_write").length;
      const ptyResizesBefore = fake.callsFor("pty_resize").length;
      const localResizesBefore = terminal.resizes.length;
      const execute = (operation:
        | { kind: "query" | "top" | "bottom" }
        | { kind: "line" | "lines" | "pages"; value: number }) =>
        executeUiTerminalController({
          element: terminal.element!,
          sessionId: SESSION_A,
          operation,
        });

      expect(execute({ kind: "query" })).toMatchObject({
        ok: true,
        target: {
          sessionId: SESSION_A,
          baseY: 100,
          viewportY: 100,
          length: 124,
          cols: 80,
          rows: 24,
          type: "normal",
          atBottom: true,
        },
      });
      expect(execute({ kind: "top" })).toMatchObject({
        ok: true,
        target: { viewportY: 0, atBottom: false },
      });
      expect(execute({ kind: "bottom" })).toMatchObject({
        ok: true,
        target: { viewportY: 100, atBottom: true },
      });
      expect(execute({ kind: "line", value: 9 })).toMatchObject({
        ok: true,
        target: { viewportY: 9, atBottom: false },
      });
      expect(execute({ kind: "lines", value: -4 })).toMatchObject({
        ok: true,
        target: { viewportY: 5, atBottom: false },
      });
      expect(execute({ kind: "pages", value: 1 })).toMatchObject({
        ok: true,
        target: { viewportY: 29, atBottom: false },
      });

      expect(terminal.scrollOperations).toEqual([
        "top",
        "bottom",
        "line:9",
        "lines:-4",
        "pages:1",
      ]);
      expect(fake.callsFor("pty_write")).toHaveLength(ptyWritesBefore);
      expect(fake.callsFor("pty_resize")).toHaveLength(ptyResizesBefore);
      expect(terminal.resizes).toHaveLength(localResizesBefore);
    } finally {
      rendered.cleanup();
    }
  });

  it("ui-terminal top during the settle window marks scroll intent and prevents bottoming", async () => {
    xterm.autoCompleteWrites = false;
    const fake = new FakeTransport();
    setupTransport(fake);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.writes).toEqual([SNAP]));
      const terminal = instancesFor(SESSION_A)[0];
      await passTwoAnimationFrames();
      simulateParsedHistory(terminal, 124);
      terminal.buffer.active.viewportY = terminal.buffer.active.baseY;

      const result = executeUiTerminalController({
        element: terminal.element!,
        sessionId: SESSION_A,
        operation: { kind: "top" },
      });
      expect(result).toMatchObject({ ok: true, target: { viewportY: 0, atBottom: false } });
      const attemptsBefore = terminal.resizeAttempts.length;
      const fitsBefore = terminal.ordinaryFitCalls;

      completeWriteCallbacks(terminal);
      await waitFor(() =>
        expect(
          debug.mock.calls.some((call: unknown[]) =>
            String(call[0]).startsWith(`[terminal] attach ${SESSION_A} settled:`),
          ),
        ).toBe(true),
      );
      expect(terminal.scrollToBottomCalls).toBe(0);
      expect(terminal.buffer.active.viewportY).toBe(0);
      expect(terminal.ordinaryFitCalls).toBe(fitsBefore + 1);
      expect(terminal.resizeAttempts.slice(attemptsBefore)).toEqual([]);
    } finally {
      rendered.cleanup();
    }
  });

  it("ui-terminal query during the settle window is read-only and does not suppress bottoming", async () => {
    xterm.autoCompleteWrites = false;
    const fake = new FakeTransport();
    setupTransport(fake);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.writes).toEqual([SNAP]));
      const terminal = instancesFor(SESSION_A)[0];
      simulateParsedHistory(terminal, 124);
      terminal.buffer.active.viewportY = 0;
      expect(
        executeUiTerminalController({
          element: terminal.element!,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: true, target: { viewportY: 0, atBottom: false } });

      completeWriteCallbacks(terminal);
      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));
      expect(terminal.buffer.active.viewportY).toBe(terminal.buffer.active.baseY);
    } finally {
      rendered.cleanup();
    }
  });

  it("fails closed for hidden, mismatched, replaced, disconnected, and destroyed terminal entries", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1));
      const terminalA = instancesFor(SESSION_A)[0];
      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(instancesFor(SESSION_B)[0]?.scrollToBottomCalls).toBe(1));
      const terminalB = instancesFor(SESSION_B)[0];
      terminalStore.setActiveSessionForTests(SESSION_A);
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B, SESSION_A]));

      expect(
        executeUiTerminalController({
          element: terminalB.element!,
          sessionId: SESSION_B,
          operation: { kind: "top" },
        }),
      ).toMatchObject({ ok: false, error: "terminal_session_not_visible" });
      expect(terminalB.scrollOperations).not.toContain("top");

      terminalA.element!.setAttribute("data-ac-session-id", SESSION_B);
      expect(
        executeUiTerminalController({
          element: terminalA.element!,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: false, error: "terminal_target_mismatch" });
      terminalA.element!.setAttribute("data-ac-session-id", SESSION_A);

      const replacement = document.createElement("div");
      replacement.setAttribute("data-ac-testid", `terminal.session.${SESSION_A}`);
      replacement.setAttribute("data-ac-session-id", SESSION_A);
      document.body.append(replacement);
      expect(
        executeUiTerminalController({
          element: replacement,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: false, error: "terminal_target_mismatch" });

      const oldElement = terminalA.element!;
      oldElement.remove();
      expect(
        executeUiTerminalController({
          element: oldElement,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: false, error: "terminal_entry_stale" });
      rendered.root.append(oldElement);

      fake.emitFromBackend("session_destroyed", { id: SESSION_A });
      expect(terminalA.disposed).toBe(true);
      expect(
        executeUiTerminalController({
          element: oldElement,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: false, error: "terminal_entry_stale" });
    } finally {
      rendered.cleanup();
    }
  });

  it("unregisters the controller on unmount and a remount owns the replacement", async () => {
    const fakeA = new FakeTransport();
    setupTransport(fakeA);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const first = renderWithFakeTransport(() => <TerminalView />, fakeA);
    await waitFor(() => expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1));
    const oldElement = instancesFor(SESSION_A)[0].element!;
    first.cleanup();
    expect(
      executeUiTerminalController({
        element: oldElement,
        sessionId: SESSION_A,
        operation: { kind: "query" },
      }),
    ).toBeNull();

    resetUiStoresForTests();
    terminalStore.setActiveSessionForTests(SESSION_A);
    const fakeB = new FakeTransport();
    setupTransport(fakeB);
    const second = renderWithFakeTransport(() => <TerminalView />, fakeB);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1));
      const current = instancesFor(SESSION_A)[0];
      first.cleanup();
      expect(
        executeUiTerminalController({
          element: current.element!,
          sessionId: SESSION_A,
          operation: { kind: "query" },
        }),
      ).toMatchObject({ ok: true, target: { sessionId: SESSION_A } });
    } finally {
      second.cleanup();
    }
    expect(
      executeUiTerminalController({
        element: oldElement,
        sessionId: SESSION_A,
        operation: { kind: "query" },
      }),
    ).toBeNull();
  });

  // ORDERING, not outcome: the attach must not reach the backend until this
  // window is listening. Issuing the `listen` first does not order the two —
  // `plugin:event|listen` is an async Tauri command on the async runtime while
  // `activate_terminal_output` is sync on the main thread — so the gate is what
  // holds. A chunk lost in that window is silent and permanent: its sequence is
  // above the seed's, so the watermark never replays it.
  it("does not attach until the pty_output listener has registered", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);

    // Hold the registration open. Nothing is recorded as listening until the
    // gate releases, which is exactly the state the invariant is about.
    const listenGate = deferred<void>();
    const realListen = fake.listen.bind(fake);
    fake.listen = (async (event: string, callback, options) => {
      if (event === "pty_output") {
        await listenGate.promise;
      }
      return realListen(event, callback, options);
    }) as typeof fake.listen;

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      // The terminal is built and visible; only the attach is withheld.
      await waitFor(() => expect(instancesFor(SESSION_A)).toHaveLength(1));
      await flushPromises();
      await flushPromises();
      expect(fake.listensFor("pty_output")).toHaveLength(0);
      expect(attachedSessionIds(fake)).toEqual([]);

      listenGate.resolve();

      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));
      expect(fake.listensFor("pty_output")).toHaveLength(1);

      // The other half of criterion C: a chunk emitted at the first
      // opportunity after the attach still lands. Whether it arrives before or
      // after the seed settles, it ends on screen exactly once — retained and
      // replayed past the seed's sequence in the first case, written straight
      // through in the second.
      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: LIVE,
        sequence: 1,
      });
      await waitFor(() =>
        expect(instancesFor(SESSION_A)[0].screen).toEqual([SNAP, LIVE])
      );
    } finally {
      rendered.cleanup();
    }
  });

  // The gate must fail CLOSED. A window whose listener never registered cannot
  // render the stream, so attaching would only ask the backend to emit into
  // nothing — and it must still not poison the chain for anything else.
  it("leaves the window unattached when the listener registration fails", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const realListen = fake.listen.bind(fake);
    fake.listen = (async (event: string, callback, options) => {
      if (event === "pty_output") {
        throw new Error("listen rejected");
      }
      return realListen(event, callback, options);
    }) as typeof fake.listen;

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)).toHaveLength(1));
      await flushPromises();
      await flushPromises();

      expect(attachedSessionIds(fake)).toEqual([]);
      // Not poisoned, and nothing was attached, so nothing is owed back.
      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(instancesFor(SESSION_B)).toHaveLength(1));
      await flushPromises();
      expect(attachedSessionIds(fake)).toEqual([]);
      expect(detachedSessionIds(fake)).toEqual([]);
    } finally {
      rendered.cleanup();
    }
  });

  // Criterion L, frontend half. An unavailable parser still attaches — refusing
  // would leave the terminal black for the life of the session — and it
  // emits chunks with NO sequence. Such a chunk is written live on arrival, and
  // the attach settling without a snapshot must not write it a second time:
  // there is no reset on that path, so there is nothing to replay.
  it("writes an unsequenced chunk exactly once when the attach returns no snapshot", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const attach = deferred<null>();
    fake.onInvoke("activate_terminal_output", () => attach.promise);

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));
      const terminal = instancesFor(SESSION_A)[0];

      // Unsequenced: the backend's parser is unavailable for this session.
      fake.emitFromBackend("pty_output", { sessionId: SESSION_A, data: LIVE });
      await waitFor(() => expect(terminal.writes).toEqual([LIVE]));
      await passTwoAnimationFrames();
      const attemptsBefore = terminal.resizeAttempts.length;
      const fitsBefore = terminal.ordinaryFitCalls;

      attach.resolve(null);
      await flushPromises();
      await passTwoAnimationFrames();

      expect(terminal.writes).toEqual([LIVE]);
      expect(terminal.resets).toBe(0);
      expect(terminal.resizeAttempts.slice(attemptsBefore)).toEqual([]);
      expect(terminal.ordinaryFitCalls).toBeGreaterThan(fitsBefore);
    } finally {
      rendered.cleanup();
    }
  });

  // Plan 3.4.2: while detached, the backend keeps parsing and keeps filling the
  // history ring but emits nothing. Re-seeding on every attach is what makes
  // that output appear instead of being hidden under a resumed live stream.
  it("shows the output produced while detached, with no gap and no duplicated block", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    let attachesOfA = 0;
    fake.onInvoke("activate_terminal_output", (args) => {
      const sessionId = String(args.sessionId);
      if (sessionId !== SESSION_A) {
        return { sessionId, data: [], rows: null, cols: null, sequence: 0 };
      }
      attachesOfA += 1;
      return attachesOfA === 1
        ? { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 }
        : // The ring now also holds everything A produced while detached.
          { sessionId, data: [...SNAP, ...GONE], rows: null, cols: null, sequence: 5 };
    });

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.writes).toHaveLength(1));
      const terminal = instancesFor(SESSION_A)[0];

      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(detachedSessionIds(fake)).toEqual([SESSION_A]));
      await waitFor(() =>
        expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B])
      );

      terminalStore.setActiveSessionForTests(SESSION_A);
      await waitFor(() => expect(terminal.writes).toHaveLength(2));

      // The visible screen is the re-seed alone: SNAP appears exactly once,
      // and GONE — produced while this window was detached — is there.
      expect(terminal.screen).toEqual([[...SNAP, ...GONE]]);
      expect(terminal.resets).toBe(2); // one per attach: every attach re-seeds
      expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B, SESSION_A]);
    } finally {
      rendered.cleanup();
    }
  });

  // Two mounted views, each with its own registry, its own attachment and its
  // own write filter — the production shape, one TerminalView per window.
  //
  // What this CANNOT express: two DIFFERENT visible sessions. `terminalStore`
  // is a module singleton and every view reads `activeSessionId` from it, so
  // in one jsdom process both views always show the same session; in
  // production each window is a separate WebView with its own module instance.
  // Criterion A's "two windows on two different sessions" therefore lives in
  // the backend attached-set tests. What is real here is criterion B (two
  // views on one session both render the stream, each with its own attachment)
  // and criterion G (no hidden or unknown session ever reaches Terminal.write).
  it("gives each mounted view its own attachment and writes only the visible session", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(
      () => (
        <div>
          <TerminalView />
          <TerminalView />
        </div>
      ),
      fake,
    );
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)).toHaveLength(2));
      await waitFor(() =>
        expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_A])
      );

      // A session neither view has ever shown is written by neither.
      fake.emitFromBackend("pty_output", { sessionId: SESSION_B, data: LIVE, sequence: 1 });
      await flushPromises();
      for (const instance of instancesFor(SESSION_A)) {
        expect(instance.writes).toEqual([SNAP]);
      }

      // The visible session reaches BOTH views (criterion B).
      fake.emitFromBackend("pty_output", { sessionId: SESSION_A, data: LIVE, sequence: 1 });
      await flushPromises();
      for (const instance of instancesFor(SESSION_A)) {
        expect(instance.writes).toEqual([SNAP, LIVE]);
      }

      // Switch both views to B; A stays retained but hidden in both registries.
      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(instancesFor(SESSION_B)).toHaveLength(2));
      await waitFor(() =>
        expect(detachedSessionIds(fake)).toEqual([SESSION_A, SESSION_A])
      );

      // A retained-but-hidden terminal never receives a write (criterion G).
      fake.emitFromBackend("pty_output", { sessionId: SESSION_A, data: GONE, sequence: 2 });
      await flushPromises();
      for (const instance of instancesFor(SESSION_A)) {
        expect(instance.writes).toEqual([SNAP, LIVE]);
      }
      await waitFor(() => {
        for (const instance of instancesFor(SESSION_B)) {
          expect(instance.writes).toEqual([SNAP]);
        }
      });
    } finally {
      rendered.cleanup();
    }
  });

  // A re-attach can settle with NO snapshot (the backend grid reconcile
  // refused the seed) while the PTY sits at the grid the other window drove it
  // to. The attach settle must invalidate the viewport dedup key and re-impose
  // this window's grid: the embedded box did not change across the detach, so
  // without the invalidation `sendPtyResize` compares the refit against the
  // key primed before the detach, finds them equal, and never invokes
  // `pty_resize`, leaving live bytes to garble this xterm indefinitely.
  it("a re-attach that resolves without a snapshot resyncs the viewport before live writes land", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    // The fit dims (80x24, pinned by the FakeTerminal and FitAddon mocks) must
    // differ from the entry's spawnViewport, or the FIRST sync would dedup at
    // creation time and the priming assert below would be vacuous.
    rememberSpawnViewport(SESSION_A, { cols: 100, rows: 30 });
    let attachesOfA = 0;
    fake.onInvoke("activate_terminal_output", (args) => {
      const sessionId = String(args.sessionId);
      if (sessionId !== SESSION_A) {
        return { sessionId, data: [], rows: null, cols: null, sequence: 0 };
      }
      attachesOfA += 1;
      return attachesOfA === 1
        ? { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 }
        : // The #1439 reconcile-miss outcome: no seed, parser still Available,
          // live events still sequenced.
          null;
    });
    const resizesOfA = () =>
      fake
        .callsFor("pty_resize")
        .filter((call) => String(call.args.sessionId) === SESSION_A)
        .map((call) => ({
          cols: Number(call.args.cols),
          rows: Number(call.args.rows),
        }));

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.writes).toHaveLength(1));
      const terminal = instancesFor(SESSION_A)[0];

      // The priming sync, pre-seed imposition, and the
      // {second priming frame, settle} pair each contribute one send in the
      // harness ordering. All carry this window's fitted grid.
      await waitFor(() =>
        expect(resizesOfA()).toEqual([
          { cols: 80, rows: 24 },
          { cols: 80, rows: 24 },
          { cols: 80, rows: 24 },
        ])
      );

      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(detachedSessionIds(fake)).toEqual([SESSION_A]));
      await waitFor(() =>
        expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B])
      );

      // Segment the invoke log: only re-attach calls count from here on.
      const resizesBeforeReattach = resizesOfA().length;

      terminalStore.setActiveSessionForTests(SESSION_A);
      await waitFor(() =>
        expect(attachedSessionIds(fake)).toEqual([SESSION_A, SESSION_B, SESSION_A])
      );

      // The pre-seed imposition and the {second priming frame, seedless
      // resync} pair each re-impose this window's grid. Without the dedup-key
      // invalidation the refit equals the primed key and these sends disappear:
      // the incident geometry returns, and this wait times out.
      await waitFor(() =>
        expect(resizesOfA().slice(resizesBeforeReattach)).toEqual([
          { cols: 80, rows: 24 },
          { cols: 80, rows: 24 },
        ])
      );

      // Ordering: the resync has landed and the live write has not; only now
      // is the live chunk delivered (harness-controlled ordering, plan 9.2).
      expect(terminal.writes).toEqual([SNAP]);
      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: LIVE,
        sequence: 5,
      });
      await waitFor(() => expect(terminal.writes).toEqual([SNAP, LIVE]));

      // The no-snapshot contract held: no reset during the re-attach, and the
      // pre-detach buffer content survived the whole cycle.
      expect(terminal.resets).toBe(1);
      expect(terminal.screen).toEqual([SNAP, LIVE]);
    } finally {
      rendered.cleanup();
    }
  });

  // The attach replay must be ordered: every retained live byte was
  // written on arrival and queued BEFORE the reset+snapshot, so the snapshot
  // write must have parsed completely before the retained replay is written.
  // The snapshot carries sequence 1 (pinned below LIVE's 5: with sequence >= 5
  // the replay watermark would drop LIVE and the pre-fix red assertion would
  // not occur). PRE-FIX RED: screen == [LIVE, SNAP, LIVE] (the straddled,
  // duplicated replay).
  it("waits for the snapshot write to parse before replaying retained live output", async () => {
    xterm.autoCompleteWrites = false;
    const fake = new FakeTransport();
    setupTransport(fake);
    const attachGate = deferred<PtyScreenSnapshot | null>();
    fake.onInvoke("activate_terminal_output", (args) => {
      const sessionId = String(args.sessionId);
      if (sessionId === SESSION_A) {
        return attachGate.promise;
      }
      return { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 };
    });

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));
      const terminal = instancesFor(SESSION_A)[0];

      // Retained live output while the seed is in flight: queued, not applied.
      fake.emitFromBackend("pty_output", { sessionId: SESSION_A, data: LIVE, sequence: 5 });
      expect(terminal.writes).toEqual([LIVE]);
      expect(terminal.screen).toEqual([]);

      attachGate.resolve({
        sessionId: SESSION_A,
        data: SNAP,
        rows: null,
        cols: null,
        sequence: 1,
      });
      await flushPromises();

      // The drain holds: the live byte is still queued, the snapshot is not
      // yet written, nothing is on screen.
      expect(terminal.writes).toEqual([LIVE]);
      expect(terminal.screen).toEqual([]);

      // Complete the live write: the drain releases, the reset runs, and the
      // snapshot write is queued — before its callback completes.
      completeWriteCallbacks(terminal);
      await flushPromises();
      expect(terminal.writes).toEqual([LIVE, SNAP]);

      // Complete the snapshot write: the replay write is queued.
      completeWriteCallbacks(terminal);
      await flushPromises();
      expect(terminal.writes).toEqual([LIVE, SNAP, LIVE]);

      // Complete the replay write: snapshot bytes then live bytes, exactly
      // once.
      completeWriteCallbacks(terminal);
      await flushPromises();
      expect(terminal.screen).toEqual([SNAP, LIVE]);
    } finally {
      rendered.cleanup();
    }
  });

  // After replay and the fitted resize, the attach must bottom the
  // viewport to the current screen exactly once. The attach fetch is held so
  // the selectSession priming sync fires with the PRE-snapshot grid (80x24),
  // exactly as in production where the attach IPC round-trip spans animation
  // frames; the snapshot carries rows 27 / cols 81, so after the dedup
  // key invalidation the settle's own resize is NOT deduplicated. pty_resize
  // is gated so the history simulation provably lands after the reset (the
  // reset zeroes the buffer metrics) and before the bottoming. PRE-FIX RED:
  // no settle at all — scrollToBottomCalls stays 0 and viewportY (0) <
  // baseY (108).
  it("settles the viewport to the current screen exactly once after replay and fit", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const attachGate = deferred<PtyScreenSnapshot | null>();
    const resizeGate = deferred<void>();
    fake.onInvoke("pty_resize", (args) => {
      if (Number(args.cols) === 81 && Number(args.rows) === 27) {
        return resizeGate.promise;
      }
      return undefined;
    });
    fake.onInvoke("activate_terminal_output", (args) => {
      const sessionId = String(args.sessionId);
      if (sessionId === SESSION_A) {
        return attachGate.promise;
      }
      return { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 };
    });
    const resizesOfA = () =>
      fake
        .callsFor("pty_resize")
        .filter((call) => String(call.args.sessionId) === SESSION_A)
        .map((call) => ({
          cols: Number(call.args.cols),
          rows: Number(call.args.rows),
        }));

    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(attachedSessionIds(fake)).toEqual([SESSION_A]));
      const terminal = instancesFor(SESSION_A)[0];

      // The priming sync and the awaited pre-seed imposition carry the
      // pre-snapshot grid. The second sync frame deduplicates against the key
      // re-primed by the pre-seed send.
      await waitFor(() =>
        expect(resizesOfA()).toEqual([
          { cols: 80, rows: 24 },
          { cols: 80, rows: 24 },
        ])
      );
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      expect(resizesOfA()).toEqual([
        { cols: 80, rows: 24 },
        { cols: 80, rows: 24 },
      ]);

      fitViewport.cols = 81;
      fitViewport.rows = 27;
      attachGate.resolve({
        sessionId: SESSION_A,
        data: SNAP,
        rows: 27,
        cols: 81,
        sequence: 0,
      });

      // The settle's pty_resize carries the snapshot grid: proof the replay
      // and the reset ran (the reset zeroes the buffer metrics, so the
      // history simulation must come after it).
      await waitFor(() =>
        expect(resizesOfA()).toContainEqual({ cols: 81, rows: 27 })
      );
      simulateParsedHistory(terminal, 135);

      // No bottoming before the resize outcome.
      expect(terminal.scrollToBottomCalls).toBe(0);

      resizeGate.resolve();
      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));

      expect(terminal.buffer.active.viewportY).toBe(108);
      expect(terminal.buffer.active.baseY).toBe(108);

      // The single settled record carries the full evidence set: viewport
      // metrics, terminal grid, snapshot grid, seed size, buffer type.
      const settled = debug.mock.calls
        .map((call: unknown[]) => String(call[0]))
        .find((line: string) =>
          line.startsWith("[terminal] attach " + SESSION_A + " settled:")
        );
      expect(settled).toContain("viewportY=108");
      expect(settled).toContain("baseY=108");
      expect(settled).toContain("bufferLength=135");
      expect(settled).toContain("cols=81");
      expect(settled).toContain("rows=27");
      expect(settled).toContain("type=normal");
      expect(settled).toContain("snapshotCols=81");
      expect(settled).toContain("snapshotRows=27");
      expect(settled).toContain("seedBytes=4");
      expect(settled).toContain("resize=sent");
    } finally {
      rendered.cleanup();
    }
  });
});
