// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
// Import the helper before TerminalView: it registers the module mocks.
import {
  xterm,
  fitViewport,
  resizeObserverControl,
  SNAP,
  deferred,
  setTerminalContainerWidth,
  pulseResult,
  queryTerminalTarget,
  flushPromises,
  flushFramesUntil,
  RING_64K,
  completeWriteCallbacks,
  simulateParsedHistory,
  ptyResizeTuples,
  setupTransport,
  instancesFor,
  type FakeTerminalInstance,
  installAttachmentHooks,
} from "../../shared/testing/terminal-view-attachment";
import TerminalView from "./TerminalView";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installDeterministicAnimationFrames,
  renderWithFakeTransport,
  waitFor,
} from "../../shared/testing/ui-harness";
import { executeUiTerminalController } from "../../shared/terminal-viewport";
import { terminalStore } from "../stores/terminal";
import { SESSION_A, SESSION_B } from "../../shared/testing/session-selection";
import {
  MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT,
  type MainTerminalLayoutPulseRequest,
  type MainTerminalLayoutPulseSample,
  type PtyScreenSnapshot,
} from "../../shared/types";

describe("TerminalView attachment", () => {
  let warn: ReturnType<typeof vi.spyOn>;
  let debug: ReturnType<typeof vi.spyOn>;

  installAttachmentHooks({
    onSpies: (spies) => {
      warn = spies.warn;
      debug = spies.debug;
    },
  });

  // Replaces the falsified direct xterm round-trip with one real,
  // App-owned split-layout pulse. The observer/settlement cases below use a
  // controllable ResizeObserver and the shared deterministic frame queue.

  it("dispatches one non-empty request and publishes the bounded unhandled trace after settlement", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const capture = (event: Event) => {
      requests.push(
        (event as CustomEvent<MainTerminalLayoutPulseRequest>).detail,
      );
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, capture);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1));
      expect(requests).toHaveLength(1);
      expect(requests[0].accepted).toBe(false);
      expect(queryTerminalTarget(instancesFor(SESSION_A)[0].element!)).toMatchObject({
        layoutPulse: {
          version: 1,
          requestId: requests[0].requestId,
          sessionId: SESSION_A,
          attachGeneration: requests[0].attachGeneration,
          status: "skipped",
          reason: "unhandled",
        },
      });
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, capture);
    }
  });

  it.each([
    ["completed", "completed"],
    ["skipped", "busy"],
    ["cancelled", "stale"],
    ["failed", "request_timeout"],
  ] as const)(
    "resumes ordinary final fit/send after a %s/%s pulse result",
    async (status, reason) => {
      const fake = new FakeTransport();
      setupTransport(fake);
      const requests: MainTerminalLayoutPulseRequest[] = [];
      const respond = (event: Event) => {
        const request = (
          event as CustomEvent<MainTerminalLayoutPulseRequest>
        ).detail;
        request.accepted = true;
        requests.push(request);
        request.complete(pulseResult(request, status, reason));
        request.complete(pulseResult(request, "failed", "exception"));
      };
      window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
      terminalStore.setActiveSessionForTests(SESSION_A);
      const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
      try {
        await waitFor(() =>
          expect(instancesFor(SESSION_A)[0]?.scrollToBottomCalls).toBe(1),
        );
        expect(requests).toHaveLength(1);
        expect(ptyResizeTuples(fake, SESSION_A).length).toBeGreaterThan(0);
        expect(queryTerminalTarget(instancesFor(SESSION_A)[0].element!).layoutPulse).toMatchObject({
          status,
          reason,
          attachGeneration: requests[0].attachGeneration,
        });
      } finally {
        rendered.cleanup();
        window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
      }
    },
  );

  it("preserves user scroll intent while the accepted layout pulse is pending", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(requests).toHaveLength(1));
      const terminal = instancesFor(SESSION_A)[0];
      simulateParsedHistory(terminal, 120);
      expect(
        executeUiTerminalController({
          element: terminal.element!,
          sessionId: SESSION_A,
          operation: { kind: "top" },
        }),
      ).toMatchObject({ ok: true, target: { viewportY: 0, atBottom: false } });

      requests[0].complete(pulseResult(requests[0], "completed", "completed"));
      await waitFor(() =>
        expect(
          debug.mock.calls.some((call: unknown[]) =>
            String(call[0]).startsWith(`[terminal] attach ${SESSION_A} settled:`),
          ),
        ).toBe(true),
      );
      expect(terminal.scrollToBottomCalls).toBe(0);
      expect(terminal.buffer.active.viewportY).toBe(0);
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    }
  });

  it("records delivered epochs immediately and only publishes two-fit same-entry acknowledgements", async () => {
    const frames = installDeterministicAnimationFrames();
    const fake = new FakeTransport();
    setupTransport(fake);
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await flushFramesUntil(frames, () => requests.length === 1);
      const request = requests[0];
      const terminal = instancesFor(SESSION_A)[0];
      setTerminalContainerWidth(terminal.element!, 800);

      expect(request.sample()).toMatchObject({
        hostWidth: 800,
        cols: 80,
        rows: 24,
        observedObserverEpoch: 0,
        completedObserverAck: null,
      });

      resizeObserverControl.latest().deliver();
      expect(request.sample()).toMatchObject({
        observedObserverEpoch: 1,
        completedObserverAck: null,
      });
      expect(await frames.flushFrame()).toBe(true);
      expect(request.sample()?.completedObserverAck).toBeNull();

      setTerminalContainerWidth(terminal.element!, 816);
      fitViewport.cols = 82;
      expect(await frames.flushFrame()).toBe(true);
      expect(request.sample()?.completedObserverAck).toEqual({
        epoch: 1,
        first: { hostWidth: 800, cols: 80, rows: 24 },
        second: { hostWidth: 816, cols: 82, rows: 24 },
      });

      resizeObserverControl.latest().deliver();
      await frames.flush();
      expect(request.sample()?.completedObserverAck).toEqual({
        epoch: 2,
        first: { hostWidth: 816, cols: 82, rows: 24 },
        second: { hostWidth: 816, cols: 82, rows: 24 },
      });

      resizeObserverControl.latest().deliver();
      expect(await frames.flushFrame()).toBe(true);
      setTerminalContainerWidth(terminal.element!, 800);
      fitViewport.cols = 80;
      expect(await frames.flushFrame()).toBe(true);
      expect(request.sample()?.completedObserverAck).toEqual({
        epoch: 3,
        first: { hostWidth: 816, cols: 82, rows: 24 },
        second: { hostWidth: 800, cols: 80, rows: 24 },
      });

      resizeObserverControl.latest().deliver();
      await frames.flush();
      expect(request.sample()?.completedObserverAck).toEqual({
        epoch: 4,
        first: { hostWidth: 800, cols: 80, rows: 24 },
        second: { hostWidth: 800, cols: 80, rows: 24 },
      });
      expect(ptyResizeTuples(fake, SESSION_A)).toEqual(
        expect.arrayContaining([
          { cols: 82, rows: 24 },
          { cols: 80, rows: 24 },
        ]),
      );

      const beforeDirectControl = request.sample();
      terminal.resize(80, 24);
      expect(request.sample()).toEqual(beforeDirectControl);

      request.complete(pulseResult(request, "completed", "completed"));
      await flushPromises();
      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      frames.restore();
    }
  });

  it("does not qualify a same-width event-only observer delivery as an expansion acknowledgement", async () => {
    const frames = installDeterministicAnimationFrames();
    const fake = new FakeTransport();
    setupTransport(fake);
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await flushFramesUntil(frames, () => requests.length === 1);
      const request = requests[0];
      const terminal = instancesFor(SESSION_A)[0];
      setTerminalContainerWidth(terminal.element!, 800);
      const boundary = request.sample()!;

      resizeObserverControl.latest().deliver();
      await frames.flush();
      const eventOnly = request.sample()!;
      expect(eventOnly.completedObserverAck).toEqual({
        epoch: 1,
        first: { hostWidth: 800, cols: 80, rows: 24 },
        second: { hostWidth: 800, cols: 80, rows: 24 },
      });
      expect(eventOnly.observedObserverEpoch).toBeGreaterThan(
        boundary.observedObserverEpoch,
      );
      expect(eventOnly.hostWidth).not.toBeGreaterThan(boundary.hostWidth);
      expect(eventOnly.cols).not.toBeGreaterThan(boundary.cols);

      request.complete(pulseResult(request, "cancelled", "stale"));
      await flushPromises();
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      frames.restore();
    }
  });

  it.each([
    [
      "non-finite host width",
      (terminal: FakeTerminalInstance) => setTerminalContainerWidth(terminal.element!, Number.NaN),
      (sample: MainTerminalLayoutPulseSample) => Number.isNaN(sample.hostWidth),
    ],
    [
      "negative host width",
      (terminal: FakeTerminalInstance) => setTerminalContainerWidth(terminal.element!, -1),
      (sample: MainTerminalLayoutPulseSample) => sample.hostWidth === -1,
    ],
    [
      "unsafe column count",
      (terminal: FakeTerminalInstance) => {
        terminal.cols = Number.MAX_SAFE_INTEGER + 1;
      },
      (sample: MainTerminalLayoutPulseSample) =>
        sample.cols === Number.MAX_SAFE_INTEGER + 1,
    ],
    [
      "negative row count",
      (terminal: FakeTerminalInstance) => {
        terminal.rows = -1;
      },
      (sample: MainTerminalLayoutPulseSample) => sample.rows === -1,
    ],
  ] as const)(
    "keeps a current live %s sample non-null for App numeric validation",
    async (_label, corrupt, matchesCorruption) => {
      const frames = installDeterministicAnimationFrames();
      const fake = new FakeTransport();
      setupTransport(fake);
      const requests: MainTerminalLayoutPulseRequest[] = [];
      const hold = (event: Event) => {
        const request = (
          event as CustomEvent<MainTerminalLayoutPulseRequest>
        ).detail;
        request.accepted = true;
        requests.push(request);
      };
      window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      terminalStore.setActiveSessionForTests(SESSION_A);
      const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
      try {
        await flushFramesUntil(frames, () => requests.length === 1);
        const request = requests[0];
        const terminal = instancesFor(SESSION_A)[0];
        setTerminalContainerWidth(terminal.element!, 800);
        corrupt(terminal);

        const liveSample = request.sample();
        expect(liveSample).not.toBeNull();
        expect(matchesCorruption(liveSample!)).toBe(true);

        request.complete(pulseResult(request, "failed", "exception"));
        await flushPromises();
      } finally {
        rendered.cleanup();
        window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
        frames.restore();
      }
    },
  );

  it.each([
    "hidden",
    "disconnected",
    "visibility",
    "destroyed",
    "same-session entry replacement",
    "teardown",
  ] as const)(
    "abandons an observer record after %s invalidates the captured entry",
    async (scenario) => {
      const frames = installDeterministicAnimationFrames();
      const fake = new FakeTransport();
      setupTransport(fake);
      const requests: MainTerminalLayoutPulseRequest[] = [];
      const hold = (event: Event) => {
        const request = (
          event as CustomEvent<MainTerminalLayoutPulseRequest>
        ).detail;
        request.accepted = true;
        requests.push(request);
      };
      window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      terminalStore.setActiveSessionForTests(SESSION_A);
      const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
      let cleaned = false;
      try {
        await flushFramesUntil(frames, () => requests.length === 1);
        const request = requests[0];
        const terminal = instancesFor(SESSION_A)[0];
        setTerminalContainerWidth(terminal.element!, 800);
        resizeObserverControl.latest().deliver();
        expect(await frames.flushFrame()).toBe(true);
        expect(request.sample()?.completedObserverAck).toBeNull();

        if (scenario === "hidden") {
          terminal.element!.hidden = true;
        } else if (scenario === "disconnected") {
          terminal.element!.remove();
        } else if (scenario === "visibility") {
          terminalStore.setActiveSessionForTests(SESSION_B);
        } else if (scenario === "destroyed") {
          fake.emitFromBackend("session_destroyed", { id: SESSION_A });
        } else if (scenario === "same-session entry replacement") {
          fake.emitFromBackend("session_destroyed", { id: SESSION_A });
          terminalStore.setActiveSessionForTests(SESSION_B);
          await flushFramesUntil(frames, () =>
            requests.some((candidate) => candidate.sessionId === SESSION_B),
          );
          terminalStore.setActiveSessionForTests(SESSION_A);
          await flushFramesUntil(
            frames,
            () =>
              requests.filter((candidate) => candidate.sessionId === SESSION_A).length === 2,
          );
          const replacement = instancesFor(SESSION_A)[0];
          expect(replacement).not.toBe(terminal);
          const replacementRequest = requests.filter(
            (candidate) => candidate.sessionId === SESSION_A,
          )[1];
          expect(replacementRequest.sample()).toMatchObject({
            observedObserverEpoch: 0,
            completedObserverAck: null,
          });
        } else {
          rendered.cleanup();
          cleaned = true;
        }

        await frames.flushFrame();
        expect(request.sample()).toBeNull();
      } finally {
        if (!cleaned) rendered.cleanup();
        window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
        frames.restore();
      }
    },
  );

  it("joins the restored observer resize and publishes its trace only after transport success", async () => {
    const frames = installDeterministicAnimationFrames();
    const fake = new FakeTransport();
    setupTransport(fake);
    const restoredResize = deferred<void>();
    let holdRestoredResize = false;
    let heldRestoredResize = false;
    fake.onInvoke("pty_resize", (args) => {
      if (
        holdRestoredResize &&
        !heldRestoredResize &&
        Number(args.cols) === 80 &&
        Number(args.rows) === 24
      ) {
        heldRestoredResize = true;
        return restoredResize.promise;
      }
      return undefined;
    });
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await flushFramesUntil(frames, () => requests.length === 1);
      const request = requests[0];
      const terminal = instancesFor(SESSION_A)[0];
      setTerminalContainerWidth(terminal.element!, 800);
      holdRestoredResize = true;

      setTerminalContainerWidth(terminal.element!, 816);
      fitViewport.cols = 82;
      resizeObserverControl.latest().deliver();
      await frames.flush();

      setTerminalContainerWidth(terminal.element!, 800);
      fitViewport.cols = 80;
      resizeObserverControl.latest().deliver();
      await frames.flush();
      expect(heldRestoredResize).toBe(true);

      const restoredCallsBeforeSettle = ptyResizeTuples(fake, SESSION_A).filter(
        ({ cols, rows }) => cols === 80 && rows === 24,
      ).length;
      request.complete(pulseResult(request, "completed", "completed"));
      await flushPromises();

      expect(terminal.scrollToBottomCalls).toBe(0);
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");
      expect(
        ptyResizeTuples(fake, SESSION_A).filter(
          ({ cols, rows }) => cols === 80 && rows === 24,
        ),
      ).toHaveLength(restoredCallsBeforeSettle);

      restoredResize.resolve();
      await flushPromises();
      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));
      expect(queryTerminalTarget(terminal.element!).layoutPulse).toEqual(
        pulseResult(request, "completed", "completed").trace,
      );
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      frames.restore();
    }
  });

  it.each([
    ["attachment generation advance", "generation"],
    ["same-session entry replacement", "replacement"],
    ["entry disposal", "disposal"],
    ["teardown", "teardown"],
  ] as const)(
    "does not publish late joined-success trace after %s",
    async (_label, scenario) => {
      const frames = installDeterministicAnimationFrames();
      const fake = new FakeTransport();
      setupTransport(fake);
      const restoredResize = deferred<void>();
      let holdRestoredResize = false;
      let heldRestoredResize = false;
      fake.onInvoke("pty_resize", (args) => {
        if (
          holdRestoredResize &&
          !heldRestoredResize &&
          Number(args.cols) === 80 &&
          Number(args.rows) === 24
        ) {
          heldRestoredResize = true;
          return restoredResize.promise;
        }
        return undefined;
      });
      const requests: MainTerminalLayoutPulseRequest[] = [];
      const hold = (event: Event) => {
        const request = (
          event as CustomEvent<MainTerminalLayoutPulseRequest>
        ).detail;
        request.accepted = true;
        requests.push(request);
      };
      window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      terminalStore.setActiveSessionForTests(SESSION_A);
      const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
      let cleaned = false;
      try {
        await flushFramesUntil(frames, () => requests.length === 1);
        const request = requests[0];
        const terminal = instancesFor(SESSION_A)[0];
        const oldElement = terminal.element!;
        setTerminalContainerWidth(oldElement, 800);
        holdRestoredResize = true;

        setTerminalContainerWidth(oldElement, 816);
        fitViewport.cols = 82;
        resizeObserverControl.latest().deliver();
        await frames.flush();
        setTerminalContainerWidth(oldElement, 800);
        fitViewport.cols = 80;
        resizeObserverControl.latest().deliver();
        await frames.flush();
        expect(heldRestoredResize).toBe(true);

        request.complete(pulseResult(request, "completed", "completed"));
        await flushPromises();
        expect(queryTerminalTarget(oldElement)).not.toHaveProperty("layoutPulse");

        if (scenario === "generation") {
          terminalStore.setActiveSessionForTests(SESSION_B);
          await flushFramesUntil(frames, () =>
            requests.some((candidate) => candidate.sessionId === SESSION_B),
          );
          terminalStore.setActiveSessionForTests(SESSION_A);
          await flushFramesUntil(
            frames,
            () =>
              requests.filter((candidate) => candidate.sessionId === SESSION_A).length === 2,
          );
          expect(instancesFor(SESSION_A)[0]).toBe(terminal);
          expect(request.sample()).toBeNull();
          expect(queryTerminalTarget(oldElement)).not.toHaveProperty("layoutPulse");
        } else if (scenario === "replacement") {
          fake.emitFromBackend("session_destroyed", { id: SESSION_A });
          terminalStore.setActiveSessionForTests(SESSION_B);
          await flushFramesUntil(frames, () =>
            requests.some((candidate) => candidate.sessionId === SESSION_B),
          );
          terminalStore.setActiveSessionForTests(SESSION_A);
          await flushFramesUntil(
            frames,
            () =>
              requests.filter((candidate) => candidate.sessionId === SESSION_A).length === 2,
          );
          const replacement = instancesFor(SESSION_A)[0];
          expect(replacement).not.toBe(terminal);
          expect(request.sample()).toBeNull();
          expect(
            executeUiTerminalController({
              element: oldElement,
              sessionId: SESSION_A,
              operation: { kind: "query" },
            }),
          ).toMatchObject({ ok: false, error: "terminal_target_mismatch" });
          expect(queryTerminalTarget(replacement.element!)).not.toHaveProperty("layoutPulse");
        } else if (scenario === "disposal") {
          fake.emitFromBackend("session_destroyed", { id: SESSION_A });
          expect(terminal.disposed).toBe(true);
          expect(request.sample()).toBeNull();
          expect(
            executeUiTerminalController({
              element: oldElement,
              sessionId: SESSION_A,
              operation: { kind: "query" },
            }),
          ).toMatchObject({ ok: false, error: "terminal_entry_stale" });
        } else {
          rendered.cleanup();
          cleaned = true;
          expect(request.sample()).toBeNull();
          expect(
            executeUiTerminalController({
              element: oldElement,
              sessionId: SESSION_A,
              operation: { kind: "query" },
            }),
          ).toBeNull();
        }

        restoredResize.resolve();
        await flushPromises();
        await frames.flush();

        if (scenario === "generation") {
          expect(queryTerminalTarget(oldElement)).not.toHaveProperty("layoutPulse");
        } else if (scenario === "replacement") {
          expect(queryTerminalTarget(instancesFor(SESSION_A)[0].element!)).not.toHaveProperty(
            "layoutPulse",
          );
        } else if (scenario === "disposal") {
          expect(
            executeUiTerminalController({
              element: oldElement,
              sessionId: SESSION_A,
              operation: { kind: "query" },
            }),
          ).toMatchObject({ ok: false, error: "terminal_entry_stale" });
        } else {
          expect(
            executeUiTerminalController({
              element: oldElement,
              sessionId: SESSION_A,
              operation: { kind: "query" },
            }),
          ).toBeNull();
        }
      } finally {
        if (!cleaned) rendered.cleanup();
        window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
        frames.restore();
      }
    },
  );

  it("keeps a joined failure trace-free before, during, and after its ordinary retry", async () => {
    const frames = installDeterministicAnimationFrames();
    const fake = new FakeTransport();
    setupTransport(fake);
    const restoredResize = deferred<void>();
    let holdRestoredResize = false;
    let heldRestoredResize = false;
    fake.onInvoke("pty_resize", (args) => {
      if (
        holdRestoredResize &&
        !heldRestoredResize &&
        Number(args.cols) === 80 &&
        Number(args.rows) === 24
      ) {
        heldRestoredResize = true;
        return restoredResize.promise;
      }
      return undefined;
    });
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await flushFramesUntil(frames, () => requests.length === 1);
      const request = requests[0];
      const terminal = instancesFor(SESSION_A)[0];
      setTerminalContainerWidth(terminal.element!, 800);
      holdRestoredResize = true;

      setTerminalContainerWidth(terminal.element!, 816);
      fitViewport.cols = 82;
      resizeObserverControl.latest().deliver();
      await frames.flush();
      setTerminalContainerWidth(terminal.element!, 800);
      fitViewport.cols = 80;
      resizeObserverControl.latest().deliver();
      await frames.flush();

      request.complete(pulseResult(request, "completed", "completed"));
      await flushPromises();
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");

      const callsBeforeFailure = ptyResizeTuples(fake, SESSION_A).length;
      restoredResize.reject(new Error("restored resize failed"));
      await flushPromises();
      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");

      await waitFor(() =>
        expect(ptyResizeTuples(fake, SESSION_A).length).toBeGreaterThan(callsBeforeFailure),
      );
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
      frames.restore();
    }
  });

  it("bypasses a cached tuple for direct final confirmation and never publishes after failure/retry", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    let failFinalConfirmation = false;
    fake.onInvoke("pty_resize", (args) => {
      if (
        failFinalConfirmation &&
        Number(args.cols) === 80 &&
        Number(args.rows) === 24
      ) {
        failFinalConfirmation = false;
        throw new Error("direct final resize failed");
      }
      return undefined;
    });
    const requests: MainTerminalLayoutPulseRequest[] = [];
    const hold = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      requests.push(request);
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() => expect(requests).toHaveLength(1));
      await flushPromises();
      const terminal = instancesFor(SESSION_A)[0];
      const callsBeforeFinal = ptyResizeTuples(fake, SESSION_A).length;
      failFinalConfirmation = true;
      requests[0].complete(pulseResult(requests[0], "completed", "completed"));

      await waitFor(() => expect(terminal.scrollToBottomCalls).toBe(1));
      expect(ptyResizeTuples(fake, SESSION_A)).toHaveLength(callsBeforeFinal + 1);
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");

      await new Promise((resolve) => setTimeout(resolve, 150));
      expect(ptyResizeTuples(fake, SESSION_A)).toHaveLength(callsBeforeFinal + 1);
      expect(queryTerminalTarget(terminal.element!)).not.toHaveProperty("layoutPulse");
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, hold);
    }
  });

  it.each(["null", "empty", "rejected", "discarded snapshot", "replay failure"] as const)(
    "invalidates the prior generation before a pending seed and keeps %s re-attach trace-free",
    async (outcome) => {
      const fake = new FakeTransport();
      setupTransport(fake);
      const reattach = deferred<PtyScreenSnapshot | null>();
      let aAttachments = 0;
      fake.onInvoke("activate_terminal_output", (args) => {
        const sessionId = String(args.sessionId);
        if (sessionId !== SESSION_A) {
          return { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 };
        }
        aAttachments += 1;
        if (aAttachments === 1) {
          return { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 };
        }
        return reattach.promise;
      });
      const requests: MainTerminalLayoutPulseRequest[] = [];
      const respond = (event: Event) => {
        const request = (
          event as CustomEvent<MainTerminalLayoutPulseRequest>
        ).detail;
        request.accepted = true;
        requests.push(request);
        request.complete(pulseResult(request, "completed", "completed"));
      };
      window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
      terminalStore.setActiveSessionForTests(SESSION_A);
      const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
      try {
        await waitFor(() =>
          expect(queryTerminalTarget(instancesFor(SESSION_A)[0].element!).layoutPulse).toMatchObject({
            attachGeneration: 1,
          }),
        );
        const terminalA = instancesFor(SESSION_A)[0];

        terminalStore.setActiveSessionForTests(SESSION_B);
        await waitFor(() => expect(instancesFor(SESSION_B)[0]?.scrollToBottomCalls).toBe(1));
        terminalStore.setActiveSessionForTests(SESSION_A);
        await waitFor(() => expect(aAttachments).toBe(2));

        // `beginSeed` deleted generation 1 before attachOutput could settle.
        expect(queryTerminalTarget(terminalA.element!)).not.toHaveProperty("layoutPulse");

        if (outcome === "null") {
          reattach.resolve(null);
        } else if (outcome === "empty") {
          reattach.resolve({
            sessionId: SESSION_A,
            data: [],
            rows: 24,
            cols: 80,
            sequence: 1,
          });
        } else if (outcome === "rejected") {
          reattach.reject(new Error("snapshot fetch failed"));
        } else if (outcome === "discarded snapshot") {
          for (let sequence = 1; sequence <= 33; sequence += 1) {
            fake.emitFromBackend("pty_output", {
              sessionId: SESSION_A,
              data: RING_64K,
              sequence,
            });
          }
          reattach.resolve({
            sessionId: SESSION_A,
            data: SNAP,
            rows: 24,
            cols: 80,
            sequence: 0,
          });
        } else {
          terminalA.writeThrows = true;
          reattach.resolve({
            sessionId: SESSION_A,
            data: SNAP,
            rows: 24,
            cols: 80,
            sequence: 1,
          });
        }
        await flushPromises();
        await new Promise((resolve) => setTimeout(resolve, 20));
        expect(queryTerminalTarget(terminalA.element!)).not.toHaveProperty("layoutPulse");
        expect(
          requests.filter((request) => request.sessionId === SESSION_A),
        ).toHaveLength(1);
        if (outcome === "discarded snapshot") {
          expect(
            warn.mock.calls.some((call: unknown[]) =>
              String(call[0]).includes(`snapshot ${SESSION_A} discarded`),
            ),
          ).toBe(true);
        }
        terminalA.writeThrows = false;
      } finally {
        rendered.cleanup();
        window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
      }
    },
  );

  it("omits the new generation trace while snapshot parsing is pending and publishes only after settlement", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const reattach = deferred<PtyScreenSnapshot | null>();
    let aAttachments = 0;
    fake.onInvoke("activate_terminal_output", (args) => {
      const sessionId = String(args.sessionId);
      if (sessionId !== SESSION_A) {
        return { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 };
      }
      aAttachments += 1;
      return aAttachments === 1
        ? { sessionId, data: SNAP, rows: null, cols: null, sequence: 0 }
        : reattach.promise;
    });
    const respond = (event: Event) => {
      const request = (
        event as CustomEvent<MainTerminalLayoutPulseRequest>
      ).detail;
      request.accepted = true;
      request.complete(pulseResult(request, "completed", "completed"));
    };
    window.addEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
    terminalStore.setActiveSessionForTests(SESSION_A);
    const rendered = renderWithFakeTransport(() => <TerminalView />, fake);
    try {
      await waitFor(() =>
        expect(queryTerminalTarget(instancesFor(SESSION_A)[0].element!).layoutPulse).toMatchObject({
          attachGeneration: 1,
        }),
      );
      const terminalA = instancesFor(SESSION_A)[0];
      terminalStore.setActiveSessionForTests(SESSION_B);
      await waitFor(() => expect(instancesFor(SESSION_B)[0]?.scrollToBottomCalls).toBe(1));

      xterm.autoCompleteWrites = false;
      terminalStore.setActiveSessionForTests(SESSION_A);
      await waitFor(() => expect(aAttachments).toBe(2));
      reattach.resolve({
        sessionId: SESSION_A,
        data: SNAP,
        rows: 24,
        cols: 80,
        sequence: 1,
      });
      await waitFor(() => expect(terminalA.pendingWriteCallbacks.length).toBeGreaterThan(0));
      expect(queryTerminalTarget(terminalA.element!)).not.toHaveProperty("layoutPulse");

      completeWriteCallbacks(terminalA);
      xterm.autoCompleteWrites = true;
      await flushPromises();
      await waitFor(() =>
        expect(queryTerminalTarget(terminalA.element!).layoutPulse).toMatchObject({
          attachGeneration: 2,
        }),
      );
    } finally {
      rendered.cleanup();
      window.removeEventListener(MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT, respond);
    }
  });
});
