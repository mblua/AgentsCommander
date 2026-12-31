// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import { declValue, scanSheet, soleRuleBody } from "../../sidebar/styles/css-test-helpers";
import type { PtyScreenSnapshot } from "../../shared/types";

interface MockBufferActive {
  type: "normal" | "alternate";
  baseY: number;
  viewportY: number;
  cursorY: number;
  lines: Map<number, string>;
  getLine: (y: number) => { translateToString: (trimRight?: boolean) => string } | undefined;
}

interface RecordedMobileXterm {
  options: Record<string, unknown>;
  openedIn: HTMLElement | null;
  cols: number; rows: number;
  resizes: Array<{ cols: number; rows: number }>;
  resets: number; chunks: string[]; ops: string[];
  scrollToBottomCalls: number; scrollLinesCalls: number[];
  deferWrites: boolean; flushPendingWrites: () => void;
  buffer: { active: MockBufferActive };
  disposed: boolean; emitInput: (text: string) => void;
}

const xtermHarness = vi.hoisted(() => ({ instances: [] as RecordedMobileXterm[] }));

vi.mock("@xterm/xterm", () => {
  const decoder = new TextDecoder();
  class MockMobileTerminal implements RecordedMobileXterm {
    options: Record<string, unknown>;
    openedIn: HTMLElement | null = null;
    cols = 80; rows = 24;
    resizes: Array<{ cols: number; rows: number }> = [];
    resets = 0; chunks: string[] = []; ops: string[] = [];
    scrollToBottomCalls = 0; scrollLinesCalls: number[] = [];
    deferWrites = false; disposed = false;
    buffer: { active: MockBufferActive };
    private pendingWrites: Array<() => void> = [];
    private handlers = new Set<(data: string) => void>();

    constructor(opts: Record<string, unknown> = {}) {
      this.options = opts;
      const lines = new Map<number, string>();
      this.buffer = {
        active: {
          type: "normal", baseY: 0, viewportY: 0, cursorY: 0, lines,
          getLine: (y) => {
            const text = lines.get(y);
            return text === undefined ? undefined : { translateToString: (t?: boolean) => (t ? text.trimEnd() : text) };
          },
        },
      };
      xtermHarness.instances.push(this);
    }

    open(el: HTMLElement): void { this.openedIn = el; }
    resize(cols: number, rows: number): void {
      this.cols = cols; this.rows = rows;
      this.resizes.push({ cols, rows }); this.ops.push(`resize:${cols}x${rows}`);
    }
    reset(): void { this.resets += 1; this.ops.push("reset"); }
    write(data: Uint8Array | string, cb?: () => void): void {
      const text = typeof data === "string" ? data : decoder.decode(data);
      const apply = (): void => {
        if (text.length > 0) { this.chunks.push(text); this.ops.push(`write:${text}`); }
        cb?.();
      };
      if (this.deferWrites) this.pendingWrites.push(apply); else apply();
    }
    flushPendingWrites(): void { while (this.pendingWrites.length > 0) this.pendingWrites.shift()?.(); }
    scrollToBottom(): void { this.scrollToBottomCalls += 1; this.buffer.active.viewportY = this.buffer.active.baseY; }
    scrollLines(amount: number): void {
      this.scrollLinesCalls.push(amount);
      const a = this.buffer.active;
      a.viewportY = Math.min(a.baseY, Math.max(0, a.viewportY + amount));
    }
    onData(cb: (data: string) => void): { dispose: () => void } {
      this.handlers.add(cb); return { dispose: () => this.handlers.delete(cb) };
    }
    emitInput(text: string): void { for (const cb of this.handlers) cb(text); }
    dispose(): void { this.disposed = true; this.handlers.clear(); }
  }
  return { Terminal: MockMobileTerminal };
});

import MobileTerminalCanvas from "./MobileTerminalCanvas";

const enc = new TextEncoder();
const toBytes = (text: string): number[] => Array.from(enc.encode(text));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function latestXterm(): RecordedMobileXterm {
  const instance = xtermHarness.instances.at(-1);
  if (!instance) throw new Error("Expected xterm instance");
  return instance;
}

