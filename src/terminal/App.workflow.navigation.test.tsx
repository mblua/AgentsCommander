// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import TerminalApp from "./App";
import { terminalStore } from "./stores/terminal";
import { __setTransportForTests } from "../shared/ipc";
import { FakeTransport } from "../shared/testing/fake-transport";
import type { Session } from "../shared/types";
import {
  renderWithFakeTransport,
  session,
  waitFor,
} from "../shared/testing/ui-harness";
import {
  ROOT_SESSION,
  SESSION_A,
  SESSION_B,
  TEST_EPOCH,
  TEST_EPOCH_2,
  dormantSelection,
  initialSelection,
  liveSelection,
  noneSelection,
  userLiveSelection,
} from "../shared/testing/session-selection";
import {
  deferred,
  flushPromises,
  installWorkflowHooks,
  setupTerminalTransport,
  tauriWindow,
  TrackingTerminalTransport,
  xterm,
} from "./App.workflow.testkit";

vi.mock("@tauri-apps/api/window", async () => {
  const { tauriWindow } = await import("./App.workflow.testkit");
  return { getCurrentWindow: () => tauriWindow };
});

vi.mock("@xterm/xterm", async () => ({
  Terminal: (await import("./App.workflow.testkit")).FakeTerminal,
}));

vi.mock("@xterm/addon-fit", async () => ({
  FitAddon: (await import("./App.workflow.testkit")).FakeFitAddon,
}));

vi.mock("@xterm/addon-webgl", async () => ({
  WebglAddon: (await import("./App.workflow.testkit")).FakeWebglAddon,
}));

vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

vi.mock("../shared/platform", () => ({
  isTauri: true,
  isBrowser: false,
}));

