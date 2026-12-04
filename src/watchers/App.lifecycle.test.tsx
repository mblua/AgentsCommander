// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WatchersApp, {
  logicalGeometry,
  MOUNT_TIMEOUT_MS,
  POLL_FOCUSED_MS,
  POLL_TIMEOUT_MESSAGE,
  POLL_TIMEOUT_MS,
  POLL_UNFOCUSED_MS,
  registerAll,
  STARTUP_DEGRADED_MESSAGE,
  withDeadline,
} from "./App";
import { deferred, match, snapshot, startupBanner, transportWith } from "./App.testkit";
import { FakeTransport } from "../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../shared/testing/ui-harness";
import type { WatcherActivitySnapshot } from "../shared/types";

// A call that lands after `rendered.cleanup()` restores the test transport falls through to
// the default one, which outside Tauri is a real `WsTransport`. Under jsdom that opens a `ws`
// client and leaves an unhandled rejection. An inert stand-in keeps those late calls
// pending instead of reaching the network.
vi.mock("../shared/transport-ws", () => ({
  WsTransport: class {
    invoke(): Promise<never> {
      return new Promise<never>(() => {});
    }
    listen(): Promise<() => void> {
      return Promise.resolve(() => {});
    }
    emit(): Promise<void> {
      return Promise.resolve();
    }
    connectionState(): { state: "disconnected"; generation: number } {
      return { state: "disconnected", generation: 0 };
    }
  },
}));

/**
 * The setup sequence behind the geometry listeners.
 *
 * Registering them one at a time and keeping each unlisten in its own local means a later
 * registration that REJECTS strands the earlier one: it never reaches the component's
 * cleanup, and the window is gone with a live move handler still attached to it.
 */
describe("registering a set of listeners as one unit", () => {
  it("hands over a single release when every registration succeeds", async () => {
    const released: string[] = [];
    const release = await registerAll(
      [
        () => Promise.resolve(() => released.push("moved")),
        () => Promise.resolve(() => released.push("resized")),
      ],
      () => false
    );
    expect(release).toBeTruthy();
    release!();
    expect(released).toEqual(["moved", "resized"]);
  });

  it("releases what it already holds when a later registration rejects", async () => {
    const released: string[] = [];
    await expect(
      registerAll(
        [
          () => Promise.resolve(() => released.push("moved")),
          () => Promise.reject(new Error("the window is gone")),
        ],
        () => false
      )
    ).rejects.toThrow("the window is gone");
    expect(released).toEqual(["moved"]);
  });

  it("releases what it already holds when the window closes mid-sequence", async () => {
    const released: string[] = [];
    let closed = false;
    const release = await registerAll(
      [
        () =>
          Promise.resolve(() => released.push("moved")).finally(() => {
            closed = true;
          }),
        () => Promise.resolve(() => released.push("resized")),
      ],
      () => closed
    );
    expect(release).toBeNull();
    expect(released).toEqual(["moved"]);
  });

  it("releases a fully registered set when the window closed on the LAST await", async () => {
    const released: string[] = [];
    let closed = false;
    const release = await registerAll(
      [
        () =>
          Promise.resolve(() => released.push("moved")).finally(() => {
            closed = true;
          }),
      ],
      () => closed
    );
    expect(release).toBeNull();
    expect(released).toEqual(["moved"]);
  });
});

/**
 * The pure conversion behind the geometry the activity window persists.
 *
 * `outerPosition()` and `innerSize()` answer in PHYSICAL pixels while the window builder's
 * `position` and `inner_size` take LOGICAL ones, so writing back what was read multiplies the
 * rect by the scale factor on every save-and-reopen cycle. The defect is invisible at a scale
 * factor of 1, which is the only one a headless run ever has, so it is pinned here.
 */
