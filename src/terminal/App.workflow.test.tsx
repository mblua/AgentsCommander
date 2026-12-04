// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import TerminalApp from "./App";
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
  userLiveSelection,
} from "../shared/testing/session-selection";
import {
  deferred,
  fitViewport,
  flushPromises,
  hasPtyResizeCall,
  installWorkflowHooks,
  setupTerminalTransport,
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

describe("TerminalApp workflow", () => {
  installWorkflowHooks();

  it("wires active-session PTY input, prompt capture, and PTY output", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
      }),
    ]);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      const terminal = xterm.instances[0];

      terminal.emitData("hello");
      await waitFor(() =>
        expect(fake.lastCall("pty_write")?.args).toEqual({
          sessionId: SESSION_A,
          data: [104, 101, 108, 108, 111],
        })
      );

      terminal.emitData("\r");
      await waitFor(() =>
        expect(fake.lastCall("set_last_prompt")?.args).toEqual({
          id: SESSION_A,
          text: "hello",
        })
      );

      terminal.emitResize(100, 32);
      expect(fake.lastCall("pty_resize")?.args).toEqual({
        sessionId: SESSION_A,
        cols: 100,
        rows: 32,
      });

      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: [111, 107],
        sequence: 1,
      });

      // The empty attach snapshot seeds nothing; the live chunk is the only
      // write.
      await waitFor(() => expect(terminal.writes).toHaveLength(1));
      expect(Array.from(terminal.writes[0] as Uint8Array)).toEqual([111, 107]);
    } finally {
      rendered.cleanup();
    }
  });

  it("follows session_switched events through backend state", async () => {
    const sessions = [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
      }),
      session({
        id: SESSION_B,
        name: "wg-1-dev-team/dev-webpage-ui",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_dev-webpage-ui",
      }),
    ];
    const fake = new FakeTransport();
    setupTerminalTransport(fake, sessions);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));

      fake.clearCalls();
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));

      await waitFor(() => expect(xterm.instances).toHaveLength(2));
      expect(fake.callsFor("list_sessions").length).toBeGreaterThan(0);

      xterm.instances[1].emitData("z");
      await waitFor(() =>
        expect(fake.lastCall("pty_write")?.args).toEqual({
          sessionId: SESSION_B,
          data: [122],
        })
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("seeds from the attach snapshot once without echoing snapshot resize to PTY", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
      }),
    ]);
    // The attach payload carries the PTY's reported dimensions.
    fake.onInvoke("activate_terminal_output", (args) => ({
      sessionId: String(args.sessionId),
      data: [83, 78, 65, 80],
      rows: 30,
      cols: 120,
      sequence: 0,
    }));

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      await waitFor(() => expect(fake.callsFor("pty_resize").length).toBeGreaterThan(0));
      fake.clearCalls();

      const terminal = xterm.instances[0];
      await waitFor(() => expect(terminal.writes).toHaveLength(1));

      // The snapshot resized xterm to the PTY's size in order to paint it, and
      // that resize is suppressed from reaching the PTY (it already knows).
      expect(terminal.resizes).toContainEqual({ cols: 120, rows: 30 });
      expect(Array.from(terminal.writes[0] as Uint8Array)).toEqual([83, 78, 65, 80]);
      expect(hasPtyResizeCall(fake, SESSION_A, 120, 30)).toBe(false);
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(0);

      // The only post-clear resize comes from the {second priming frame,
      // settle} pair and carries the fitted grid. The pre-seed imposition lands
      // before `fake.clearCalls()`; the 120x30 snapshot grid is never echoed.
      await waitFor(() =>
        expect({ cols: terminal.cols, rows: terminal.rows }).toEqual({
          cols: fitViewport.cols,
          rows: fitViewport.rows,
        })
      );
      expect(fake.callsFor("pty_resize")).toHaveLength(1);
      expect(terminal.writes).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("replays live output after the attach snapshot, in order, exactly once", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_architect",
      }),
    ]);
    // The attach snapshot predates the live chunk (S=0 < 1).
    fake.onInvoke("activate_terminal_output", (args) => ({
      sessionId: String(args.sessionId),
      data: [83, 78, 65, 80],
      rows: 24,
      cols: 80,
      sequence: 0,
    }));

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      const terminal = xterm.instances[0];

      // The attach snapshot renders first (the exact payload, after the seed
      // reset), then the post-snapshot delivery drains in order: nothing
      // duplicated, nothing missing.
      await waitFor(() => expect(terminal.writes).toHaveLength(1));
      const liveOutput = [76, 73, 86, 69];
      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: liveOutput,
        sequence: 1,
      });

      await waitFor(() => expect(terminal.writes).toHaveLength(2));
      expect(Array.from(terminal.screen[0] as Uint8Array)).toEqual([83, 78, 65, 80]);
      expect(Array.from(terminal.screen[1] as Uint8Array)).toEqual(liveOutput);
      // Every attach re-seeds, so the seed reset ran exactly once (plan 3.4.2).
      expect(terminal.resets).toBe(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("drops deliveries already covered by the attach snapshot", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_architect",
      }),
    ]);
    // The snapshot's screen already contains the live chunk (S=1).
    fake.onInvoke("activate_terminal_output", (args) => ({
      sessionId: String(args.sessionId),
      data: [83, 78, 65, 80, 76, 73, 86, 69],
      rows: 24,
      cols: 80,
      sequence: 1,
    }));

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      const terminal = xterm.instances[0];
      await waitFor(() => expect(terminal.writes).toHaveLength(1));

      // A snapshot-represented delivery is dropped by the watermark: it
      // appears exactly ONCE (already inside the snapshot).
      const liveOutput = [76, 73, 86, 69];
      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: liveOutput,
        sequence: 1,
      });
      await flushPromises();
      expect(terminal.writes).toHaveLength(1);

      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: [78, 69, 87],
        sequence: 2,
      });
      await waitFor(() => expect(terminal.writes).toHaveLength(2));
      expect(Array.from(terminal.writes[1] as Uint8Array)).toEqual([78, 69, 87]);
    } finally {
      rendered.cleanup();
    }
  });

  it("drops delayed live output already covered by the attach snapshot", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_architect",
      }),
    ]);
    fake.onInvoke("activate_terminal_output", (args) => ({
      sessionId: String(args.sessionId),
      data: [83, 78, 65, 80, 76, 73, 86, 69],
      rows: 24,
      cols: 80,
      sequence: 1,
    }));

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      const terminal = xterm.instances[0];
      await waitFor(() => expect(terminal.writes).toHaveLength(1));

      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: [76, 73, 86, 69],
        sequence: 1,
      });

      await flushPromises();
      expect(terminal.writes).toHaveLength(1);

      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_A,
        data: [78, 69, 87],
        sequence: 2,
      });

      await waitFor(() => expect(terminal.writes).toHaveLength(2));
      expect(Array.from(terminal.writes[1] as Uint8Array)).toEqual([78, 69, 87]);
    } finally {
      rendered.cleanup();
    }
  });

  it("re-attaches when switching away and back, never consulting the legacy snapshot", async () => {
    const sessions = [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_architect",
      }),
      session({
        id: SESSION_B,
        name: "wg-1-dev-team/dev-webpage-ui",
        workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_dev-webpage-ui",
      }),
    ];
    const fake = new FakeTransport();
    setupTerminalTransport(fake, sessions);
    // The legacy provider would happily answer: the activated path must never
    // ask it anything.
    fake.onInvoke("get_screen_snapshot", (args) => ({
      sessionId: String(args.sessionId),
      data: [99],
      rows: null,
      cols: null,
      sequence: 999,
    }));

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      await waitFor(() => expect(fake.callsFor("get_screen_snapshot")).toHaveLength(0));
      await waitFor(() =>
        expect(fake.callsFor("activate_terminal_output")).toHaveLength(1)
      );

      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      await waitFor(() => expect(xterm.instances).toHaveLength(2));
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(0);
      await waitFor(() =>
        expect(fake.callsFor("activate_terminal_output")).toHaveLength(2)
      );

      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 3));
      await waitFor(() => {
        const sessionOne = rendered.root.querySelector<HTMLElement>(
          '[data-ac-testid="terminal.session.11111111-1111-4111-8111-111111111111"]'
        );
        expect(sessionOne?.hidden).toBe(false);
      });

      // Each selection attaches once and seeds from that attach; the legacy
      // snapshot surface stays untouched. Switching away detached first.
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(0);
      await waitFor(() =>
        expect(fake.callsFor("activate_terminal_output")).toHaveLength(3)
      );
      expect(fake.callsFor("detach_terminal_output")).toHaveLength(2);
    } finally {
      rendered.cleanup();
    }
  });

  it("recovers output dropped during the async session switch list gap via the attach snapshot", async () => {
    const sessionOne = session({
      id: SESSION_A,
      name: "wg-1-dev-team/architect",
      workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_architect",
    });
    const sessionTwo = session({
      id: SESSION_B,
      name: "wg-1-dev-team/dev-webpage-ui",
      workingDirectory: "C:\Project\.ac\wg-1-dev-team\__agent_dev-webpage-ui",
    });
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [sessionOne]);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      fake.clearCalls();

      const listSessions = deferred<Session[]>();
      fake.onInvoke("list_sessions", () => listSessions.promise);

      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_B, 2));
      fake.emitFromBackend("pty_output", {
        sessionId: SESSION_B,
        data: [68, 82, 79, 80],
        sequence: 1,
      });

      // No terminal exists for B yet; the chunk must not recreate one.
      expect(xterm.instances).toHaveLength(1);
      expect(
        xterm.instances[0].writes.some((write) =>
          Array.from(write as Uint8Array).join(",") === "68,82,79,80"
        )
      ).toBe(false);

      // B's attach snapshot restores the dropped window once B binds.
      fake.onInvoke("activate_terminal_output", (args) => {
        const sessionId = String(args.sessionId);
        if (sessionId !== SESSION_B) {
          return { sessionId, data: [], rows: 24, cols: 80, sequence: 0 };
        }
        return {
          sessionId,
          data: [82, 69, 80, 76, 65, 89],
          rows: 24,
          cols: 80,
          sequence: 1,
        };
      });
      listSessions.resolve([sessionOne, sessionTwo]);

      await waitFor(() => expect(xterm.instances).toHaveLength(2));

      const sessionTwoTerminal = xterm.instances[1];
      await waitFor(() => expect(sessionTwoTerminal.writes).toHaveLength(1));
      expect(Array.from(sessionTwoTerminal.writes[0] as Uint8Array)).toEqual([
        82, 69, 80, 76, 65, 89,
      ]);
      // The dropped raw chunk is never replayed on top of the seed: the seed
      // already contains it (its sequence is 1), and it was never retained.
      expect(sessionTwoTerminal.writes).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("forwards automation input to the active PTY", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
      }),
    ]);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));

      const input = rendered.root.querySelector<HTMLTextAreaElement>(
        '[data-ac-testid="terminal.input"]'
      );
      expect(input?.getAttribute("data-ac-state")).toBe("ready");

      input!.value = "status\r";
      input!.dispatchEvent(new InputEvent("input", { bubbles: true }));

      await waitFor(() =>
        expect(fake.lastCall("pty_write")?.args).toEqual({
          sessionId: SESSION_A,
          data: [115, 116, 97, 116, 117, 115, 13],
        })
      );
      await waitFor(() =>
        expect(fake.lastCall("set_last_prompt")?.args).toEqual({
          id: SESSION_A,
          text: "status",
        })
      );
      expect(input!.value).toBe("");
    } finally {
      rendered.cleanup();
    }
  });

  // The TASK panel must be hidden entirely for the Root Agent
  // (Agent's Commander); LAST PROMPT stays for every agent.
  it("hides the TASK panel for the Root Agent but keeps LAST PROMPT", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: ROOT_SESSION,
        name: "Agent's Commander",
        workingDirectory: "C:\\Project\\.ac\\ac-root-agent",
        isRootAgent: true,
      }),
    ]);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      await waitFor(() =>
        expect(rendered.root.querySelector(".workgroup-task-panel")).toBeNull()
      );
      expect(rendered.root.querySelector(".last-prompt-panel")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the TASK panel for a non-root agent", async () => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
        isRootAgent: false,
      }),
    ]);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      await waitFor(() =>
        expect(rendered.root.querySelector(".workgroup-task-panel")).not.toBeNull()
      );
      expect(rendered.root.querySelector(".last-prompt-panel")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("hides TASK on switch to the Root Agent and restores it on switch back", async () => {
    const sessions = [
      session({
        id: SESSION_A,
        name: "wg-1-dev-team/architect",
        workingDirectory: "C:\\Project\\.ac\\wg-1-dev-team\\__agent_architect",
        isRootAgent: false,
      }),
      session({
        id: ROOT_SESSION,
        name: "Agent's Commander",
        workingDirectory: "C:\\Project\\.ac\\ac-root-agent",
        isRootAgent: true,
      }),
    ];
    const fake = new FakeTransport();
    setupTerminalTransport(fake, sessions);

    const rendered = renderWithFakeTransport(() => <TerminalApp embedded />, fake);
    try {
      await waitFor(() => expect(xterm.instances).toHaveLength(1));
      // Non-root is active on load → TASK visible.
      expect(rendered.root.querySelector(".workgroup-task-panel")).not.toBeNull();

      // Switch to the Root Agent → TASK hidden.
      fake.emitFromBackend("session_switched", userLiveSelection(ROOT_SESSION, 2));
      await waitFor(() =>
        expect(rendered.root.querySelector(".workgroup-task-panel")).toBeNull()
      );

      // Switch back to the non-root agent → TASK restored.
      fake.emitFromBackend("session_switched", userLiveSelection(SESSION_A, 3));
      await waitFor(() =>
        expect(rendered.root.querySelector(".workgroup-task-panel")).not.toBeNull()
      );

      // LAST PROMPT is present throughout.
      expect(rendered.root.querySelector(".last-prompt-panel")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

});
