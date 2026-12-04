import { afterEach, beforeEach, vi } from "vitest";
import { FakeTransport } from "../shared/testing/fake-transport";
import type { TransportConnectionState, UnlistenFn } from "../shared/transport";
import {
  baseSettings,
  installBrowserDomStubs,
  resetUiStoresForTests,
  session,
} from "../shared/testing/ui-harness";
import { initialSelection, liveSelection } from "../shared/testing/session-selection";

// Shared mock state and helpers for the TerminalApp workflow suites. Each
// suite keeps its own vi.mock calls (same modules, same order) and delegates
// the factories here.

export const tauriWindow = {
  destroy: vi.fn(() => Promise.resolve()),
  onCloseRequested: vi.fn(() => Promise.resolve(() => undefined)),
};

export interface FakeTerminalInstance {
  cols: number;
  rows: number;
  element: HTMLElement | null;
  writes: unknown[];
  /** What is actually visible now: reset() clears it, write() appends. */
  screen: unknown[];
  resets: number;
  disposed: boolean;
  buffer: {
    active: {
      viewportY: number;
      baseY: number;
      length: number;
      type: "normal" | "alternate";
    };
  };
  reset(): void;
  resizes: { cols: number; rows: number }[];
  emitData(data: string): void;
  emitResize(cols: number, rows: number): void;
  resize(cols: number, rows: number): void;
}

export const xterm = {
  instances: [] as FakeTerminalInstance[],
};

export const fitViewport = {
  cols: 88,
  rows: 26,
};

export class FakeTerminal implements FakeTerminalInstance {
  cols = 80;
  rows = 24;
  element: HTMLElement | null = null;
  writes: unknown[] = [];
  screen: unknown[] = [];
  resets = 0;
  disposed = false;
  buffer: {
    active: {
      viewportY: number;
      baseY: number;
      length: number;
      type: "normal" | "alternate";
    };
  } = { active: { viewportY: 0, baseY: 0, length: 0, type: "normal" } };
  resizes: { cols: number; rows: number }[] = [];
  private dataHandlers = new Set<(data: string) => void>();
  private resizeHandlers = new Set<(size: { cols: number; rows: number }) => void>();

  constructor() {
    xterm.instances.push(this);
  }

  loadAddon(addon?: { activate?: (terminal: FakeTerminalInstance) => void }): void {
    addon?.activate?.(this);
  }

  open(element: HTMLElement): void {
    this.element = element;
  }

  focus(): void {}

  dispose(): void {
    this.disposed = true;
    this.dataHandlers.clear();
    this.resizeHandlers.clear();
  }

  write(data: unknown, callback?: () => void): void {
    this.writes.push(data);
    this.screen.push(data);
    // Real xterm fires the write callback; the admission settles its
    // replay/write gates from it.
    callback?.();
  }

  /** Real xterm RIS: clears the screen and the scrollback. */
  reset(): void {
    this.resets += 1;
    this.screen.length = 0;
  }

  scrollToBottom(): void {}

  paste(): void {}

  hasSelection(): boolean {
    return false;
  }

  getSelection(): string {
    return "";
  }

  attachCustomKeyEventHandler(): void {}

  onData(handler: (data: string) => void): { dispose: () => void } {
    this.dataHandlers.add(handler);
    return { dispose: () => this.dataHandlers.delete(handler) };
  }

  onResize(
    handler: (size: { cols: number; rows: number }) => void
  ): { dispose: () => void } {
    this.resizeHandlers.add(handler);
    return { dispose: () => this.resizeHandlers.delete(handler) };
  }

  emitData(data: string): void {
    for (const handler of Array.from(this.dataHandlers)) {
      handler(data);
    }
  }

  emitResize(cols: number, rows: number): void {
    this.cols = cols;
    this.rows = rows;
    this.resizes.push({ cols, rows });
    for (const handler of Array.from(this.resizeHandlers)) {
      handler({ cols, rows });
    }
  }

  resize(cols: number, rows: number): void {
    this.emitResize(cols, rows);
  }
}

export class FakeFitAddon {
  private terminal: FakeTerminalInstance | null = null;

  activate(terminal: FakeTerminalInstance): void {
    this.terminal = terminal;
  }

  fit = vi.fn(() => {
    this.terminal?.resize(fitViewport.cols, fitViewport.rows);
  });
}

export class FakeWebglAddon {
  onContextLoss = vi.fn();
  dispose = vi.fn();
}

export function setupTerminalTransport(fake: FakeTransport, sessions = [session()]): void {
  fake.resolve("get_settings", baseSettings());
  fake.resolve(
    "get_active_session",
    sessions[0] ? liveSelection(sessions[0].id) : initialSelection(),
  );
  fake.onInvoke("list_sessions", () => sessions);
  fake.resolve("pty_write", undefined);
  fake.resolve("pty_resize", undefined);
  fake.resolve("set_last_prompt", undefined);

  // The selection path attaches and seeds from the snapshot the attach
  // resolves to. The default payload is an empty snapshot at the terminal's
  // own size; the legacy getScreenSnapshot surface is never consulted.
  fake.onInvoke("activate_terminal_output", (args) => {
    const sessionId = String(args.sessionId);
    const instance = xterm.instances.find(
      (candidate) =>
        candidate.element?.getAttribute("data-ac-session-id") === sessionId,
    );
    return {
      sessionId,
      data: [],
      rows: instance?.rows ?? 24,
      cols: instance?.cols ?? 80,
      sequence: 0,
    };
  });
  fake.resolve("detach_terminal_output", undefined);
}

export function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((nextResolve, nextReject) => {
    resolve = nextResolve;
    reject = nextReject;
  });
  return { promise, resolve, reject };
}

export class TrackingTerminalTransport extends FakeTransport {
  readonly selectionUnlisten = vi.fn();
  readonly connectionUnlisten = vi.fn();
  selectionRegistrationGate: Promise<void> | null = null;

  override async listen<T>(
    event: string,
    callback: (payload: T) => void,
  ): Promise<UnlistenFn> {
    if (event === "session_switched" && this.selectionRegistrationGate) {
      await this.selectionRegistrationGate;
    }
    const unlisten = await super.listen(event, callback);
    return () => {
      if (event === "session_switched") this.selectionUnlisten();
      unlisten();
    };
  }

  override onConnectionState(
    callback: (state: TransportConnectionState) => void,
  ): UnlistenFn {
    const unlisten = super.onConnectionState(callback);
    return () => {
      this.connectionUnlisten();
      unlisten();
    };
  }
}

export async function flushPromises(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

export function hasPtyResizeCall(
  fake: FakeTransport,
  sessionId: string,
  cols: number,
  rows: number
): boolean {
  return fake.callsFor("pty_resize").some((call) =>
    call.args.sessionId === sessionId &&
    call.args.cols === cols &&
    call.args.rows === rows
  );
}

/** Registers the per-test DOM, store and xterm reset shared by the suites. */
export function installWorkflowHooks(): void {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    xterm.instances.length = 0;
    tauriWindow.destroy.mockClear();
    tauriWindow.onCloseRequested.mockClear();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    xterm.instances.length = 0;
    vi.useRealTimers();
  });

}