describe("persisting the activity window's geometry", () => {
  it("converts a physical rect to the logical one the builder restores", () => {
    expect(logicalGeometry({ x: 300, y: 150, width: 2205, height: 1200 }, 1.5)).toEqual({
      x: 200,
      y: 100,
      width: 1470,
      height: 800,
    });
  });

  it("round-trips at 100%, where the two units coincide", () => {
    const rect = { x: 10, y: 20, width: 1470, height: 800 };
    expect(logicalGeometry(rect, 1)).toEqual(rect);
  });

  it("is stable under repeated save-and-reopen at a fractional factor", () => {
    // The reopened window reports the same physical rect the logical one asks for, so a
    // second save must produce the same numbers rather than shrink or grow them.
    const once = logicalGeometry({ x: 0, y: 0, width: 2205, height: 1200 }, 1.5);
    const twice = logicalGeometry(
      { x: 0, y: 0, width: once.width * 1.5, height: once.height * 1.5 },
      1.5
    );
    expect(twice).toEqual(once);
  });

  it("treats an impossible scale factor as 1 rather than producing Infinity", () => {
    const rect = { x: 1, y: 2, width: 3, height: 4 };
    expect(logicalGeometry(rect, 0)).toEqual(rect);
  });
});

/**
 * The bound that turns "never settles" into "settles as a failure".
 *
 * The failure `withDeadline` exists for needs a promise that never settles, which no real IPC
 * call produces on demand, so it is tested here in isolation rather than through the window.
 */
