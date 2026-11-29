// Shared mocks, fixtures and helpers for the TerminalView attachment test files.
import { afterEach, beforeEach, vi } from "vitest";
import type { FakeTransport } from "./fake-transport";
import {
  installBrowserDomStubs,
  installDeterministicAnimationFrames,
  resetUiStoresForTests,
} from "./ui-harness";
import {
  executeUiTerminalController,
  resetUiTerminalControllerForTests,
} from "../terminal-viewport";
import { SESSION_A } from "./session-selection";
import {
  type MainTerminalLayoutPulseReason,
  type MainTerminalLayoutPulseRequest,
  type MainTerminalLayoutPulseResult,
  type MainTerminalLayoutPulseStatus,
} from "../types";

export interface FakeTerminalInstance {
  cols: number;
  rows: number;
  element: HTMLElement | null;
  writes: number[][];
  screen: number[][];
  resizes: { cols: number; rows: number }[];
  resizeAttempts: { cols: number; rows: number }[];
  resizeListenerEvents: { cols: number; rows: number }[];
  ordinaryFitCalls: number;
  resets: number;
  disposed: boolean;
  buffer: {
    active: {
      viewportY: number;
      baseY: number;
      length: number;
      type: "normal" | "alternate";
      cursorX: number;
      getLine(index: number): { isWrapped: boolean } | undefined;
    };
  };
  selection: boolean;
  missingLines: Set<number>;
  wrappedLines: Set<number>;
  scrollOperations: string[];
  scrollToBottomCalls: number;
  pendingWriteCallbacks: Array<() => void>;
  writeThrows: boolean;
  scrollToTop(): void;
  scrollToBottom(): void;
  scrollToLine(line: number): void;
  scrollLines(amount: number): void;
  scrollPages(amount: number): void;
  onResize(listener: (size: { cols: number; rows: number }) => void): {
    dispose: () => void;
  };
  resize(cols: number, rows: number): void;
}

const xterm = vi.hoisted(() => ({
  instances: [] as FakeTerminalInstance[],
  // Queue semantics matching xterm 6.0.0: a write is recorded in `writes` at
  // queue time, applied to `screen` and completed only when its callback runs.
  // When true, completions are scheduled on a microtask; when false, they are
  // parked in the instance's FIFO until the test drains it (gated control).
  autoCompleteWrites: true,
}));

const fitViewport = vi.hoisted(() => ({ cols: 80, rows: 24 }));

class ControllableResizeObserver implements ResizeObserver {
  readonly observed = new Set<Element>();
  disconnected = false;

  constructor(private readonly callback: ResizeObserverCallback) {
    resizeObserverControl.instances.push(this);
  }

  observe(target: Element): void {
    this.observed.add(target);
  }

  unobserve(target: Element): void {
    this.observed.delete(target);
  }

  disconnect(): void {
    this.disconnected = true;
    this.observed.clear();
  }

  deliver(): void {
    if (!this.disconnected && this.observed.size > 0) {
      this.callback([], this);
    }
  }
}

export const resizeObserverControl = {
  instances: [] as ControllableResizeObserver[],
  latest(): ControllableResizeObserver {
    const observer = this.instances[this.instances.length - 1];
    if (!observer) {
      throw new Error("No ResizeObserver was constructed");
    }
    return observer;
  },
};

