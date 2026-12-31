// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { installWorkflowHooks, setupTerminalTransport, xterm } from "./App.workflow.testkit";
import TerminalApp from "./App";
import { FakeTransport } from "../shared/testing/fake-transport";
import { SESSION_A } from "../shared/testing/session-selection";
import { click, renderWithFakeTransport, session } from "../shared/testing/ui-harness";

const CWD = "C:\\Project\\.ac\\room-1\\__agent_dev";

describe("Show Room in the terminal window", () => {
  installWorkflowHooks();

  it.each([
    ["detached", true, ["focus_main_window", "broadcast_event"]],
    ["main", false, []],
  ])("from the %s window sends only what that window needs", async (_name, detached, sent) => {
    const fake = new FakeTransport();
    setupTerminalTransport(fake, [session({ id: SESSION_A, workingDirectory: CWD })]);
    fake.resolve("focus_main_window", null);
    const { root, cleanup } = renderWithFakeTransport(() => detached
      ? <TerminalApp embedded lockedSessionId={SESSION_A} detached />
      : <TerminalApp embedded />, fake);
    try {
      const button = () => root.querySelector<HTMLButtonElement>(".show-room-button");
      await vi.waitFor(() => {
        expect(button()?.disabled).toBe(false);
        expect(xterm.instances).toHaveLength(1);
      });
      const calls = () => fake.calls.map(({ cmd }) => cmd)
        .filter((cmd) => /focus_main|broadcast|switch_session|pty_write/.test(cmd));
      click(button()!);
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(calls()).toEqual(sent);
    } finally {
      cleanup();
    }
  });
});