describe("MobileTerminalCanvas (P06)", () => {
  let activeCleanup: (() => void) | null = null;
  let restoreDom: (() => void) | null = null;

  beforeEach(() => {
    resetUiStoresForTests();
    restoreDom = installBrowserDomStubs();
    xtermHarness.instances.length = 0;
  });

  afterEach(() => {
    activeCleanup?.();
    activeCleanup = null;
    restoreDom?.();
    restoreDom = null;
    vi.restoreAllMocks();
    resetUiStoresForTests();
  });

  it("replays snapshot with fontSize 11, filters output, and never calls pty_resize", async () => {
    const fake = new FakeTransport();
    const snap: PtyScreenSnapshot = {
      sessionId: "sess-1",
      data: toBytes("SNAP_1"),
      cols: 112,
      rows: 34,
      sequence: 5,
    };
    fake.resolve("get_replay_snapshot", snap);

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-1" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_replay_snapshot").length).toBeGreaterThan(0);
      expect(latestXterm().chunks).toEqual(["SNAP_1"]);
    });

    const term = latestXterm();
    expect(fake.callsFor("get_screen_snapshot")).toEqual([]);
    expect(term.options.fontSize).toBe(11);
    expect(term.options.linkHandler).toBeUndefined();
    expect(term.resizes).toEqual([{ cols: 112, rows: 34 }]);
    expect(term.resets).toBe(1);

    // Other session and stale sequence are ignored; newer sequence writes.
    fake.emitFromBackend("pty_output", {
      sessionId: "sess-other",
      data: toBytes("WRONG_SESSION"),
      sequence: 99,
    });
    fake.emitFromBackend("pty_output", {
      sessionId: "sess-1",
      data: toBytes("OLD_SEQ"),
      sequence: 5,
    });
    fake.emitFromBackend("pty_output", {
      sessionId: "sess-1",
      data: toBytes("LIVE_6"),
      sequence: 6,
    });

    expect(term.chunks).toEqual(["SNAP_1", "LIVE_6"]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("falls back to getPtySize when get_replay_snapshot returns null", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_replay_snapshot", null);
    fake.resolve("get_pty_size", { cols: 96, rows: 28 });

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-null" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(latestXterm().resizes).toEqual([{ cols: 96, rows: 28 }]);
    });
    expect(latestXterm().resets).toBe(1);

    fake.emitFromBackend("pty_output", {
      sessionId: "sess-null",
      data: toBytes("AFTER_NULL"),
    });
    expect(latestXterm().chunks).toEqual(["AFTER_NULL"]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("recovers cleanly on get_replay_snapshot rejection and flushes buffered output", async () => {
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const pendingSnap = deferred<PtyScreenSnapshot | null>();
    const fake = new FakeTransport();
    fake.onInvoke("get_replay_snapshot", () => pendingSnap.promise);

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-err" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_replay_snapshot")).toHaveLength(1);
    });

    // Live bytes emitted while snapshot is in flight stay buffered.
    fake.emitFromBackend("pty_output", {
      sessionId: "sess-err",
      data: toBytes("BUFFERED_1"),
      sequence: 1,
    });
    expect(latestXterm().chunks).toEqual([]);

    pendingSnap.reject(new Error("snapshot timeout"));

    await waitFor(() => {
      expect(latestXterm().chunks).toEqual(["BUFFERED_1"]);
    });

    expect(latestXterm().resizes).toEqual([{ cols: 120, rows: 30 }]);
    expect(warnSpy).toHaveBeenCalled();

    // Buffering mode exited: subsequent live chunks write immediately.
    fake.emitFromBackend("pty_output", {
      sessionId: "sess-err",
      data: toBytes("LIVE_AFTER_ERR"),
      sequence: 2,
    });
    expect(latestXterm().chunks).toEqual(["BUFFERED_1", "LIVE_AFTER_ERR"]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("discards stale snapshot A on rapid A->B switch and never writes STALE_A", async () => {
    const snapA = deferred<PtyScreenSnapshot | null>();
    const snapB = deferred<PtyScreenSnapshot | null>();
    const fake = new FakeTransport();
    fake.onInvoke("get_replay_snapshot", (args) =>
      args.sessionId === "sess-a" ? snapA.promise : snapB.promise,
    );

    const [sid, setSid] = createSignal("sess-a");
    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId={sid()} />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_replay_snapshot")).toHaveLength(1);
    });

    setSid("sess-b");
    await waitFor(() => {
      expect(fake.callsFor("get_replay_snapshot")).toHaveLength(2);
    });

    // Resolve stale A first, then current B.
    snapA.resolve({
      sessionId: "sess-a",
      data: toBytes("STALE_A"),
      cols: 80,
      rows: 24,
      sequence: 1,
    });
    await Promise.resolve();
    await Promise.resolve();

    snapB.resolve({
      sessionId: "sess-b",
      data: toBytes("LIVE_B"),
      cols: 100,
      rows: 32,
      sequence: 3,
    });

    await waitFor(() => {
      expect(latestXterm().chunks).toContain("LIVE_B");
    });

    expect(latestXterm().chunks).not.toContain("STALE_A");
    expect(latestXterm().resizes).toEqual([{ cols: 100, rows: 32 }]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("mirrors onPtyResized locally, ignores window resize, and re-seeds on reconnect", async () => {
    let snapshotCount = 0;
    const fake = new FakeTransport();
    fake.onInvoke("get_replay_snapshot", (args) => {
      snapshotCount += 1;
      return {
        sessionId: String(args.sessionId),
        data: toBytes(`SEED_${snapshotCount}`),
        cols: 105,
        rows: 30,
        sequence: snapshotCount,
      };
    });

    const [sid, setSid] = createSignal("sess-a");
    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId={sid()} />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(latestXterm().chunks).toEqual(["SEED_1"]);
    });

    fake.emitFromBackend("pty_resized", { sessionId: "sess-other", cols: 50, rows: 15 });
    fake.emitFromBackend("pty_resized", { sessionId: "sess-a", cols: 132, rows: 42 });
    expect(latestXterm().resizes).toEqual([
      { cols: 105, rows: 30 },
      { cols: 132, rows: 42 },
    ]);

    window.dispatchEvent(new Event("resize"));
    setSid("sess-b");
    await waitFor(() => {
      expect(latestXterm().chunks).toContain("SEED_2");
    });

    // WS reconnect re-seeds active session.
    fake.setConnectionState({ state: "disconnected", generation: 1 });
    fake.setConnectionState({ state: "connected", generation: 2 });

    await waitFor(() => {
      expect(latestXterm().chunks).toContain("SEED_3");
    });
    expect(fake.callsFor("get_replay_snapshot").length).toBeGreaterThanOrEqual(3);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("forwards direct onData to PtyAPI.write + setLastPrompt and disposes cleanly", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_replay_snapshot", {
      sessionId: "sess-io",
      data: toBytes("READY"),
      cols: 120,
      rows: 30,
      sequence: 1,
    });
    fake.resolve("pty_write", undefined);
    fake.resolve("set_last_prompt", undefined);

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-io" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(latestXterm().chunks).toEqual(["READY"]);
    });

    const term = latestXterm();
    term.emitInput("git status");
    term.emitInput("\r");

    await waitFor(() => {
      expect(fake.callsFor("pty_write").length).toBeGreaterThan(0);
      expect(fake.callsFor("set_last_prompt")).toHaveLength(1);
    });
    expect(fake.callsFor("pty_write")).toEqual([
      { cmd: "pty_write", args: { sessionId: "sess-io", data: toBytes("git status") } },
      { cmd: "pty_write", args: { sessionId: "sess-io", data: toBytes("\r") } },
    ]);
    expect(fake.lastCall("set_last_prompt")?.args).toEqual({
      id: "sess-io",
      text: "git status",
    });
    expect(fake.callsFor("pty_resize")).toEqual([]);

    rendered.cleanup();
    activeCleanup = null;
    expect(term.disposed).toBe(true);

    fake.emitFromBackend("pty_output", {
      sessionId: "sess-io",
      data: toBytes("POST_DISPOSE"),
      sequence: 2,
    });
    expect(term.chunks).toEqual(["READY"]);
  });

  const setupCanvasGeometry = (root: HTMLElement): HTMLDivElement => {
    const scrollEl = root.querySelector<HTMLDivElement>(".mt-canvas-scroll")!;
    const screenEl = document.createElement("div");
    screenEl.className = "xterm-screen";
    root.querySelector(".mt-canvas-host")!.appendChild(screenEl);
    Object.defineProperty(scrollEl, "clientHeight", { configurable: true, value: 450 });
    Object.defineProperty(scrollEl, "scrollHeight", { configurable: true, value: 880 });
    vi.spyOn(scrollEl, "getBoundingClientRect").mockReturnValue({ top: 0, height: 450 } as DOMRect);
    vi.spyOn(screenEl, "getBoundingClientRect").mockImplementation(
      () => ({ top: -scrollEl.scrollTop, height: 880 }) as DOMRect,
    );
    return scrollEl;
  };

  it("fences resize/reset behind pending prior-session writes on A->B switch", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("get_replay_snapshot", (args) => {
      const a = args.sessionId === "sess-a";
      return { sessionId: String(args.sessionId), data: toBytes(a ? "SNAP_A" : "SNAP_B"), cols: a ? 90 : 110, rows: a ? 25 : 35, sequence: a ? 1 : 2 };
    });
    const [sid, setSid] = createSignal("sess-a");
    const rendered = renderWithFakeTransport(() => <MobileTerminalCanvas sessionId={sid()} />, fake);
    activeCleanup = rendered.cleanup;
    await waitFor(() => expect(latestXterm().chunks).toEqual(["SNAP_A"]));
    const term = latestXterm();
    term.deferWrites = true;
    fake.emitFromBackend("pty_output", { sessionId: "sess-a", data: toBytes("LIVE_A"), sequence: 2 });
    setSid("sess-b");
    await waitFor(() => expect(fake.callsFor("get_replay_snapshot")).toHaveLength(2));
    await Promise.resolve();
    await Promise.resolve();
    expect(term.resets).toBe(1);
    expect(term.resizes).toEqual([{ cols: 90, rows: 25 }]);
    term.deferWrites = false;
    term.flushPendingWrites();
    await waitFor(() => expect(term.chunks).toContain("SNAP_B"));
    expect(term.resets).toBe(2);
    expect(term.resizes).toEqual([{ cols: 90, rows: 25 }, { cols: 110, rows: 35 }]);
    const secondReset = term.ops.lastIndexOf("reset");
    expect(term.ops.indexOf("write:LIVE_A")).toBeLessThan(secondReset);
    expect(term.ops.slice(secondReset + 1)).toEqual(["write:SNAP_B"]);
  });

  it("preserves screen on same-session reconnect null/error but resets on A->B switch", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let mode: "snap" | "null" | "reject" = "snap";
    let ptySize = { cols: 100, rows: 30 };
    const fake = new FakeTransport();
    fake.onInvoke("get_replay_snapshot", (args) =>
      mode === "reject" ? Promise.reject(new Error("ws drop")) : mode === "null" ? null : {
        sessionId: String(args.sessionId), data: toBytes("INIT"), cols: 100, rows: 30, sequence: 1,
      },
    );
    fake.onInvoke("get_pty_size", () => ptySize);
    const [sid, setSid] = createSignal("sess-a");
    const rendered = renderWithFakeTransport(() => <MobileTerminalCanvas sessionId={sid()} />, fake);
    activeCleanup = rendered.cleanup;
    await waitFor(() => expect(latestXterm().chunks).toEqual(["INIT"]));
    const term = latestXterm();

    mode = "null";
    fake.setConnectionState({ state: "disconnected", generation: 1 });
    fake.setConnectionState({ state: "connected", generation: 2 });
    await waitFor(() => expect(fake.callsFor("get_pty_size")).toHaveLength(1));
    fake.emitFromBackend("pty_output", { sessionId: "sess-a", data: toBytes("RECON_NULL") });
    await waitFor(() => expect(term.chunks).toContain("RECON_NULL"));
    expect(term.resets).toBe(1);

    ptySize = { cols: 92, rows: 26 };
    setSid("sess-b");
    await waitFor(() => expect(term.resets).toBe(2));
    expect({ cols: term.cols, rows: term.rows }).toEqual({ cols: 92, rows: 26 });

    mode = "reject";
    fake.setConnectionState({ state: "disconnected", generation: 3 });
    fake.setConnectionState({ state: "connected", generation: 4 });
    await waitFor(() => expect(fake.callsFor("get_replay_snapshot")).toHaveLength(4));
    fake.emitFromBackend("pty_output", { sessionId: "sess-b", data: toBytes("RECON_ERR") });
    await waitFor(() => expect(term.chunks).toContain("RECON_ERR"));
    expect(term.resets).toBe(2);
    expect({ cols: term.cols, rows: term.rows }).toEqual({ cols: 92, rows: 26 });

    setSid("sess-c");
    await waitFor(() => expect(term.resets).toBe(3));
    expect({ cols: term.cols, rows: term.rows }).toEqual({ cols: 120, rows: 30 });
    fake.emitFromBackend("pty_output", { sessionId: "sess-c", data: toBytes("SWITCH_ERR") });
    expect(term.chunks).toContain("SWITCH_ERR");
  });

  it("positions outer scrollTop on active prompt rather than unconditional scrollHeight", async () => {
    const fake = new FakeTransport();
    const cases = new Map<string, { cursorY: number; footer?: number }>([
      ["sess-top", { cursorY: 20, footer: 22 }],
      ["sess-bot", { cursorY: 54 }],
      ["sess-mid", { cursorY: 38 }],
    ]);
    let seq = 0;
    fake.onInvoke("get_replay_snapshot", (args) => {
      const cfg = cases.get(String(args.sessionId))!;
      const active = latestXterm().buffer.active;
      active.cursorY = cfg.cursorY;
      active.lines.clear();
      if (cfg.footer !== undefined) active.lines.set(active.baseY + cfg.footer, "footer");
      return { sessionId: String(args.sessionId), data: toBytes("P"), cols: 120, rows: 55, sequence: ++seq };
    });
    const [sid, setSid] = createSignal("sess-top");
    const rendered = renderWithFakeTransport(() => <MobileTerminalCanvas sessionId={sid()} />, fake);
    activeCleanup = rendered.cleanup;
    const scrollEl = setupCanvasGeometry(rendered.root);

    scrollEl.scrollTop = 300;
    await waitFor(() => expect(latestXterm().scrollToBottomCalls).toBe(1));
    expect(scrollEl.scrollTop).toBe(0);
    setSid("sess-bot");
    await waitFor(() => expect(latestXterm().scrollToBottomCalls).toBe(2));
    expect(scrollEl.scrollTop).toBe(430);
    setSid("sess-mid");
    await waitFor(() => expect(latestXterm().scrollToBottomCalls).toBe(3));
    expect(scrollEl.scrollTop).toBe(190);
  });

  it("bridges single-finger vertical touch scroll while preserving alternate/horiz/tap/pinch", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_replay_snapshot", { sessionId: "sess-t", data: toBytes("T"), cols: 120, rows: 55, sequence: 1 });
    const rendered = renderWithFakeTransport(() => <MobileTerminalCanvas sessionId="sess-t" />, fake);
    activeCleanup = rendered.cleanup;
    await waitFor(() => expect(latestXterm().chunks).toEqual(["T"]));
    const term = latestXterm();
    const scrollEl = setupCanvasGeometry(rendered.root);
    const fire = (type: string, pts: Array<{ clientX: number; clientY: number }>) => {
      const ev = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(ev, "touches", { value: pts });
      scrollEl.dispatchEvent(ev);
      return ev.defaultPrevented;
    };

    // (a) Swipe down chains outer scrollTop 20->0 then scrollLines(-3).
    scrollEl.scrollTop = 20;
    term.buffer.active.baseY = 10; term.buffer.active.viewportY = 10;
    expect(fire("touchstart", [{ clientX: 100, clientY: 100 }])).toBe(false);
    expect(fire("touchmove", [{ clientX: 100, clientY: 168 }])).toBe(true);
    expect(fire("touchend", [])).toBe(false);
    expect([scrollEl.scrollTop, term.buffer.active.viewportY]).toEqual([0, 7]);
    expect(term.scrollLinesCalls).toEqual([-3]);

    // (b) Swipe up chains scrollLines(+2) to baseY then scrollTop 0->20; sub-row carries finitely.
    term.scrollLinesCalls.length = 0; term.buffer.active.viewportY = 8;
    fire("touchstart", [{ clientX: 100, clientY: 200 }]);
    expect(fire("touchmove", [{ clientX: 100, clientY: 148 }])).toBe(true);
    fire("touchend", []);
    expect([term.scrollLinesCalls, term.buffer.active.viewportY, scrollEl.scrollTop]).toEqual([[2], 10, 20]);

    term.scrollLinesCalls.length = 0; scrollEl.scrollTop = 0; term.buffer.active.viewportY = 5;
    fire("touchstart", [{ clientX: 100, clientY: 200 }]);
    fire("touchmove", [{ clientX: 100, clientY: 190 }]);
    expect([term.scrollLinesCalls, scrollEl.scrollTop]).toEqual([[], 0]);
    fire("touchmove", [{ clientX: 100, clientY: 180 }]);
    fire("touchmove", [{ clientX: 100, clientY: 168 }]);
    fire("touchend", []);
    expect([term.scrollLinesCalls, term.buffer.active.viewportY]).toEqual([[1, 1], 7]);

    // (c) Alternate screen moves outer scrollTop only with 0 scrollLines.
    term.scrollLinesCalls.length = 0;
    term.buffer.active.type = "alternate"; term.buffer.active.baseY = 0; term.buffer.active.viewportY = 0;
    fire("touchstart", [{ clientX: 100, clientY: 200 }]);
    fire("touchmove", [{ clientX: 100, clientY: 160 }]);
    fire("touchend", []);
    expect([scrollEl.scrollTop, term.scrollLinesCalls]).toEqual([40, []]);

    // (d) Horizontal drag, (e) tap < 6px slop, and (f) 2-finger pinch never prevent default.
    term.buffer.active.type = "normal"; term.buffer.active.baseY = 10; term.buffer.active.viewportY = 10;
    fire("touchstart", [{ clientX: 100, clientY: 100 }]);
    expect(fire("touchmove", [{ clientX: 130, clientY: 104 }])).toBe(false);
    fire("touchend", []);
    fire("touchstart", [{ clientX: 100, clientY: 100 }]);
    expect(fire("touchmove", [{ clientX: 102, clientY: 103 }])).toBe(false);
    expect(fire("touchend", [])).toBe(false);
    fire("touchstart", [{ clientX: 100, clientY: 100 }]);
    expect(fire("touchmove", [{ clientX: 100, clientY: 100 }, { clientX: 150, clientY: 180 }])).toBe(false);
    fire("touchend", []);
    expect(term.scrollLinesCalls).toEqual([]);
  });

  it("pins mobile-terminal.css touch-action and composer selector removal", () => {
    const moduleUrl = import.meta.url;
    const rules = scanSheet(new URL("./styles/mobile-terminal.css", moduleUrl));
    expect(declValue(soleRuleBody(rules, ".mt-canvas-scroll"), "touch-action")).toBe("pan-x pinch-zoom");
    const selectors = rules.flatMap((r) => r.selectors);
    for (const removed of [".mt-composer", ".mt-composer-input", ".mt-send-btn"]) {
      expect(selectors.some((s) => s.includes(removed)), removed).toBe(false);
    }
  });
});