function installControllableResizeObserver(): () => void {
  const previous = globalThis.ResizeObserver;
  resizeObserverControl.instances.length = 0;
  Object.defineProperty(globalThis, "ResizeObserver", {
    configurable: true,
    writable: true,
    value: ControllableResizeObserver,
  });
  return () => {
    resizeObserverControl.instances.length = 0;
    Object.defineProperty(globalThis, "ResizeObserver", {
      configurable: true,
      writable: true,
      value: previous,
    });
  };
}
vi.mock("@xterm/xterm", () => ({
  Terminal: class implements FakeTerminalInstance {
    cols = 80;
    rows = 24;
    element: HTMLElement | null = null;
    writes: number[][] = [];
    screen: number[][] = [];
    resizes: { cols: number; rows: number }[] = [];
    resizeAttempts: { cols: number; rows: number }[] = [];
    resizeListenerEvents: { cols: number; rows: number }[] = [];
    ordinaryFitCalls = 0;
    resets = 0;
    disposed = false;
    buffer: {
      active: {
        viewportY: number;
        baseY: number;
        length: number;
        type: "normal" | "alternate";
        cursorX: number;
        getLine(index: number): { isWrapped: boolean } | undefined;
      };
    } = {
      active: {
        viewportY: 0,
        baseY: 0,
        length: 0,
        type: "normal",
        cursorX: 0,
        getLine: (index: number) => {
          if (
            index < 0 ||
            index >= this.buffer.active.length ||
            this.missingLines.has(index)
          ) {
            return undefined;
          }
          return { isWrapped: this.wrappedLines.has(index) };
        },
      },
    };
    selection = false;
    missingLines = new Set<number>();
    wrappedLines = new Set<number>();
    scrollOperations: string[] = [];
    scrollToBottomCalls = 0;
    pendingWriteCallbacks: Array<() => void> = [];
    writeThrows = false;
    private resizeListener: ((size: { cols: number; rows: number }) => void) | null = null;

    constructor() {
      xterm.instances.push(this);
    }

    loadAddon(addon?: { activate?: (terminal: FakeTerminalInstance) => void }): void {
      addon?.activate?.(this);
    }
    open(element: HTMLElement): void {
      this.assertLive();
      this.element = element;
    }
    focus(): void {
      this.assertLive();
    }
    dispose(): void {
      this.disposed = true;
      this.resizeListener = null;
    }
    write(data: unknown, callback?: () => void): void {
      this.assertLive();
      // xterm's 50-MiB flow-control guard throws synchronously BEFORE the
      // chunk is queued; the byte was never queued, so the drain must release.
      if (this.writeThrows) {
        throw new Error("write data discarded, use flow control");
      }
      const bytes = Array.from(data as Uint8Array);
      this.writes.push(bytes);
      const complete = () => {
        this.screen.push(bytes);
        callback?.();
      };
      if (xterm.autoCompleteWrites) {
        queueMicrotask(complete);
      } else {
        this.pendingWriteCallbacks.push(complete);
      }
    }
    reset(): void {
      this.assertLive();
      this.resets += 1;
      this.screen.length = 0;
      // xterm 6.0.0: reset() does NOT discard the pending write queue, so the
      // parked completions survive; the buffer metrics are zeroed and `type`
      // is left untouched (tests set it explicitly).
      this.buffer.active.viewportY = 0;
      this.buffer.active.baseY = 0;
      this.buffer.active.length = 0;
    }
    scrollToTop(): void {
      this.assertLive();
      this.scrollOperations.push("top");
      this.buffer.active.viewportY = 0;
    }
    scrollToBottom(): void {
      this.assertLive();
      this.scrollToBottomCalls += 1;
      this.scrollOperations.push("bottom");
      this.buffer.active.viewportY = this.buffer.active.baseY;
    }
    scrollToLine(line: number): void {
      this.assertLive();
      this.scrollOperations.push(`line:${line}`);
      this.buffer.active.viewportY = Math.max(0, Math.min(this.buffer.active.baseY, line));
    }
    scrollLines(amount: number): void {
      this.assertLive();
      this.scrollOperations.push(`lines:${amount}`);
      this.buffer.active.viewportY = Math.max(
        0,
        Math.min(this.buffer.active.baseY, this.buffer.active.viewportY + amount),
      );
    }
    scrollPages(amount: number): void {
      this.assertLive();
      this.scrollOperations.push(`pages:${amount}`);
      this.buffer.active.viewportY = Math.max(
        0,
        Math.min(this.buffer.active.baseY, this.buffer.active.viewportY + amount * this.rows),
      );
    }
    paste(): void {
      this.assertLive();
    }
    hasSelection(): boolean {
      this.assertLive();
      return this.selection;
    }
    getSelection(): string {
      this.assertLive();
      return "";
    }
    attachCustomKeyEventHandler(): void {
      this.assertLive();
    }
    onData(): { dispose: () => void } {
      this.assertLive();
      return { dispose: () => {} };
    }
    onResize(listener: (size: { cols: number; rows: number }) => void): {
      dispose: () => void;
    } {
      this.assertLive();
      this.resizeListener = listener;
      return {
        dispose: () => {
          if (this.resizeListener === listener) {
            this.resizeListener = null;
          }
        },
      };
    }
    resize(cols: number, rows: number): void {
      this.assertLive();
      this.resizeAttempts.push({ cols, rows });
      if (this.cols === cols && this.rows === rows) {
        return;
      }
      this.cols = cols;
      this.rows = rows;
      const size = { cols, rows };
      this.resizes.push(size);
      this.resizeListenerEvents.push(size);
      this.resizeListener?.(size);
    }

    private assertLive(): void {
      if (this.disposed) {
        throw new Error("terminal disposed");
      }
    }
  },
}));

vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    private terminal: FakeTerminalInstance | null = null;

    activate(terminal: FakeTerminalInstance): void {
      this.terminal = terminal;
    }

    fit = vi.fn(() => {
      const terminal = this.terminal;
      if (!terminal) return;
      terminal.ordinaryFitCalls += 1;
      if (terminal.cols === fitViewport.cols && terminal.rows === fitViewport.rows) {
        return;
      }
      terminal.resize(fitViewport.cols, fitViewport.rows);
    });
    proposeDimensions(): { cols: number; rows: number } | undefined {
      return { cols: fitViewport.cols, rows: fitViewport.rows };
    }
  },
}));

vi.mock("@xterm/addon-webgl", () => ({
  WebglAddon: class {
    onContextLoss = vi.fn();
    dispose = vi.fn();
  },
}));

vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

vi.mock("../../shared/platform", () => ({
  isTauri: true,
  isBrowser: false,
}));

export const SNAP = [83, 78, 65, 80]; // "SNAP"
export const GONE = [71, 79, 78, 69]; // "GONE" — produced while detached
export const LIVE = [76, 73, 86, 69]; // "LIVE"

export function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason?: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((next, fail) => {
    resolve = next;
    reject = fail;
  });
  return { promise, resolve, reject };
}

export function setTerminalContainerWidth(element: HTMLElement, width: number): void {
  Object.defineProperty(element, "getBoundingClientRect", {
    configurable: true,
    value: () =>
      ({
        x: 0,
        y: 0,
        top: 0,
        left: 0,
        right: width,
        bottom: 600,
        width,
        height: 600,
        toJSON: () => ({}),
      }) as DOMRect,
  });
}

export function pulseResult(
  request: MainTerminalLayoutPulseRequest,
  status: MainTerminalLayoutPulseStatus,
  reason: MainTerminalLayoutPulseReason,
): MainTerminalLayoutPulseResult {
  const emptyPhase = {
    sidebarWidth: null,
    hostWidth: null,
    cols: null,
    rows: null,
    baselineObservedEpoch: null,
    completedObserverAck: null,
  };
  return {
    status,
    reason,
    trace: {
      version: 1,
      requestId: request.requestId,
      sessionId: request.sessionId,
      attachGeneration: request.attachGeneration,
      status,
      reason,
      original: { ...emptyPhase },
      expanded: { ...emptyPhase },
      restored: { ...emptyPhase },
      dwellMs: status === "completed" ? 200 : 0,
      settingsWritesDelta: 0,
    },
  };
}

export function queryTerminalTarget(element: HTMLElement, sessionId = SESSION_A) {
  const result = executeUiTerminalController({
    element,
    sessionId,
    operation: { kind: "query" },
  });
  if (!result || !result.ok) {
    throw new Error(
      `Expected live terminal target, got ${result?.error ?? "controller unavailable"}`,
    );
  }
  return result.target;
}

export async function flushPromises(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
}

export async function flushFramesUntil(
  frames: ReturnType<typeof installDeterministicAnimationFrames>,
  predicate: () => boolean,
): Promise<void> {
  for (let pass = 0; pass < 30; pass += 1) {
    await flushPromises();
    await frames.flush();
    if (predicate()) {
      return;
    }
  }
  throw new Error("Timed out while driving deterministic animation frames");
}

// Fixture: five viewports of 24 rows of 80-column line bytes (5 * 24 * 80 =
// 9600 bytes), the multi-viewport idle history a Codex lifecycle accumulates.
export const MULTIVIEW: number[] = Array.from(
  { length: 5 * 24 * 80 },
  (_, index) => (index * 31) % 256
);