describe("bounding one activity round", () => {
  // Fake timers are required even where nothing is advanced: `vi.getTimerCount()` goes through
  // Vitest's `_checkFakeTimers()`, which throws outright when the timer APIs are not mocked.
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("resolves with the work's value and leaves no timer armed (T4)", async () => {
    expect(await withDeadline(Promise.resolve(7), 1_000, "m")).toBe(7);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("rejects with the message at the deadline and leaves no timer armed (T5)", async () => {
    const message = "the reply is not coming";
    const promise = withDeadline(new Promise<never>(() => {}), 1_000, message);
    // Attach the expectation BEFORE advancing the clock. Advancing first leaves the promise
    // rejected with nothing attached for a turn, which Vitest can report as an unhandled
    // rejection and turn into a flake in an otherwise correct test.
    const assertion = expect(promise).rejects.toThrow(new Error(message));
    await vi.advanceTimersByTimeAsync(1_000);
    await assertion;
    expect(vi.getTimerCount()).toBe(0);
  });

  it("reports a hung round within one period (T7)", () => {
    // The service level, and nothing more: a deadline at or above the period means a hung
    // round is reported later than one period after it hangs, which is the silence this issue
    // exists to end. It is NOT what stops rounds overlapping. Nothing can overlap here at any
    // value, because the chain arms the next round only inside `runPollRound`'s `finally`.
    expect(POLL_TIMEOUT_MS).toBeLessThan(POLL_FOCUSED_MS);
    // Not strict: this says only that an unfocused window must not poll MORE often than a
    // focused one. Equal cadences would be legitimate.
    expect(POLL_FOCUSED_MS).toBeLessThanOrEqual(POLL_UNFOCUSED_MS);
  });
});

/**
 * The poll chain that could die, and the window that never said so.
 *
 * The only re-arm of `pollTimer` lived inside the `.then()` of the fetch the poll had just
 * issued, so a `get_watcher_activity` that never settled ended the chain for the life of the
 * window. It was silent twice over: push events kept painting, so the table was stale rather
 * than blank, and `loadError` is only ever written from a `catch`, which a promise that never
 * settles never reaches.
 */
describe("the activity poll chain", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  /**
   * Drive the mount with microtask turns, never `waitFor`.
   *
   * `waitFor` polls on `Date.now()` and a real `setTimeout` (`ui-harness.tsx:71-92`), both of
   * which `vi.useFakeTimers()` replaces, so under fake timers it does not even time out: it
   * hangs until Vitest kills the test. Every mount await here resolves through `FakeTransport`,
   * which is `async` but never timer-based, so microtasks alone settle it.
   *
   * 200 is a margin, not a measurement. The precondition assertion at every call site is what
   * makes an undercount safe: it fails loudly instead of passing vacuously. Do not delete it,
   * and if a future change outgrows the count, raise the count rather than reaching for
   * `waitFor`. This also relies on nothing on the watchers mount path waiting on a frame --
   * `installBrowserDomStubs` stubs `requestAnimationFrame` with a real `setTimeout`, which
   * under fake timers would never run. There is no `requestAnimationFrame` in `src/watchers/`.
   *
   * Raised it from 50. Bounding all eight mount awaits adds microtask hops per step --
   * `Promise.race` attaches a `then`, `.finally()` is specified as a `then` whose handler
   * returns `Promise.resolve(x).then(...)`, and each `step` async frame adds its own -- which
   * puts the mount over the old 50 and failed T1, T2, T3 and T6 at their FIRST assertion,
   * before any timer was advanced. That is this count, not broken arming. 200 microtask turns
   * cost microseconds, so the margin is cheap.
   */
  const flushMount = async (): Promise<void> => {
    for (let i = 0; i < 200; i += 1) await Promise.resolve();
  };

  const errorBanner = (root: HTMLElement): HTMLElement | null =>
    root.querySelector<HTMLElement>('[data-ac-testid="watchers.error"]');

  /**
   * Fake timers must be installed BEFORE the render.
   *
   * `vi.useFakeTimers()` replaces the global timer functions; it does not convert timers that
   * are already armed. This window arms `pollTimer` during its own mount, so installing them
   * afterwards would leave the first period running on real time. The precedent this repo
   * already has, `ProjectPanel.restart-toast.test.tsx:211-251`, does the opposite for the same
   * underlying rule -- install fake timers before the timer under test is armed -- because
   * there the timer is armed by a click after the mount, so there is an interval to swap the
   * clock in. Here there is none. Copy the rule, not either ordering.
   *
   * `initialSessionId="s1"` is mandatory: `transportWith` registers two agent sessions, so a
   * render without it lands in "All sessions" and every round issues two calls instead of one,
   * which makes every exact call count below wrong.
   */
  const renderWithFakeClock = (fake: FakeTransport) => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    vi.useFakeTimers();
    return renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
  };

  /** Round 1 and rounds 3+ answer; round 2 is whatever the failure under test is. */
  function transportWithSecondRound(
    snap: WatcherActivitySnapshot,
    secondRound: () => unknown
  ): FakeTransport {
    const fake = transportWith(snap);
    let round = 0;
    fake.onInvoke("get_watcher_activity", () => {
      round += 1;
      return round === 2 ? secondRound() : snap;
    });
    return fake;
  }

  it("keeps polling after a fetch that never settles, and says the round failed (T1)", async () => {
    const snap = snapshot({ matches: [match()] });
    const fake = transportWithSecondRound(snap, () => new Promise<never>(() => {}));
    const rendered = renderWithFakeClock(fake);
    try {
      // 1. The mount settles. This first call is the SCOPE EFFECT's, not the poll's:
      //    `schedulePoll()` only arms a timer and issues nothing.
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);
      expect(errorBanner(rendered.root)).toBeNull();

      // 2. One period later round 2 has fired and is hung. Nothing on screen says so yet,
      //    which is exactly the state this issue reports.
      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(2);
      expect(errorBanner(rendered.root)).toBeNull();

      // 3. The deadline was armed when round 2 was ISSUED, so it expires at
      //    POLL_FOCUSED_MS + POLL_TIMEOUT_MS, which is where this lands. That arithmetic holds
      //    for any positive timeout: while round 2 is pending, the chained design has no next
      //    poll timer armed at all. It does not depend on 8s being under 10s.
      await vi.advanceTimersByTimeAsync(POLL_TIMEOUT_MS);
      expect(errorBanner(rendered.root)?.textContent).toBe(POLL_TIMEOUT_MESSAGE);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(2);

      // 4. And the chain survived it. On `f08b8241` the test never reaches this line: it
      //    fails at step 3 on the absent banner.
      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(3);

      // 5. A good round leaves no trace of the bad one.
      await flushMount();
      expect(errorBanner(rendered.root)).toBeNull();
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  it("keeps the rows it already has while a round is timing out (T2)", async () => {
    const snap = snapshot({ matches: [match()] });
    const fake = transportWithSecondRound(snap, () => new Promise<never>(() => {}));
    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      await vi.advanceTimersByTimeAsync(POLL_TIMEOUT_MS);
      expect(errorBanner(rendered.root)?.textContent).toBe(POLL_TIMEOUT_MESSAGE);

      // The banner says the list MAY be out of date, so blanking the table would destroy
      // information the user still wants. Guards against a future "clear on error".
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')
      ).toBeTruthy();
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  it("cannot paint a round that was abandoned at the deadline (T3)", async () => {
    const snap = snapshot({ matches: [match()] });
    const late = deferred<WatcherActivitySnapshot>();
    const fake = transportWithSecondRound(snap, () => late.promise);
    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      await vi.advanceTimersByTimeAsync(POLL_TIMEOUT_MS);
      expect(errorBanner(rendered.root)?.textContent).toBe(POLL_TIMEOUT_MESSAGE);

      // The ordering IS the test. Resolve while round 2 is still the newest request, so
      // `requestCounter` cannot supply the answer: a later round would have advanced it and
      // the commit guard would discard this response even if the continuation wrongly resumed.
      // With the counter unmoved, the only thing left standing between this snapshot and the
      // table is that `refresh()`'s await already threw at the deadline.
      late.resolve(snapshot({ matches: [match({ seq: 999 })] }));
      await flushMount();
      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:999"]')).toBeNull();

      // And the chain recovered regardless.
      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(3);
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  /**
   * A fixation test, not a regression one: a REJECTED round already re-armed on `f08b8241`,
   * because `refresh()` catches the rejection itself and therefore fulfils, so the old
   * `.then()` ran. Expect it to pass against the baseline. Its job is to pin that behaviour so
   * the move from `.then()` to `finally` demonstrably does not lose it.
   */
  it("re-arms after a round the backend rejects, and shows its message (T6)", async () => {
    const snap = snapshot({ matches: [match()] });
    const fake = transportWithSecondRound(snap, () => {
      throw new Error("the ring buffer is gone");
    });
    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);
      expect(errorBanner(rendered.root)).toBeNull();

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(2);
      expect(errorBanner(rendered.root)?.textContent).toBe("the ring buffer is gone");

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(3);
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });
});

/**
 * The mount that could hang before it ever armed its poll.
 *
 * `schedulePoll()` was the SOLE entry into the poll chain and it sat behind eight sequential
 * IPC awaits, none of them bounded. A single reply that never arrived left the chain unarmed,
 * and it was silent by construction: both writers of `loadError` were unreachable, because a
 * promise that never settles never rejects and `refresh()` itself was gated on the arming. The
 * window sat on "Waiting for the first sample..." for as long as it was open.
 *
 * The remedy is the poll chain's, one level up: a deadline to turn "never settles" into "settles as a
 * failure", and a `finally` to make the arming unconditional once everything pending has been
 * made to settle. Neither half works alone.
 */
describe("the watcher window mount chain", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  /**
   * The poll-chain driver, at its mount-chain count.
   *
   * Copied rather than shared because AC2 makes `flushMount()`'s turn count the ONLY permitted
   * modification inside the poll-chain block, and hoisting it to module scope would be a second
   * one. `waitFor` is still unusable here for the reason given in that block: it polls on
   * `Date.now()` and a real `setTimeout`, both of which `vi.useFakeTimers()` replaces.
   */
  const flushMount = async (): Promise<void> => {
    for (let i = 0; i < 200; i += 1) await Promise.resolve();
  };

  /**
   * Drain the zero-length deadlines the exhausted budget arms.
   *
   * Once the budget is spent, every remaining step races a `setTimeout(..., 0)` that is armed
   * only AFTER the previous step's rejection has propagated through several microtask turns.
   * The loop is what walks that chain; a single tick is not enough for more than one link.
   *
   * The tick is 1ms and not 0, which is measured rather than assumed. Vitest 4.1.5's vendored
   * fake timers do not re-scan for a timer armed during a tick, so an advance of length zero
   * cannot reach one: probed here, a `setTimeout(..., 0)` armed inside another timer's callback
   * survives `advanceTimersByTimeAsync(0)` with `getTimerCount() === 1` and fires only on
   * `advanceTimersByTimeAsync(1)`, and a three-deep promise-mediated chain of the shape this
   * mount produces drains one link under ten zero-length advances against all three under ten
   * one-millisecond ones. Ten ticks covers the seven steps that can inherit an exhausted
   * budget, and the 10ms it costs is far inside every poll-period assertion below.
   */
  const drainZeroTimers = async (): Promise<void> => {
    for (let i = 0; i < 10; i += 1) await vi.advanceTimersByTimeAsync(1);
  };

  /** Fake timers before the render, and `initialSessionId="s1"` so a round is one call. */
  const renderWithFakeClock = (fake: FakeTransport) => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    vi.useFakeTimers();
    return renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
  };

  it("arms the poll after a startup call that never settles, and asks only once (M1)", async () => {
    const fake = transportWith(snapshot());
    // Step #1. A promise that never settles is the failure this issue exists for, and no real
    // IPC call produces one on demand.
    fake.onInvoke("get_settings", () => new Promise(() => {}));
    const rendered = renderWithFakeClock(fake);
    try {
      // 1. Stuck at step #1, with nothing on screen saying so. This is the shipped behaviour
      //    the issue reports, reproduced.
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);
      expect(startupBanner(rendered.root)).toBeNull();

      // 2. Still stuck one millisecond short of the budget. This is what catches a per-await
      //    implementation at MOUNT_TIMEOUT_MS / 8, which M3 alone would let through.
      await vi.advanceTimersByTimeAsync(MOUNT_TIMEOUT_MS - 1);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);

      // 3. The budget expires. Steps #2 to #8 inherit nothing and settle through their
      //    zero-length deadlines, and the `finally` arms.
      await vi.advanceTimersByTimeAsync(1);
      await drainZeroTimers();
      await flushMount();

      // 4. And the window says so, in the exact words it paints.
      expect(startupBanner(rendered.root)?.textContent).toBe(STARTUP_DEGRADED_MESSAGE);

      // 5. `scopeSettled` was set, so the scope effect issued its first fetch.
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);

      // 6. Real data reached the view. Asserted because a window that merely LOOKS alive is
      //    the failure mode here: "warming" is what a dead window shows too.
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.empty.warming"]')
      ).toBeNull();
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.empty.unconfigured"]')
      ).toBeTruthy();

      // 7. The chain survived the degraded start.
      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(2);

      // 8. And arming did not turn one lost `get_settings` into one per period for the life of
      //    the window. Pairs with M8: this pins that the count does not grow while the command
      //    is hung, M8 that it does grow while it is healthy. Neither pin works alone.
      const before = fake.callsFor("get_watcher_activity").length;
      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS * 3);
      expect(fake.callsFor("get_watcher_activity").length).toBeGreaterThan(before);
      expect(fake.callsFor("get_settings")).toHaveLength(1);
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  it("runs the steps after a hung one instead of jumping to the end (M2)", async () => {
    const fake = transportWith(snapshot());
    // Step #6 only. The five subscriptions are not interchangeable, and a chain that skipped
    // ahead would silently lose #7 and #8 as well.
    const realListen = fake.listen.bind(fake);
    fake.listen = ((event: string, callback: (payload: never) => void) =>
      event === "session_renamed"
        ? new Promise<never>(() => {})
        : realListen(event, callback)) as FakeTransport["listen"];

    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_watchers_scope")).toHaveLength(0);

      await vi.advanceTimersByTimeAsync(MOUNT_TIMEOUT_MS);
      await drainZeroTimers();
      await flushMount();

      // Step #8 was still ISSUED. `work` is evaluated before the bound is applied, so this
      // holds whether or not its zero-budget race is won by the call, and the test
      // deliberately does not assert which side won.
      expect(fake.callsFor("get_watchers_scope")).toHaveLength(1);
      expect(startupBanner(rendered.root)?.textContent).toBe(STARTUP_DEGRADED_MESSAGE);
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  it("spends one budget across the whole chain, not one per await (M3)", async () => {
    const fake = transportWith(snapshot());
    fake.onInvoke("get_settings", () => new Promise(() => {}));
    fake.onInvoke("list_sessions", () => new Promise(() => {}));
    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);

      // ONE budget, for two hung steps. Under a per-await design at MOUNT_TIMEOUT_MS each,
      // step #7 would still be pending here and the window would still be unarmed.
      await vi.advanceTimersByTimeAsync(MOUNT_TIMEOUT_MS);
      await drainZeroTimers();
      await flushMount();

      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);
      expect(startupBanner(rendered.root)?.textContent).toBe(STARTUP_DEGRADED_MESSAGE);
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  it("keeps the mount budget between one round's allowance and one period (M4)", () => {
    // The floor is strict: the mount has eight calls to make where a poll round has one, so a
    // budget at or below one round's allowance would bound out a start that is merely slow.
    expect(MOUNT_TIMEOUT_MS).toBeGreaterThan(POLL_TIMEOUT_MS);

    // The ceiling is NOT strict, and equality is the intended value. `POLL_TIMEOUT_MS <
    // POLL_FOCUSED_MS` above is strict for a reason that does not transfer: rounds are chained,
    // so a round deadline at or above the period reports a hung round no sooner than the next
    // round would have been due. The mount has no cadence behind it -- nothing is due at
    // t=MOUNT_TIMEOUT_MS for the budget to collide with, because the first fetch is issued at
    // the arming, whenever that is. This ceiling says only how long a user may look at a
    // window that is doing nothing.
    expect(MOUNT_TIMEOUT_MS).toBeLessThanOrEqual(POLL_FOCUSED_MS);
  });

  /**
   * The test the `loadSessions`/`reloadSessions` split exists for.
   *
   * `reloadSessions` catches its own rejection and therefore FULFILS, so a mount that wrapped
   * it could not observe a rejecting `list_sessions` at all. In "All agents" that reproduces
   * the issue's exact symptom -- `scopeIds()` is `[]`, `Promise.all([])` resolves, and the
   * window paints "Waiting for the first sample..." -- with no banner of any kind.
   */
  it("raises the notice when list_sessions REJECTS, not only when it hangs (M6)", async () => {
    // `transportWith` is mandatory as the base: with a bare `new FakeTransport()`, steps #1 and
    // #8 have no handler and throw on their own, the notice would appear whatever step #7 did,
    // and this test would pass against the implementation it exists to reject. Here #1 resolves,
    // #2 to #6 register and #8 resolves, so step #7 is the ONLY possible source of the notice.
    const fake = transportWith(snapshot());
    fake.reject("list_sessions", "the session list is gone");
    // `renderWithFakeTransport`, not `renderWithFakeClock`: that helper hardcodes
    // `initialSessionId="s1"`, and this must render WITHOUT one so the scope is "All agents".
    // No fake timers either, because the rejection is immediate.
    const rendered = renderWithFakeTransport(() => <WatchersApp />, fake);
    try {
      await waitFor(() => expect(startupBanner(rendered.root)).toBeTruthy());
      expect(startupBanner(rendered.root)?.textContent).toBe(STARTUP_DEGRADED_MESSAGE);

      // The warming state may legitimately be up: with no session list there is no scope, so
      // there is nothing to fetch. What must not happen is the window being SILENT about it,
      // so the assertion is the notice rather than the absence of warming.
      expect(startupBanner(rendered.root)).toBeTruthy();
    } finally {
      rendered.cleanup();
    }
  });

  it("unlistens a subscription abandoned at the budget that answers late (M7)", async () => {
    const fake = transportWith(snapshot());
    const late = deferred<() => void>();
    const realListen = fake.listen.bind(fake);
    fake.listen = ((event: string, callback: (payload: never) => void) =>
      event === "session_created"
        ? late.promise
        : realListen(event, callback)) as FakeTransport["listen"];

    const rendered = renderWithFakeClock(fake);
    const unlisten = vi.fn();
    try {
      await flushMount();
      await vi.advanceTimersByTimeAsync(MOUNT_TIMEOUT_MS);
      await drainZeroTimers();
      await flushMount();
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);

      rendered.cleanup();

      // The reply lands after the window is gone. `register`'s continuation sees `disposed`,
      // unlistens on the spot and throws the sentinel, which the race's still-attached handler
      // absorbs instead of letting it escape as an unhandled rejection.
      late.resolve(unlisten);
      await flushMount();
      expect(unlisten).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });

  /**
   * A fixation test, not a regression one: it passes against the baseline, and is excluded from
   * AC1 for that reason.
   *
   * Its target is not the defect but a wrong FIX for it. An implementer who deletes the poll's
   * settings refresh instead of routing it through the single-flight passes every other test
   * here while silently losing the behaviour `runPollRound` documents, where a watcher saved in
   * the Settings modal appears without reopening the window. Pairs with M1 step 8: that one
   * pins that the count does not grow while `get_settings` is hung, which a deleted refresh
   * also satisfies; this one pins that it does grow while it is healthy, which an unguarded
   * refresh also satisfies. Only together do they pin "guarded, and still there".
   */
  it("still refreshes the settings every period on a healthy window (M8)", async () => {
    const fake = transportWith(snapshot());
    const rendered = renderWithFakeClock(fake);
    try {
      await flushMount();
      expect(fake.callsFor("get_settings")).toHaveLength(1);

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      await flushMount();
      expect(fake.callsFor("get_settings")).toHaveLength(2);

      await vi.advanceTimersByTimeAsync(POLL_FOCUSED_MS);
      await flushMount();
      expect(fake.callsFor("get_settings")).toHaveLength(3);

      // And a healthy start paints nothing new.
      expect(startupBanner(rendered.root)).toBeNull();
    } finally {
      rendered.cleanup();
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });
});