describe("TerminalApp workflow navigation", () => {
  installWorkflowHooks();

  it("clears every live route and metadata field on authoritative none", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg/architect",
        shell: "pwsh",
        workingDirectory: "C:\\Project",
        workgroupTask: "Ship it",
      }),
    ]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      fake.clearCalls();
      fake.emitFromBackend("session_switched", noneSelection(2));
      await waitFor(() =>
        expect(rendered.root.querySelector("[data-ac-testid='terminal.empty']")?.textContent)
          .toContain("No active session"),
      );
      expect(fake.callsFor("list_sessions")).toHaveLength(0);
      expect(terminalStore.activeSessionId).toBeNull();
      expect(terminalStore.activeSessionName).toBe("");
      expect(terminalStore.activeShell).toBe("");
      expect(terminalStore.activeWorkingDirectory).toBe("");
      expect(terminalStore.activeWorkgroupTask).toBeNull();
      xterm.instances[0].emitData("x");
      expect(fake.callsFor("pty_write")).toHaveLength(0);
    } finally {
      rendered.cleanup();
    }
  });

  it("renders dormant wake guidance and performs no live PTY operation", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({ id: ROOT_SESSION, status: "active", isRootAgent: true }),
    ]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      fake.clearCalls();
      fake.emitFromBackend("session_switched", dormantSelection(ROOT_SESSION, 2, 17));
      await waitFor(() =>
        expect(rendered.root.textContent).toContain("Session exited. Wake it from the sidebar."),
      );
      xterm.instances[0].emitData("x");
      expect(fake.callsFor("list_sessions")).toHaveLength(0);
      expect(fake.callsFor("pty_write")).toHaveLength(0);
      expect(fake.callsFor("pty_resize")).toHaveLength(0);
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(0);
    } finally {
      rendered.cleanup();
    }
  });

  it("suspends A synchronously while B metadata is pending", async () => {
    const rows = [
      session({ id: SESSION_A, status: "active" }),
      session({ id: SESSION_B, status: "running" }),
    ];
    const fake = new FakeTransport();
    setupTerminalTransport(fake, rows);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      const pending = deferred<Session[]>();
      fake.onInvoke("list_sessions", () => pending.promise);
      fake.clearCalls();
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      expect(terminalStore.activeSessionId).toBeNull();
      xterm.instances[0].emitData("stale");
      expect(fake.callsFor("pty_write")).toHaveLength(0);
      await waitFor(() =>
        expect(rendered.root.querySelector("[data-ac-testid='terminal.pending']")).not.toBeNull(),
      );
      pending.resolve(rows);
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_B));
    } finally {
      rendered.cleanup();
    }
  });

  it("rejects a stale list completion after a newer revision binds", async () => {
    const rows = [
      session({ id: SESSION_A, status: "active" }),
      session({ id: SESSION_B, status: "running" }),
    ];
    const fake = new FakeTransport();
    setupTerminalTransport(fake, rows);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      const stale = deferred<Session[]>();
      fake.onInvoke("list_sessions", () => stale.promise);
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      fake.onInvoke("list_sessions", () => rows);
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 3));
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      stale.resolve(rows);
      await flushPromises();
      expect(terminalStore.activeSessionId).toBe(SESSION_A);
      expect(terminalStore.appliedRevision).toBe(3);
    } finally {
      rendered.cleanup();
    }
  });

  it("makes a missing or exited live row unavailable without retaining A", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.onInvoke("list_sessions", () => [
        session({ id: SESSION_B, status: { exited: 9 } }),
      ]);
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      await waitFor(() => expect(terminalStore.bindingState).toBe("unavailable"));
      expect(terminalStore.activeSessionId).toBeNull();
      expect(rendered.root.textContent).toContain("Session unavailable");
    } finally {
      rendered.cleanup();
    }
  });

  it("safety-suspends a destroyed route without requerying or deriving a fallback", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.clearCalls();
      fake.emitFromBackend("session_destroyed", { id: SESSION_A });
      expect(terminalStore.activeSessionId).toBeNull();
      xterm.instances[0].emitData("stale");
      expect(fake.callsFor("pty_write")).toHaveLength(0);
      expect(fake.callsFor("list_sessions")).toHaveLength(0);
      expect(fake.callsFor("get_active_session")).toHaveLength(0);
      fake.emitFromBackend("session_switched", noneSelection(2));
      await waitFor(() => expect(terminalStore.selectionMode).toBe("none"));
    } finally {
      rendered.cleanup();
    }
  });

  it("clears routing on disconnect and equal-revision hydration rebinds once", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.setConnectionState({ state: "disconnected", generation: 0 });
      expect(terminalStore.activeSessionId).toBeNull();
      fake.setConnectionState({ state: "connected", generation: 1 });
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      const hydrationCalls = fake.callsFor("get_active_session").length;
      const listCalls = fake.callsFor("list_sessions").length;
      fake.emitFromBackend("session_switched", liveSelection(SESSION_A, 1));
      fake.setConnectionState({ state: "connected", generation: 1 });
      await flushPromises();
      expect(fake.callsFor("get_active_session")).toHaveLength(hydrationCalls);
      expect(fake.callsFor("list_sessions")).toHaveLength(listCalls);
    } finally {
      rendered.cleanup();
    }
  });

  it("lets a new process epoch revision 0 replace revision 500 and rejects the retired epoch", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    fake.resolve("get_active_session", liveSelection(SESSION_A, 500, TEST_EPOCH));
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.setConnectionState({ state: "disconnected", generation: 0 });
      fake.resolve("get_active_session", initialSelection(TEST_EPOCH_2));
      fake.setConnectionState({ state: "connected", generation: 1 });
      await waitFor(() => expect(terminalStore.selectionEpoch).toBe(TEST_EPOCH_2));
      expect(terminalStore.appliedRevision).toBe(0);
      expect(terminalStore.activeSessionId).toBeNull();

      fake.emitFromBackend(
        "session_switched",
        liveSelection(SESSION_A, 501, TEST_EPOCH),
      );
      await flushPromises();
      expect(terminalStore.selectionEpoch).toBe(TEST_EPOCH_2);
      expect(terminalStore.appliedRevision).toBe(0);
      expect(terminalStore.activeSessionId).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("rejects an older-generation hydration even when its epoch was never applied", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const oldHydration = deferred<ReturnType<typeof liveSelection>>();
    let hydrationCalls = 0;
    fake.onInvoke("get_active_session", () => {
      hydrationCalls += 1;
      return hydrationCalls === 1
        ? oldHydration.promise
        : initialSelection(TEST_EPOCH_2);
    });
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(fake.callsFor("get_active_session")).toHaveLength(1));
      fake.setConnectionState({ state: "disconnected", generation: 0 });
      fake.setConnectionState({ state: "connected", generation: 1 });
      await waitFor(() => expect(terminalStore.selectionEpoch).toBe(TEST_EPOCH_2));
      oldHydration.resolve(liveSelection(SESSION_A, 500, TEST_EPOCH));
      await flushPromises();
      expect(terminalStore.selectionEpoch).toBe(TEST_EPOCH_2);
      expect(terminalStore.activeSessionId).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("uses one capped busy-retry chain and restores only the current generation", async () => {
    vi.useFakeTimers();
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    let attempts = 0;
    fake.onInvoke("get_active_session", () => {
      attempts += 1;
      if (attempts < 7) throw "selectionCoordinatorBusy";
      return liveSelection(SESSION_A, 1);
    });
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("get_active_session")).toHaveLength(1);
      for (const delay of [50, 100, 250, 500, 1000, 1000]) {
        await vi.advanceTimersByTimeAsync(delay - 1);
        expect(fake.callsFor("get_active_session")).toHaveLength(attempts);
        await vi.advanceTimersByTimeAsync(1);
      }
      expect(fake.callsFor("get_active_session")).toHaveLength(7);
      expect(terminalStore.activeSessionId).toBe(SESSION_A);
    } finally {
      rendered.cleanup();
    }
  });

  it("does not resurrect a busy retry after a newer event cancels in-flight hydration", async () => {
    vi.useFakeTimers();
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const hydration = deferred<ReturnType<typeof liveSelection>>();
    fake.onInvoke("get_active_session", () => hydration.promise);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("get_active_session")).toHaveLength(1);
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 2));
      hydration.reject("selectionCoordinatorBusy");
      await vi.advanceTimersByTimeAsync(5_000);
      expect(fake.callsFor("get_active_session")).toHaveLength(1);
      expect(terminalStore.appliedRevision).toBe(2);
      expect(terminalStore.activeSessionId).toBe(SESSION_A);
    } finally {
      rendered.cleanup();
    }
  });

  it("cancels busy retry timers on disconnect, generation replacement, and unmount", async () => {
    vi.useFakeTimers();
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    fake.reject("get_active_session", "selectionCoordinatorBusy");
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    await vi.advanceTimersByTimeAsync(0);
    expect(fake.callsFor("get_active_session")).toHaveLength(1);

    fake.setConnectionState({ state: "disconnected", generation: 0 });
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fake.callsFor("get_active_session")).toHaveLength(1);

    fake.setConnectionState({ state: "connected", generation: 1 });
    await vi.advanceTimersByTimeAsync(0);
    expect(fake.callsFor("get_active_session")).toHaveLength(2);
    rendered.cleanup();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(fake.callsFor("get_active_session")).toHaveLength(2);
  });

  it("keeps missing and rejected live metadata safely unavailable", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.onInvoke("list_sessions", () => []);
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      await waitFor(() => expect(terminalStore.bindingState).toBe("unavailable"));
      expect(terminalStore.activeSessionId).toBeNull();

      fake.onInvoke("list_sessions", () => { throw "list-failed"; });
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 3));
      await waitFor(() => expect(error).toHaveBeenCalled());
      expect(terminalStore.bindingState).toBe("unavailable");
      expect(terminalStore.activeSessionId).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps a locked detached route exact and ignores central selection events", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(
      () => <TerminalApp embedded lockedSessionId={SESSION_A} detached />,
      fake,
    );
    try {
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      fake.clearCalls();
      fake.emitFromBackend("session_switched", noneSelection(2));
      fake.emitFromBackend("session_switched", dormantSelection(SESSION_B, 3, 4));
      await flushPromises();
      expect(terminalStore.activeSessionId).toBe(SESSION_A);
      expect(fake.callsFor("get_active_session")).toHaveLength(0);
      fake.emitFromBackend("session_destroyed", { id: SESSION_B });
      expect(tauriWindow.destroy).not.toHaveBeenCalled();
      fake.emitFromBackend("session_destroyed", { id: SESSION_A });
      await waitFor(() => expect(tauriWindow.destroy).toHaveBeenCalledOnce());
    } finally {
      rendered.cleanup();
    }
  });

  it("does not auto-select created rows and LastPrompt does not add a selection relist", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, []);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(terminalStore.appliedRevision).toBe(0));
      fake.emitFromBackend("session_created", session({ id: SESSION_A, status: "running" }));
      await flushPromises();
      expect(terminalStore.activeSessionId).toBeNull();

      fake.onInvoke("list_sessions", () => [session({ id: SESSION_A, status: "running" })]);
      fake.clearCalls();
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 1));
      await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
      expect(fake.callsFor("list_sessions")).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("drops a live-list completion after unmount", async () => {
    const fake = new FakeTransport();
    const list = deferred<Session[]>();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    fake.onInvoke("list_sessions", () => list.promise);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    await waitFor(() => expect(terminalStore.bindingState).toBe("pending"));
    rendered.cleanup();
    list.resolve([session({ id: SESSION_A, status: "active" })]);
    await flushPromises();
    expect(terminalStore.activeSessionId).toBeNull();
    expect(terminalStore.bindingState).toBe("pending");
  });

  it("disposes central selection and connection listeners exactly once", async () => {
    const fake = new TrackingTerminalTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    await waitFor(() => expect(terminalStore.activeSessionId).toBe(SESSION_A));
    rendered.cleanup();
    expect(fake.selectionUnlisten).toHaveBeenCalledOnce();
    expect(fake.connectionUnlisten).toHaveBeenCalledOnce();
  });

  it("immediately disposes a selection listener that resolves after terminal unmount", async () => {
    const fake = new TrackingTerminalTransport();
    const gate = deferred<void>();
    fake.selectionRegistrationGate = gate.promise;
    setupTerminalTransport(fake, [session({ id: SESSION_A, status: "active" })]);
    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    rendered.cleanup();
    const restoreLateTransport = __setTransportForTests(fake);
    try {
      gate.resolve(undefined);
      await waitFor(() => expect(fake.selectionUnlisten).toHaveBeenCalledOnce());
      expect(fake.connectionUnlisten).not.toHaveBeenCalled();
      expect(fake.callsFor("get_active_session")).toHaveLength(0);
      expect(terminalStore.activeSessionId).toBeNull();
    } finally {
      restoreLateTransport();
    }
  });
});