// Fixture: a 64 * 1024 byte ring batch, the near-64-KiB history bound.
export const RING_64K: number[] = Array.from(
  { length: 64 * 1024 },
  (_, index) => (index * 17 + 3) % 256
);

// Drains the instance's pending write completions FIFO. A completion may
// synchronously release a drain whose continuation (reset, next queued write)
// lands on a microtask, so callers interleave this with flushPromises.
export function completeWriteCallbacks(instance: FakeTerminalInstance): void {
  const callbacks = instance.pendingWriteCallbacks.splice(0);
  for (const callback of callbacks) {
    callback();
  }
}

// Models xterm having parsed `lines` of scrollback: the buffer holds `lines`
// rows, `baseY` sits above a `rows`-tall viewport, and the view shows the top.
export function simulateParsedHistory(instance: FakeTerminalInstance, lines: number): void {
  instance.buffer.active.length = lines;
  instance.buffer.active.baseY = lines - instance.rows;
  instance.buffer.active.viewportY = 0;
}

// Models an intentional user scroll-up (wheel listener side effect or direct
// scrollbar drag): the viewport leaves the bottom.
export function simulateUserScrollUp(instance: FakeTerminalInstance): void {
  instance.buffer.active.viewportY = 0;
}

export function ptyResizeTuples(
  fake: FakeTransport,
  sessionId: string,
): Array<{ cols: number; rows: number }> {
  return fake
    .callsFor("pty_resize")
    .filter((call) => String(call.args.sessionId) === sessionId)
    .map((call) => ({
      cols: Number(call.args.cols),
      rows: Number(call.args.rows),
    }));
}

export async function passTwoAnimationFrames(): Promise<void> {
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
  await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
}

export function setupTransport(fake: FakeTransport): void {
  fake.resolve("pty_write", undefined);
  fake.resolve("pty_resize", undefined);
  fake.resolve("set_last_prompt", undefined);
  fake.resolve("detach_terminal_output", undefined);
  fake.onInvoke("activate_terminal_output", (args) => ({
    sessionId: String(args.sessionId),
    data: SNAP,
    rows: null,
    cols: null,
    sequence: 0,
  }));
}

export function instancesFor(sessionId: string): FakeTerminalInstance[] {
  return xterm.instances.filter(
    (candidate) =>
      !candidate.disposed &&
      candidate.element?.getAttribute("data-ac-session-id") === sessionId,
  );
}

export function attachedSessionIds(fake: FakeTransport): string[] {
  return fake.callsFor("activate_terminal_output").map((call) => String(call.args.sessionId));
}

export function detachedSessionIds(fake: FakeTransport): string[] {
  return fake.callsFor("detach_terminal_output").map((call) => String(call.args.sessionId));
}

export { xterm, fitViewport };

export interface AttachmentSpies {
  warn: ReturnType<typeof vi.spyOn>;
  debug: ReturnType<typeof vi.spyOn>;
}

export function installAttachmentHooks({
  onSpies,
}: {
  onSpies: (spies: AttachmentSpies) => void;
}): void {
  let cleanupDom: (() => void) | null = null;
  let cleanupResizeObserver: (() => void) | null = null;
  let warn: ReturnType<typeof vi.spyOn>;
  let debug: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    cleanupResizeObserver = installControllableResizeObserver();
    resetUiStoresForTests();
    resetUiTerminalControllerForTests();
    xterm.autoCompleteWrites = true;
    for (const instance of xterm.instances) {
      instance.pendingWriteCallbacks.length = 0;
      instance.writeThrows = false;
    }
    xterm.instances.length = 0;
    fitViewport.cols = 80;
    fitViewport.rows = 24;
    warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    debug = vi.spyOn(console, "debug").mockImplementation(() => {});
    onSpies({ warn, debug });
  });

  afterEach(() => {
    cleanupResizeObserver?.();
    cleanupResizeObserver = null;
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    resetUiTerminalControllerForTests();
    xterm.instances.length = 0;
    warn.mockRestore();
    debug.mockRestore();
  });
}
