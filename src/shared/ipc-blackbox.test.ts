// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  __resetIpcBlackBoxForTests,
  harvestIpcBlackBox,
  installIpcBlackBox,
  noteEvent,
  noteInvokeSettle,
  noteInvokeStart,
  type IpcBlackBoxRecord,
  type StoredBlackBox,
} from "./ipc-blackbox";

// The probe listener is registered through a dynamic
// `import("@tauri-apps/api/event")` inside a try/catch. In jsdom that import
// resolves but `listen` throws, and the throw is swallowed, so without this
// double no test could ever reach the callback.
// Only the native page-event tests mock webviewWindow. Elsewhere its throw
// exercises the "web" fallback.
const mocks = vi.hoisted(() => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));

// Node 25+ defines its own `globalThis.localStorage`, which is `undefined`
// without `--localstorage-file`. Vitest's jsdom environment does not replace a
// global that already exists, so point it at jsdom's Storage explicitly.
// On Node 22 this is the same object the environment already exposes.
vi.stubGlobal(
  "localStorage",
  (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage,
);

const CURRENT_KEY = "ac.ipc.bb.cur.web";
const ROTATED_KEY = "ac.ipc.bb.prev.web";
const TICK_MS = 1_000;
const on = () => Promise.resolve(true);
const off = () => Promise.resolve(false);

/** The 23 fields of phase 1's `BlackBoxRecord`, camelCase, in schema order. */
const SCHEMA_FIELDS = [
  "v",
  "label",
  "windowType",
  "startedAtMs",
  "writtenAtMs",
  "tickSeq",
  "rafSeq",
  "lastRafAtMs",
  "visible",
  "closedCleanly",
  "lastPointerAtMs",
  "lastEventAtMs",
  "lastEventName",
  "probeSeq",
  "probeAtMs",
  "sent",
  "settled",
  "lastSettledAtMs",
  "lastSentAtMs",
  "pendingTotal",
  "overdueTotal",
  "pending",
  "perCommand",
];

let visibilityState: DocumentVisibilityState = "visible";

const readRecord = (key = CURRENT_KEY): IpcBlackBoxRecord => {
  const raw = localStorage.getItem(key);
  expect(raw).not.toBeNull();
  return JSON.parse(raw as string) as IpcBlackBoxRecord;
};

describe("ipc black box", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    localStorage.clear();
    __resetIpcBlackBoxForTests();
    mocks.listen.mockReset();
    mocks.listen.mockResolvedValue(() => undefined);
    visibilityState = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => visibilityState,
    });
  });

  afterEach(() => {
    __resetIpcBlackBoxForTests();
    Reflect.deleteProperty(document, "visibilityState");
    localStorage.clear();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("records a call from start to settle", async () => {
    await installIpcBlackBox(on);

    const sentAt = Date.now();
    const id = noteInvokeStart("pty_write");
    vi.advanceTimersByTime(TICK_MS);

    const inFlight = readRecord();
    expect(inFlight.sent).toBe(1);
    expect(inFlight.settled).toBe(0);
    expect(inFlight.pendingTotal).toBe(1);
    expect(inFlight.pending.map((entry) => entry.cmd)).toEqual(["pty_write"]);
    expect(inFlight.perCommand.pty_write).toEqual([1, 0]);
    // Asserted BEFORE the settle: the whole point of the field is that it does
    // not wait for one.
    expect(inFlight.lastSentAtMs).toBe(sentAt);
    expect(inFlight.lastSettledAtMs).toBe(0);

    noteInvokeSettle(id);
    vi.advanceTimersByTime(TICK_MS);

    const done = readRecord();
    expect(done.sent).toBe(1);
    expect(done.settled).toBe(1);
    expect(done.pendingTotal).toBe(0);
    expect(done.pending).toEqual([]);
    expect(done.perCommand.pty_write).toEqual([1, 1]);
    expect(done.lastSentAtMs).toBe(sentAt);
    expect(done.lastSettledAtMs).toBeGreaterThan(0);
  });

  it("marks a call overdue past the threshold", async () => {
    await installIpcBlackBox(on);

    noteInvokeStart("get_sessions");
    vi.advanceTimersByTime(6_000);

    const record = readRecord();
    expect(record.pending).toHaveLength(1);
    expect(record.pending[0].cmd).toBe("get_sessions");
    expect(record.pending[0].ageMs).toBeGreaterThanOrEqual(5_000);
    expect(record.pending[0].overdue).toBe(true);
    expect(record.overdueTotal).toBe(1);
  });

  it("never marks the six never-overdue commands overdue", async () => {
    await installIpcBlackBox(on);

    noteInvokeStart("pick_folder");
    noteInvokeStart("spec_board_pick_open");
    noteInvokeStart("spec_board_pick_save");
    noteInvokeStart("coding_agents_export_pick_save");
    noteInvokeStart("coding_agents_import_pick_open");
    noteInvokeStart("quit_application");
    vi.advanceTimersByTime(60_000);

    const record = readRecord();
    expect(record.pending.map((entry) => [entry.cmd, entry.overdue])).toEqual([
      ["pick_folder", false],
      ["spec_board_pick_open", false],
      ["spec_board_pick_save", false],
      ["coding_agents_export_pick_save", false],
      ["coding_agents_import_pick_open", false],
      ["quit_application", false],
    ]);
    expect(record.pending[0].ageMs).toBeGreaterThanOrEqual(60_000);
    expect(record.pendingTotal).toBe(6);
    expect(record.overdueTotal).toBe(0);
  });

  it("keeps a long-pending quit_application out of overdueTotal", async () => {
    await installIpcBlackBox(on);

    noteInvokeStart("quit_application");
    vi.advanceTimersByTime(60_000);

    const record = readRecord();
    expect(record.pending).toHaveLength(1);
    expect(record.pending[0].cmd).toBe("quit_application");
    expect(record.pending[0].ageMs).toBeGreaterThanOrEqual(60_000);
    expect(record.pending[0].overdue).toBe(false);
    expect(record.pendingTotal).toBe(1);
    expect(record.overdueTotal).toBe(0);
  });

  it("counts an ordinary call overdue alongside an exempt quit and settles both", async () => {
    await installIpcBlackBox(on);

    const quitId = noteInvokeStart("quit_application");
    const ordinaryId = noteInvokeStart("get_sessions");
    vi.advanceTimersByTime(60_000);

    const both = readRecord();
    expect(both.pending.map((entry) => [entry.cmd, entry.overdue])).toEqual([
      ["quit_application", false],
      ["get_sessions", true],
    ]);
    expect(both.pendingTotal).toBe(2);
    expect(both.overdueTotal).toBe(1);

    noteInvokeSettle(quitId);
    vi.advanceTimersByTime(TICK_MS);

    const ordinaryOnly = readRecord();
    expect(ordinaryOnly.pending.map((entry) => entry.cmd)).toEqual(["get_sessions"]);
    expect(ordinaryOnly.pendingTotal).toBe(1);
    expect(ordinaryOnly.overdueTotal).toBe(1);

    noteInvokeSettle(ordinaryId);
    vi.advanceTimersByTime(TICK_MS);

    const empty = readRecord();
    expect(empty.pending).toEqual([]);
    expect(empty.pendingTotal).toBe(0);
    expect(empty.overdueTotal).toBe(0);
  });

  it("counts every overdue call even when pending is capped and keeps the oldest", async () => {
    await installIpcBlackBox(on);

    const ids: number[] = [];
    for (let i = 0; i < 40; i += 1) {
      ids.push(noteInvokeStart(`cmd_${i}`));
      vi.advanceTimersByTime(1_000);
    }
    // Past OVERDUE_MS beyond the LAST of the 40, or not all of them are overdue
    // and the count assertion is not the one it claims to be.
    vi.advanceTimersByTime(5_000);

    const record = readRecord();
    expect(record.pending).toHaveLength(32);
    expect(record.pendingTotal).toBe(40);
    expect(record.overdueTotal).toBe(40);
    expect(record.pending.every((entry) => entry.overdue)).toBe(true);
    // The cap KEEPS the oldest outstanding calls, in issue order, which is what
    // lets phase 1 read the oldest overdue entry off the front of the array.
    expect(record.pending.map((entry) => entry.id)).toEqual(ids.slice(0, 32));
    // An emitter with the right ids and the wrong `ageMs` values - all equal, or
    // reversed - passes the assertion above and fails only this one, and this is
    // what pins the `writtenAtMs - ageMs` identity phase 1 reads.
    const ages = record.pending.map((entry) => entry.ageMs);
    expect(record.pending[0].ageMs).toBe(Math.max(...ages));
  });

  it("rotates the previous run's record before the first write", async () => {
    localStorage.setItem(CURRENT_KEY, '{"previous":"run"}');

    await installIpcBlackBox(on);

    expect(localStorage.getItem(ROTATED_KEY)).toBe('{"previous":"run"}');
    expect(localStorage.getItem(CURRENT_KEY)).toBeNull();

    vi.advanceTimersByTime(TICK_MS);

    const written = localStorage.getItem(CURRENT_KEY);
    expect(written).not.toBeNull();
    expect(written).not.toBe('{"previous":"run"}');
    expect(localStorage.getItem(ROTATED_KEY)).toBe('{"previous":"run"}');
  });

  it("writes every field of the schema", async () => {
    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);

    const record = readRecord();
    // A round-trip cannot see a renamed key; the key set can.
    expect(Object.keys(record)).toEqual(SCHEMA_FIELDS);
    expect(SCHEMA_FIELDS).toHaveLength(23);
    expect(record.v).toBe(1);
    expect(record.label).toBe("web");
    expect(record.windowType).toBe("main");
    expect(record.closedCleanly).toBe(false);
    expect(record.lastSentAtMs).toBe(0);
  });

  // The `window` URL param is untrusted: known values are kept, any
  // other value (or an empty one) is recorded as "main".
  it.each([
    ...[
      "main",
      "browser",
      "detached",
      "resource-monitor",
      "screenshot-overlay",
      "spec-board",
      "watchers",
      "terminal"
    ].map(
      (value) => [value, value] as const,
    ),
    ["evil", "main"],
    ["<script>", "main"],
    ["main&x=1", "main"],
    ["", "main"],
  ] as const)("records window=%j as %j", async (value, expected) => {
    window.history.replaceState(null, "", `/?${new URLSearchParams({ window: value })}`);
    try {
      await installIpcBlackBox(on);
      vi.advanceTimersByTime(TICK_MS);
      expect(readRecord().windowType).toBe(expected);
    } finally {
      window.history.replaceState(null, "", "/");
    }
  });

  it("seeds visible from document.visibilityState at install", async () => {
    visibilityState = "visible";
    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);
    // No `visibilitychange` is dispatched in either seed case: this pins the
    // VALUE, not its consequence.
    expect(readRecord().visible).toBe(true);

    __resetIpcBlackBoxForTests();
    localStorage.clear();

    visibilityState = "hidden";
    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);
    expect(readRecord().visible).toBe(false);

    visibilityState = "visible";
    document.dispatchEvent(new Event("visibilitychange"));
    vi.advanceTimersByTime(TICK_MS);
    expect(readRecord().visible).toBe(true);
  });

  it("harvest sends every other key and deletes exactly what the backend asks for", async () => {
    localStorage.setItem(CURRENT_KEY, '{"previous":"web"}');
    localStorage.setItem("ac.ipc.bb.cur.other", '{"sibling":"current"}');
    localStorage.setItem("ac.ipc.bb.prev.other", '{"sibling":"rotated"}');

    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);

    const seen: StoredBlackBox[][] = [];
    const send = vi.fn(async (records: StoredBlackBox[]) => {
      seen.push(records);
      return [ROTATED_KEY, "ac.ipc.bb.prev.other"];
    });

    await harvestIpcBlackBox(send);

    expect(send).toHaveBeenCalledTimes(1);
    // The live `cur.web` is excluded, which is deterministic only because
    // harvest awaits the install (and therefore the rotation) first.
    expect(seen[0].map((record) => record.key).sort()).toEqual([
      "ac.ipc.bb.cur.other",
      "ac.ipc.bb.prev.other",
      ROTATED_KEY,
    ]);
    expect(seen[0].find((record) => record.key === ROTATED_KEY)?.json).toBe('{"previous":"web"}');

    expect(localStorage.getItem(ROTATED_KEY)).toBeNull();
    expect(localStorage.getItem("ac.ipc.bb.prev.other")).toBeNull();
    expect(localStorage.getItem("ac.ipc.bb.cur.other")).toBe('{"sibling":"current"}');
    expect(localStorage.getItem(CURRENT_KEY)).not.toBeNull();
  });

  it("harvest survives a rejecting sender", async () => {
    localStorage.setItem("ac.ipc.bb.prev.other", '{"sibling":"rotated"}');

    await installIpcBlackBox(on);
    const send = vi.fn(() => Promise.reject(new Error("command unavailable")));

    await expect(harvestIpcBlackBox(send)).resolves.toBeUndefined();

    expect(send).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem("ac.ipc.bb.prev.other")).toBe('{"sibling":"rotated"}');
  });

  it("the heartbeat survives a throwing setItem", async () => {
    await installIpcBlackBox(on);

    const setItem = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
      throw new Error("QuotaExceededError");
    });

    vi.advanceTimersByTime(TICK_MS);
    expect(setItem).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem(CURRENT_KEY)).toBeNull();

    vi.advanceTimersByTime(TICK_MS);
    expect(readRecord().tickSeq).toBe(2);
  });

  it("records a silence probe without moving lastEventAtMs", async () => {
    let captured: ((event: { payload: { seq: number; backendNowMs: number } }) => void) | null =
      null;
    mocks.listen.mockImplementation((_event: string, callback: unknown) => {
      captured = callback as typeof captured;
      return Promise.resolve(() => undefined);
    });

    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);

    const before = readRecord();
    expect(before.probeSeq).toBeNull();
    expect(before.probeAtMs).toBeNull();
    expect(before.lastEventAtMs).toBe(0);

    expect(mocks.listen).toHaveBeenCalledWith("ipc_silence_probe", expect.any(Function));
    expect(captured).not.toBeNull();
    const probeAt = Date.now();
    (captured as unknown as (event: { payload: { seq: number; backendNowMs: number } }) => void)({
      payload: { seq: 7, backendNowMs: 1234 },
    });
    vi.advanceTimersByTime(TICK_MS);

    const after = readRecord();
    expect(after.probeSeq).toBe(7);
    expect(after.probeAtMs).toBe(probeAt);
    // The probe is counted separately from ordinary traffic.
    expect(after.lastEventAtMs).toBe(0);
    expect(after.lastEventName).toBe("");
  });

  it("noteEvent records the last backend event", async () => {
    await installIpcBlackBox(on);

    const eventAt = Date.now();
    noteEvent("pty_output");
    vi.advanceTimersByTime(TICK_MS);

    const record = readRecord();
    expect(record.lastEventAtMs).toBe(eventAt);
    expect(record.lastEventName).toBe("pty_output");
  });

  it("marks this window's record cleanly closed instead of removing it", async () => {
    await installIpcBlackBox(on);
    vi.advanceTimersByTime(TICK_MS);

    const ticked = readRecord();
    expect(ticked.closedCleanly).toBe(false);

    localStorage.setItem(ROTATED_KEY, '{"previous":"run"}');
    vi.advanceTimersByTime(500);
    window.dispatchEvent(new Event("pagehide"));

    const closed = readRecord();
    expect(closed.closedCleanly).toBe(true);
    // The handler wrote synchronously, inside the handler, so the flag reaches
    // localStorage before teardown.
    expect(closed.writtenAtMs).toBeGreaterThan(ticked.writtenAtMs);
    expect(localStorage.getItem(ROTATED_KEY)).toBe('{"previous":"run"}');

    // Second case, and it is the one that stops this test pinning the round 2
    // defect: deleting the record would erase the evidence for rows (b), (c)
    // and (d), which are reached only when the task loop is alive.
    __resetIpcBlackBoxForTests();
    localStorage.clear();

    await installIpcBlackBox(on);
    noteInvokeStart("get_sessions");
    vi.advanceTimersByTime(6_000);
    expect(readRecord().overdueTotal).toBe(1);

    window.dispatchEvent(new Event("pagehide"));

    const survivor = readRecord();
    expect(survivor.closedCleanly).toBe(true);
    expect(survivor.pending).toHaveLength(1);
    expect(survivor.pending[0].cmd).toBe("get_sessions");
    expect(survivor.overdueTotal).toBe(1);
  });

  describe("native page events", () => {
    const main = "ac.ipc.bb.cur.main";
    const previous = "ac.ipc.bb.prev.main";
    const T = 1_700_000_000_000;
    const change = (state: DocumentVisibilityState) => {
      visibilityState = state;
      document.dispatchEvent(new Event("visibilitychange"));
    };
    const hide = () => window.dispatchEvent(new PageTransitionEvent("pagehide", {
      persisted: true,
    }));
    let label: string;
    const quota = () => { throw new DOMException("Full", "QuotaExceededError"); };

    beforeEach(() => {
      vi.setSystemTime(T);
      label = "main";
      vi.doMock("@tauri-apps/api/webviewWindow", () => ({
        getCurrentWebviewWindow: () => ({ label }),
      }));
    });

    afterEach(() => {
      vi.doUnmock("@tauri-apps/api/webviewWindow");
    });

    it("patches only the last successful tick even as live evidence changes", async () => {
      await installIpcBlackBox(on);
      const writes = vi.spyOn(Storage.prototype, "setItem");
      const id = noteInvokeStart("switch_session");
      vi.advanceTimersByTime(TICK_MS);
      const tick = readRecord(main);
      expect(Object.keys(tick)).toEqual(SCHEMA_FIELDS);

      vi.advanceTimersByTime(150);
      noteInvokeSettle(id);
      noteInvokeStart("switch_session");
      noteEvent("pty_output");
      window.dispatchEvent(new Event("pointerdown"));
      mocks.listen.mock.calls[0][1]({ payload: { seq: 9, backendNowMs: T } });
      change("hidden");
      const hidden = { ...tick, lastVisibilityAtMs: T + 1150, lastVisibilityVisible: false };
      expect(readRecord(main)).toEqual(hidden);
      vi.advanceTimersByTime(100);
      change("visible");
      const shown = { ...tick, lastVisibilityAtMs: T + 1250, lastVisibilityVisible: true };
      expect(readRecord(main)).toEqual(shown);
      expect(writes.mock.calls).toEqual([tick, hidden, shown].map(r => [main, JSON.stringify(r)]));

      vi.advanceTimersByTime(750);
      const next = readRecord(main);
      expect(next).toMatchObject({
        writtenAtMs: T + 2000, tickSeq: 2, visible: true, closedCleanly: false,
        lastVisibilityAtMs: T + 1250, lastVisibilityVisible: true, probeSeq: 9,
        perCommand: { switch_session: [2, 1] },
      });
      change("hidden");
      expect(readRecord(main)).toEqual({
        ...next, lastVisibilityAtMs: T + 2000, lastVisibilityVisible: false,
      });
    });

    it("buffers until a successful write and never patches a rotated record", async () => {
      localStorage.setItem(main, '{"old":true}');
      await installIpcBlackBox(on);
      const writes = vi.spyOn(Storage.prototype, "setItem");
      change("hidden");
      expect(writes).not.toHaveBeenCalled();
      writes.mockImplementationOnce(quota);
      vi.advanceTimersByTime(TICK_MS);
      change("visible");
      expect(writes).toHaveBeenCalledTimes(1);
      expect(localStorage.getItem(main)).toBeNull();
      expect(localStorage.getItem(previous)).toBe('{"old":true}');
      vi.advanceTimersByTime(TICK_MS);
      const tick = readRecord(main);
      expect(tick).toMatchObject({
        tickSeq: 2, visible: true, lastVisibilityAtMs: T + 1000, lastVisibilityVisible: true,
      });

      writes.mockImplementationOnce(quota);
      vi.advanceTimersByTime(TICK_MS);
      change("hidden");
      expect(readRecord(main)).toEqual({
        ...tick, lastVisibilityAtMs: T + 3000, lastVisibilityVisible: false,
      });
      writes.mockImplementationOnce(quota);
      change("visible");
      expect(writes).toHaveBeenCalledTimes(5);
      expect(readRecord(main).lastVisibilityVisible).toBe(false);
      vi.advanceTimersByTime(TICK_MS);
      expect(readRecord(main)).toMatchObject({
        tickSeq: 4, lastVisibilityAtMs: T + 3000, lastVisibilityVisible: true,
      });
    });

    it("flushes on early pagehide and retains both pairs on resume", async () => {
      await installIpcBlackBox(on);
      const writes = vi.spyOn(Storage.prototype, "setItem");
      change("hidden");
      vi.advanceTimersByTime(200);
      hide();
      expect(writes).toHaveBeenCalledTimes(1);
      const closed = readRecord(main);
      expect(closed).toMatchObject({
        tickSeq: 0, writtenAtMs: T + 200, visible: false, closedCleanly: true,
        lastVisibilityAtMs: T, lastVisibilityVisible: false,
        pagehideAtMs: T + 200, pagehideVisible: false,
      });
      vi.advanceTimersByTime(100);
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
      change("visible");
      const resumed = { ...closed, lastVisibilityAtMs: T + 300, lastVisibilityVisible: true };
      expect(readRecord(main)).toEqual(resumed);
      vi.advanceTimersByTime(700);
      expect(readRecord(main)).toMatchObject({
        tickSeq: 1, writtenAtMs: T + 1000, visible: true, closedCleanly: true,
        lastVisibilityAtMs: T + 300, lastVisibilityVisible: true,
        pagehideAtMs: T + 200, pagehideVisible: false,
      });
      expect(writes).toHaveBeenCalledTimes(3);
    });

    it("skips invalid event times without losing the clean-close flag", async () => {
      await installIpcBlackBox(on);
      vi.setSystemTime(0);
      change("hidden");
      hide();
      const record = readRecord(main);
      expect(Object.keys(record)).toEqual(SCHEMA_FIELDS);
      expect(record).toMatchObject({ closedCleanly: true, visible: false });
    });

    it("does not reuse a previous installation's snapshot before the first tick", async () => {
      await installIpcBlackBox(on);
      hide();
      __resetIpcBlackBoxForTests();
      await installIpcBlackBox(on);
      change("hidden");
      expect(localStorage.getItem(main)).toBeNull();
      expect(readRecord(previous).pagehideAtMs).toBe(T);
      vi.advanceTimersByTime(TICK_MS);
      const fresh = readRecord(main);
      expect(fresh).toMatchObject({
        visible: false, closedCleanly: false, lastVisibilityAtMs: T, lastVisibilityVisible: false,
      });
      expect(fresh).not.toHaveProperty("pagehideAtMs");
      expect(fresh).not.toHaveProperty("pagehideVisible");
    });

    it("samples pagehide independently without inventing visibility events", async () => {
      await installIpcBlackBox(on);
      visibilityState = "hidden";
      hide();
      const first = readRecord(main);
      expect(first).toMatchObject({
        visible: true, closedCleanly: true, pagehideAtMs: T, pagehideVisible: false,
      });
      expect(Object.keys(first).sort()).toEqual(
        [...SCHEMA_FIELDS, "pagehideAtMs", "pagehideVisible"].sort(),
      );
      vi.advanceTimersByTime(500);
      visibilityState = "visible";
      vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(quota);
      hide();
      expect(readRecord(main)).toEqual(first);
      vi.advanceTimersByTime(500);
      expect(readRecord(main)).toMatchObject({
        tickSeq: 1, pagehideAtMs: T + 500, pagehideVisible: true,
      });
    });

    it("leaves disabled main and sibling storage behavior unchanged", async () => {
      await installIpcBlackBox(off);
      change("hidden");
      hide();
      vi.advanceTimersByTime(TICK_MS);
      expect(localStorage).toHaveLength(0);
      __resetIpcBlackBoxForTests();
      label = "detached-1";
      await installIpcBlackBox(on);
      const writes = vi.spyOn(Storage.prototype, "setItem");
      vi.advanceTimersByTime(TICK_MS);
      change("visible");
      expect(writes).toHaveBeenCalledTimes(1);
      hide();
      const sibling = readRecord("ac.ipc.bb.cur.detached-1");
      expect(Object.keys(sibling)).toEqual(SCHEMA_FIELDS);
      expect(sibling).toMatchObject({ visible: true, closedCleanly: true });
      expect(writes).toHaveBeenCalledTimes(2);
    });

    // Mirrored by previous_page_restart_keeps_event_time_separate_from_tick in Rust.
    it.each([
      { startVisible: true, event: 91_000, close: false },
      { startVisible: true, event: 122_000, close: false },
      { startVisible: false, event: 91_000, close: false },
      { startVisible: true, event: 91_000, close: true },
    ])("rotates and harvests the restart fixture %o", async ({ startVisible, event, close }) => {
      vi.setSystemTime(T - 1000);
      visibilityState = startVisible ? "visible" : "hidden";
      const raf = vi.spyOn(window, "requestAnimationFrame").mockReturnValue(1);
      await installIpcBlackBox(on);
      vi.setSystemTime(T);
      noteInvokeSettle(noteInvokeStart("switch_session"));
      vi.advanceTimersByTime(990);
      raf.mock.calls[0][0](990);
      vi.advanceTimersByTime(10);
      const tick = readRecord(main);
      expect(tick).toMatchObject({
        startedAtMs: T - 1000, writtenAtMs: T + 1000, tickSeq: 1, visible: startVisible,
        lastRafAtMs: T + 990, lastSentAtMs: T, pending: [], probeSeq: null, closedCleanly: false,
      });
      vi.setSystemTime(T + event);
      change(startVisible ? "hidden" : "visible");
      const expected = {
        ...tick, lastVisibilityAtMs: T + event, lastVisibilityVisible: !startVisible,
      };
      expect(readRecord(main)).toEqual(expected);
      if (close) {
        vi.setSystemTime(T + 92_000);
        hide();
      }
      const record = close ? {
        ...expected, writtenAtMs: T + 92_000, visible: false, closedCleanly: true,
        pagehideAtMs: T + 92_000, pagehideVisible: false,
      } : expected;
      expect(readRecord(main)).toEqual(record);
      const json = localStorage.getItem(main);
      __resetIpcBlackBoxForTests();
      vi.setSystemTime(T + (event === 122_000 ? 130_000 : 120_000));
      await installIpcBlackBox(on);
      const send = vi.fn(async (rows: StoredBlackBox[]) => rows.map(row => row.key));
      await harvestIpcBlackBox(send);
      expect(send.mock.calls).toEqual([[[{ key: previous, json }]]]);
      expect(localStorage).toHaveLength(0);
      vi.advanceTimersByTime(TICK_MS);
      expect(Object.keys(readRecord(main))).toEqual(SCHEMA_FIELDS);
    });
  });

  describe("activation", () => {
    const OWN_EVENTS = ["pointerdown", "pointermove", "pagehide", "visibilitychange"];
    type Spy = { mock: { calls: unknown[][] } };
    const ownListeners = (spy: Spy) =>
      spy.mock.calls.filter(([name]) => OWN_EVENTS.includes(name as string));
    const spies = () =>
      [vi.spyOn(window, "addEventListener"), vi.spyOn(document, "addEventListener")] as const;
    const expectInert = (winSpy: Spy, docSpy: Spy) => {
      vi.advanceTimersByTime(5 * TICK_MS);
      const keys = Object.keys(localStorage).filter((k) => k.startsWith("ac.ipc.bb."));
      expect(keys).toEqual([]);
      expect(vi.getTimerCount()).toBe(0);
      expect(ownListeners(winSpy)).toEqual([]);
      expect(ownListeners(docSpy)).toEqual([]);
      expect(mocks.listen).not.toHaveBeenCalled();
    };

    it("off: no storage, timers, rAF or listeners", async () => {
      const [winSpy, docSpy] = spies();
      await installIpcBlackBox(off);
      expectInert(winSpy, docSpy);
    });

    it("off: the registry costs one check and records nothing", async () => {
      noteInvokeStart("before");
      await installIpcBlackBox(off);
      expect(noteInvokeStart("x")).toBe(0);
      expect(() => noteInvokeSettle(0)).not.toThrow();
      expect(() => noteEvent("e")).not.toThrow();
      const first = installIpcBlackBox(off);
      expect(installIpcBlackBox(on)).toBe(first);
      await first;
      expect(vi.getTimerCount()).toBe(0);
    });

    it("a rejecting reader means off", async () => {
      const [winSpy, docSpy] = spies();
      await expect(
        installIpcBlackBox(() => Promise.reject(new Error("x"))),
      ).resolves.toBeUndefined();
      expectInert(winSpy, docSpy);
    });

    it("off: harvest drains this window's own previous-run record", async () => {
      localStorage.setItem(CURRENT_KEY, '{"previous":"cur"}');
      localStorage.setItem(ROTATED_KEY, '{"previous":"prev"}');
      await installIpcBlackBox(off);
      expect(localStorage.getItem(CURRENT_KEY)).toBe('{"previous":"cur"}');
      const send = vi.fn(async (records: StoredBlackBox[]) => records.map((r) => r.key));
      await harvestIpcBlackBox(send);
      expect(send).toHaveBeenCalledTimes(1);
      expect(send.mock.calls[0][0].map((r) => r.key)).toEqual([ROTATED_KEY, CURRENT_KEY]);
      expect(localStorage.getItem(CURRENT_KEY)).toBeNull();
      expect(localStorage.getItem(ROTATED_KEY)).toBeNull();
    });

    it("off: harvest still calls send with nothing stored", async () => {
      await installIpcBlackBox(off);
      const send = vi.fn(async () => [] as string[]);
      await harvestIpcBlackBox(send);
      expect(send).toHaveBeenCalledTimes(1);
      expect(send).toHaveBeenCalledWith([]);
    });

    it("on: a call issued before the decision is in the first record", async () => {
      const id = noteInvokeStart("early");
      await installIpcBlackBox(on);
      vi.advanceTimersByTime(TICK_MS);
      expect(readRecord().pending).toContainEqual(expect.objectContaining({ id, cmd: "early" }));
      expect(vi.getTimerCount()).toBeGreaterThan(0);
    });

    it("on: a later reader does not change the decision", async () => {
      const first = installIpcBlackBox(on);
      await first;
      expect(installIpcBlackBox(off)).toBe(first);
      vi.advanceTimersByTime(TICK_MS);
      const tick1 = readRecord().tickSeq;
      vi.advanceTimersByTime(TICK_MS);
      expect(readRecord().tickSeq).toBe(tick1 + 1);
    });
  });
});
