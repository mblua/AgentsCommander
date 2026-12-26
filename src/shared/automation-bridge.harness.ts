import { afterEach, beforeEach, vi } from "vitest";
import { resetAutomationBridgeForTests } from "./automation-bridge";

// Import this module before "./automation-bridge": it registers the IPC mock.
const terminalAutomation = vi.hoisted(() => ({
  execute: vi.fn(),
  reset: vi.fn(),
}));

vi.mock("./ipc", () => ({
  AutomationAPI: {
    complete: vi.fn(() => Promise.resolve()),
    enabled: vi.fn(() => Promise.resolve(false)),
    frontendReady: vi.fn(() => Promise.resolve()),
    executeTerminalController: terminalAutomation.execute,
    resetTerminalControllerForTests: terminalAutomation.reset,
  },
  onUiAutomationRequest: vi.fn(() => Promise.resolve(() => {})),
}));

export { terminalAutomation };
export const listenerCleanups: Array<() => void> = [];

/** Per-test reset shared by the bridge suites; each suite owns its topmost element. */
export function installBridgeHooks(topmost: { get(): Element | null; clear(): void }): void {
  beforeEach(() => {
    topmost.clear();
    // LOAD-BEARING, not hygiene. The sticky pointer is module scope and
    // `document.body.replaceChildren()` below detaches the hovered node without
    // clearing it, so without this the next test's first hover sees a detached
    // `from` and takes the staleFrom branch: A13 would fail on test ORDER alone.
    // beforeEach (not afterEach) because it is self-defending.
    resetAutomationBridgeForTests();
    terminalAutomation.execute.mockReset().mockReturnValue(null);
    terminalAutomation.reset.mockClear();
    Object.defineProperty(document, "elementFromPoint", {
      configurable: true,
      value: vi.fn(() => topmost.get()),
    });
  });

  afterEach(() => {
    while (listenerCleanups.length > 0) listenerCleanups.pop()!();
    document.body.replaceChildren();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });
}
