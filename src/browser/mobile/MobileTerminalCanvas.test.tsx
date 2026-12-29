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
import type { PtyScreenSnapshot } from "../../shared/types";

interface RecordedMobileXterm {
  options: Record<string, unknown>;
  openedIn: HTMLElement | null;
  cols: number;
  rows: number;
  resizes: Array<{ cols: number; rows: number }>;
  resets: number;
  chunks: string[];
  disposed: boolean;
  emitInput: (text: string) => void;
}

const xtermHarness = vi.hoisted(() => ({
  instances: [] as RecordedMobileXterm[],
}));

vi.mock("@xterm/xterm", () => {
  const decoder = new TextDecoder();
  class MockMobileTerminal implements RecordedMobileXterm {
    options: Record<string, unknown>;
    openedIn: HTMLElement | null = null;
    cols = 80;
    rows = 24;
    resizes: Array<{ cols: number; rows: number }> = [];
    resets = 0;
    chunks: string[] = [];
    disposed = false;
    private handlers = new Set<(data: string) => void>();

    constructor(opts: Record<string, unknown> = {}) {
      this.options = opts;
      xtermHarness.instances.push(this);
    }

    open(el: HTMLElement): void {
      this.openedIn = el;
    }

    resize(cols: number, rows: number): void {
      this.cols = cols;
      this.rows = rows;
      this.resizes.push({ cols, rows });
    }

    reset(): void {
      this.resets += 1;
    }

    write(data: Uint8Array | string): void {
      this.chunks.push(typeof data === "string" ? data : decoder.decode(data));
    }

    onData(cb: (data: string) => void): { dispose: () => void } {
      this.handlers.add(cb);
      return { dispose: () => this.handlers.delete(cb) };
    }

    emitInput(text: string): void {
      for (const cb of this.handlers) cb(text);
    }

    dispose(): void {
      this.disposed = true;
      this.handlers.clear();
    }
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
    fake.resolve("get_screen_snapshot", snap);

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-1" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot").length).toBeGreaterThan(0);
      expect(latestXterm().chunks).toEqual(["SNAP_1"]);
    });

    const term = latestXterm();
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

  it("falls back to getPtySize when getScreenSnapshot returns null", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_screen_snapshot", null);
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

  it("recovers cleanly on getScreenSnapshot rejection and flushes buffered output", async () => {
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const pendingSnap = deferred<PtyScreenSnapshot | null>();
    const fake = new FakeTransport();
    fake.onInvoke("get_screen_snapshot", () => pendingSnap.promise);

    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId="sess-err" />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(1);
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
    fake.onInvoke("get_screen_snapshot", (args) =>
      args.sessionId === "sess-a" ? snapA.promise : snapB.promise,
    );

    const [sid, setSid] = createSignal("sess-a");
    const rendered = renderWithFakeTransport(
      () => <MobileTerminalCanvas sessionId={sid()} />,
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(1);
    });

    setSid("sess-b");
    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toHaveLength(2);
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
    fake.onInvoke("get_screen_snapshot", (args) => {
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
    expect(fake.callsFor("get_screen_snapshot").length).toBeGreaterThanOrEqual(3);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("forwards direct onData to PtyAPI.write + setLastPrompt and disposes cleanly", async () => {
    const fake = new FakeTransport();
    fake.resolve("get_screen_snapshot", {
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
});
