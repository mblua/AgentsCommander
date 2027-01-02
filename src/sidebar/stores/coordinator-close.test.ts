// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __setTransportForTests } from "../../shared/ipc";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { session } from "../../shared/testing/ui-harness";
import { toastStore } from "../../shared/stores/toasts";
import { projectStore } from "./project";
import { sessionsStore } from "./sessions";
import {
  requestCoordinatorClose,
  requestCoordinatorCloseById,
  requestCoordinatorResetCleanClose,
  requestInactiveCoordinatorResetCleanClose,
  confirmPendingCoordinatorClose,
  pendingCoordinatorClose,
  setPendingCoordinatorClose,
  isResetCleanCloseInFlight,
  isInactiveResetCleanCloseInFlight,
  registerCoordinatorCloseModalHost,
  __resetCoordinatorCloseInFlightForTests,
  __resetCoordinatorCloseModalHostForTests,
  type InactiveCoordinatorResetTarget,
} from "./coordinator-close";

// The single by-id helper funnels all three close paths (ProjectPanel
// "X", SessionItem, keyboard shortcut). A non-coordinator is a plain destroy; a
// coordinator goes through close_coordinator and opens the busy-confirm modal
// (the module-level pendingCoordinatorClose signal) when the backend refuses.

const COORD_NAME = "wg-2-dev-team/dev-webpage-ui";

describe("coordinator-close helper", () => {
  let fake: FakeTransport;
  let restoreTransport: () => void;
  // Tests that expect the confirm modal must register a host (a window with a
  // mounted ProjectPanel); dispose it in afterEach so the ref-count resets.
  let disposeModalHost: (() => void) | null = null;

  beforeEach(() => {
    fake = new FakeTransport();
    restoreTransport = __setTransportForTests(fake);
    sessionsStore.setSessions([]);
    setPendingCoordinatorClose(null);
    __resetCoordinatorCloseInFlightForTests();
    toastStore.clear();
    disposeModalHost = null;
    // Deterministic host==0 precondition regardless of test order/shuffle.
    __resetCoordinatorCloseModalHostForTests();
  });

  afterEach(() => {
    disposeModalHost?.();
    disposeModalHost = null;
    restoreTransport();
    sessionsStore.setSessions([]);
    setPendingCoordinatorClose(null);
    __resetCoordinatorCloseInFlightForTests();
    __resetCoordinatorCloseModalHostForTests();
    toastStore.clear();
    vi.restoreAllMocks();
  });

  it(
    "routes a non-coordinator close straight to destroy_session (no close_coordinator, no modal)",
    async () => {
      const s = session({ id: "s-plain", isCoordinator: false });
      sessionsStore.setSessions([s]);
      fake.resolve("destroy_session", undefined);

      await requestCoordinatorClose(s);

      expect(fake.callsFor("destroy_session").map((c) => c.args))
        .toEqual([{ id: "s-plain" }]);
      expect(fake.callsFor("close_coordinator")).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
    }
  );

  it(
    "closes an idle coordinator directly (close_coordinator confirmed:false -> closed:true, no modal)",
    async () => {
      const s = session({ id: "s-coord", name: COORD_NAME, isCoordinator: true });
      sessionsStore.setSessions([s]);
      fake.resolve("close_coordinator", { closed: true, workingCount: 0 });

      await requestCoordinatorClose(s);

      const calls = fake.callsFor("close_coordinator");
      expect(calls).toHaveLength(1);
      expect(calls[0].args).toEqual({ id: "s-coord", confirmed: false });
      expect(fake.callsFor("destroy_session")).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
    }
  );

  it(
    "opens the confirmation modal (named from the session) when the backend reports working members",
    async () => {
      disposeModalHost =
        registerCoordinatorCloseModalHost(); // a window with the modal host
      const s = session({ id: "s-coord", name: COORD_NAME, isCoordinator: true });
      sessionsStore.setSessions([s]);
      fake.resolve("close_coordinator", { closed: false, workingCount: 3 });

      await requestCoordinatorClose(s);

      const pending = pendingCoordinatorClose();
      expect(pending).not.toBeNull();
      expect(pending!.sessionId).toBe("s-coord");
      expect(pending!.name).toBe(COORD_NAME);
      expect(pending!.workingCount).toBe(3);
    }
  );

  it("confirm calls close_coordinator(confirmed:true) and clears the modal", async () => {
    setPendingCoordinatorClose({ sessionId: "s-coord", name: "x", workingCount: 2 });
    fake.resolve("close_coordinator", { closed: true, workingCount: 0 });

    await confirmPendingCoordinatorClose();

    const calls = fake.callsFor("close_coordinator");
    expect(calls).toHaveLength(1);
    expect(calls[0].args).toEqual({ id: "s-coord", confirmed: true });
    expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(0);
    expect(pendingCoordinatorClose()).toBeNull();
  });

  it("cancel (clearing the pending signal) destroys nothing and invokes no command", async () => {
    setPendingCoordinatorClose({ sessionId: "s-coord", name: "x", workingCount: 2 });
    setPendingCoordinatorClose(null);

    expect(pendingCoordinatorClose()).toBeNull();
    expect(fake.callsFor("close_coordinator")).toHaveLength(0);
    expect(fake.callsFor("destroy_session")).toHaveLength(0);
  });

  it("by-id with an unknown id still routes through close_coordinator and falls back to 'this orchestrator'", async () => {
    disposeModalHost = registerCoordinatorCloseModalHost(); // sidebar/web window
    // No session in the store for this id -> the helper cannot short-circuit to a
    // plain destroy; it lets the backend self-route. The modal name falls back to
    // the generic label (the id-only keyboard-shortcut path).
    fake.resolve("close_coordinator", { closed: false, workingCount: 1 });

    await requestCoordinatorCloseById("ghost-id");

    const calls = fake.callsFor("close_coordinator");
    expect(calls).toHaveLength(1);
    expect(calls[0].args).toEqual({ id: "ghost-id", confirmed: false });
    expect(pendingCoordinatorClose()?.name).toBe("this orchestrator");
  });

  it("falls back to a plain destroy (no modal, no cascade) on closed:false when NO modal host is mounted", async () => {
    // The detached terminal webview: registerShortcuts runs but no ProjectPanel
    // hosts the confirm modal. A busy coordinator close must NOT silently no-op —
    // it falls back to destroying JUST the coordinator.
    const s = session({ id: "s-coord", name: COORD_NAME, isCoordinator: true });
    sessionsStore.setSessions([s]);
    fake.resolve("close_coordinator", { closed: false, workingCount: 2 });
    fake.resolve("destroy_session", undefined);

    await requestCoordinatorCloseById("s-coord");

    // close_coordinator(confirmed:false) was attempted, came back closed:false,
    // then the helper fell back to destroy_session(id) — no pending modal.
    expect(fake.callsFor("close_coordinator")).toEqual([
      { cmd: "close_coordinator", args: { id: "s-coord", confirmed: false } },
    ]);
    expect(fake.callsFor("destroy_session").map((c) => c.args)).toEqual([{ id: "s-coord" }]);
    expect(pendingCoordinatorClose()).toBeNull();
  });

  it("catches a direct non-coordinator destroy failure exactly once", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const s = session({ id: "s-plain", isCoordinator: false });
    fake.reject("destroy_session", "destroy-failed");

    await requestCoordinatorClose(s);

    expect(fake.callsFor("destroy_session")).toHaveLength(1);
    expect(fake.callsFor("close_coordinator")).toHaveLength(0);
    expect(error).toHaveBeenCalledOnce();
    expect(pendingCoordinatorClose()).toBeNull();
  });

  it(
    "catches an initial coordinator close failure without opening a modal or dispatching again",
    async () => {
      const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
      const s = session({ id: "s-coord", isCoordinator: true });
      sessionsStore.setSessions([s]);
      fake.reject("close_coordinator", "close-failed");

      await requestCoordinatorClose(s);

      expect(fake.callsFor("close_coordinator")).toHaveLength(1);
      expect(fake.callsFor("destroy_session")).toHaveLength(0);
      expect(error).toHaveBeenCalledOnce();
      expect(pendingCoordinatorClose()).toBeNull();
    }
  );

  it("consumes a confirmed cascade before catching its failure", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    setPendingCoordinatorClose({ sessionId: "s-coord", name: "x", workingCount: 2 });
    fake.reject("close_coordinator", "cascade-failed");

    await confirmPendingCoordinatorClose();

    expect(fake.callsFor("close_coordinator")).toHaveLength(1);
    expect(error).toHaveBeenCalledOnce();
    expect(pendingCoordinatorClose()).toBeNull();
  });

  describe("Reset - Clean - Close", () => {
    const WG_PATH = String.raw`C:\Project\.ac\room-10-dev-team`;
    const coord = (overrides: Partial<ReturnType<typeof session>> = {}) =>
      session({
        id: "s-rcc",
        name: COORD_NAME,
        isCoordinator: true,
        isRootAgent: false,
        ...overrides,
      });

    function deferredOutcome() {
      let resolve!: (value: unknown) => void;
      let reject!: (reason: unknown) => void;
      const promise = new Promise((res, rej) => {
        resolve = res;
        reject = rej;
      });
      return { promise, resolve, reject };
    }

    it("closes an idle coordinator, refreshes task snapshot, and emits no toasts", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: null,
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(fake.callsFor("reset_clean_close_coordinator").map((c) => c.args)).toEqual([
        { id: "s-rcc", confirmed: false },
      ]);
      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
      expect(isResetCleanCloseInFlight("s-rcc")).toBe(false);
    });

    it("opens mode-tagged modal on busy response without refreshing snapshot", async () => {
      disposeModalHost = registerCoordinatorCloseModalHost();
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator", {
        closed: false,
        workingCount: 2,
        taskCleaned: false,
        taskError: null,
        clocksWarning: null,
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(pendingCoordinatorClose()).toEqual({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 2,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(0);
    });

    it("canceling the busy modal invokes zero confirmed or destroy calls", () => {
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 2,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      setPendingCoordinatorClose(null);

      expect(pendingCoordinatorClose()).toBeNull();
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(0);
      expect(fake.callsFor("close_coordinator")).toHaveLength(0);
      expect(fake.callsFor("destroy_session")).toHaveLength(0);
    });

    it("confirming the busy modal invokes confirmed:true and refreshes snapshot", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 2,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: null,
      });

      await confirmPendingCoordinatorClose();

      expect(pendingCoordinatorClose()).toBeNull();
      expect(fake.callsFor("reset_clean_close_coordinator").map((c) => c.args)).toEqual([
        { id: "s-rcc", confirmed: true },
      ]);
      expect(fake.callsFor("close_coordinator")).toHaveLength(0);
      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(0);
    });

    it("surfaces an error toast when a confirmed call still returns closed:false", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 1,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      fake.resolve("reset_clean_close_coordinator", {
        closed: false,
        workingCount: 1,
        taskCleaned: false,
        taskError: null,
        clocksWarning: null,
      });

      await confirmPendingCoordinatorClose();

      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toBe("Reset - Clean - Close did not complete.");
    });

    it("blocks duplicate initial and confirmed invokes while a request is in flight", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      const first = deferredOutcome();
      fake.onInvoke("reset_clean_close_coordinator", () => first.promise);

      const p1 = requestCoordinatorResetCleanClose(coord(), WG_PATH);
      expect(isResetCleanCloseInFlight("s-rcc")).toBe(true);
      await requestCoordinatorResetCleanClose(coord(), WG_PATH);
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(1);

      first.resolve({
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: null,
      });
      await p1;
      expect(isResetCleanCloseInFlight("s-rcc")).toBe(false);

      // After settlement, a subsequent invoke succeeds; concurrent confirm is guarded too.
      const second = deferredOutcome();
      fake.onInvoke("reset_clean_close_coordinator", () => second.promise);
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 1,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      const c1 = confirmPendingCoordinatorClose();
      expect(isResetCleanCloseInFlight("s-rcc")).toBe(true);
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 1,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      await confirmPendingCoordinatorClose();
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(2);

      second.resolve({
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: null,
      });
      await c1;
      expect(isResetCleanCloseInFlight("s-rcc")).toBe(false);
      expect(refresh).toHaveBeenCalledTimes(2);
    });

    it("refuses silent destroy and toasts error when busy without a modal host", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator", {
        closed: false,
        workingCount: 2,
        taskCleaned: false,
        taskError: null,
        clocksWarning: null,
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(fake.callsFor("destroy_session")).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toBe(
        "Cannot confirm Reset - Clean - Close while team agents are still working.",
      );
    });

    it("toasts error with retry guidance on uncommitted task clean failure", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: false,
        taskError: "conflict",
        clocksWarning: null,
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("conflict");
      expect(toastStore.items[0].message).toContain("Clear task title");
    });

    it("toasts warning without retry guidance on committed task publish failure", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      const publishErr =
        "task mutation already committed; event delivery failed: offline; do not repeat Clean";
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: publishErr,
        clocksWarning: null,
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain(publishErr);
      expect(toastStore.items[0].message).not.toContain("Clear task title");
    });

    it("toasts warning when saving coordinator clocks reports a warning", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: "io error",
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain("io error");
    });

    it("toasts error and clears in-flight on initial and confirmed IPC rejection", async () => {
      const errSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
      fake.reject("reset_clean_close_coordinator", "disk offline");

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(isResetCleanCloseInFlight("s-rcc")).toBe(false);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("disk offline");

      toastStore.clear();
      setPendingCoordinatorClose({
        sessionId: "s-rcc",
        name: COORD_NAME,
        workingCount: 1,
        mode: "reset-clean-close",
        workgroupPath: WG_PATH,
      });
      fake.onInvoke("reset_clean_close_coordinator", () => {
        throw new Error("confirm boom");
      });

      await confirmPendingCoordinatorClose();

      expect(isResetCleanCloseInFlight("s-rcc")).toBe(false);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("confirm boom");
      expect(errSpy).toHaveBeenCalledTimes(2);
    });

    it("ignores non-coordinator and root-agent sessions without invoking IPC", async () => {
      await requestCoordinatorResetCleanClose(coord({ isCoordinator: false }), WG_PATH);
      await requestCoordinatorResetCleanClose(coord({ isRootAgent: true }), WG_PATH);

      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(0);
      expect(toastStore.items).toHaveLength(0);
    });

    it("logs refreshTaskSnapshot errors without masking backend outcome warnings", async () => {
      const errSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
      vi.spyOn(projectStore, "refreshTaskSnapshot").mockRejectedValue(new Error("snap fail"));
      fake.resolve("reset_clean_close_coordinator", {
        closed: true,
        workingCount: 0,
        taskCleaned: true,
        taskError: null,
        clocksWarning: "clock warn",
      });

      await requestCoordinatorResetCleanClose(coord(), WG_PATH);

      expect(errSpy).toHaveBeenCalledOnce();
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain("clock warn");
    });
  });

  describe("Inactive Reset - Clean - Close", () => {
    const WG_PATH = String.raw`C:\Project\.ac\room-10-dev-team`;
    const REPLICA_PATH = String.raw`${WG_PATH}\__agent_dev-webpage-ui`;
    const REPLICA_VARIANT = "c:/project/.ac/room-10-dev-team/__agent_dev-webpage-ui/";
    const target = (
      overrides: Partial<InactiveCoordinatorResetTarget> = {},
    ): InactiveCoordinatorResetTarget => ({
      replicaPath: REPLICA_PATH,
      workgroupPath: WG_PATH,
      name: COORD_NAME,
      isCoordinator: true,
      ...overrides,
    });
    const okOutcome = (overrides: Record<string, unknown> = {}) => ({
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: null,
      clocksWarning: null,
      ...overrides,
    });
    const pendingBusy = (overrides: Record<string, unknown> = {}) => ({
      name: COORD_NAME,
      workingCount: 2,
      mode: "reset-clean-close" as const,
      workgroupPath: WG_PATH,
      replicaPath: REPLICA_PATH,
      ...overrides,
    });

    function createDeferred() {
      let resolve!: (value: unknown) => void;
      const promise = new Promise((res) => {
        resolve = res;
      });
      return { promise, resolve };
    }

    it("resets and cleans an inactive orchestrator on the cold happy path", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve("reset_clean_close_coordinator_at", okOutcome());

      await requestInactiveCoordinatorResetCleanClose(target());

      expect(fake.callsFor("reset_clean_close_coordinator_at").map((c) => c.args)).toEqual([
        { replicaPath: REPLICA_PATH, confirmed: false },
      ]);
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(0);
      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(false);
    });

    it("handles busy modal open, cancel, confirm, and confirmed closed:false", async () => {
      disposeModalHost = registerCoordinatorCloseModalHost();
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ closed: false, workingCount: 2, taskCleaned: false }),
      );

      await requestInactiveCoordinatorResetCleanClose(target());

      expect(pendingCoordinatorClose()).toEqual(pendingBusy());
      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(0);

      // Cancel clears the modal with zero confirmed or destroy invokes.
      setPendingCoordinatorClose(null);
      expect(pendingCoordinatorClose()).toBeNull();
      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1);
      expect(fake.callsFor("close_coordinator")).toHaveLength(0);
      expect(fake.callsFor("destroy_session")).toHaveLength(0);

      // Confirm invokes coordinatorAt with confirmed:true and refreshes snapshot.
      setPendingCoordinatorClose(pendingBusy());
      fake.resolve("reset_clean_close_coordinator_at", okOutcome());

      await confirmPendingCoordinatorClose();

      expect(pendingCoordinatorClose()).toBeNull();
      expect(
        fake.callsFor("reset_clean_close_coordinator_at").filter((c) => c.args.confirmed === true),
      ).toEqual([
        {
          cmd: "reset_clean_close_coordinator_at",
          args: { replicaPath: REPLICA_PATH, confirmed: true },
        },
      ]);
      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(0);

      // Confirmed closed:false emits an error toast and skips snapshot refresh.
      refresh.mockClear();
      setPendingCoordinatorClose(pendingBusy({ workingCount: 1 }));
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ closed: false, workingCount: 1, taskCleaned: false }),
      );

      await confirmPendingCoordinatorClose();

      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toBe("Reset - Clean - Close did not complete.");
    });

    it("refuses silent destroy and toasts error when busy without a modal host", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ closed: false, workingCount: 3, taskCleaned: false }),
      );

      await requestInactiveCoordinatorResetCleanClose(target());

      expect(fake.callsFor("destroy_session")).toHaveLength(0);
      expect(pendingCoordinatorClose()).toBeNull();
      expect(refresh).not.toHaveBeenCalled();
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toBe(
        "Cannot confirm Reset - Clean - Close while team agents are still working.",
      );
    });

    it("ignores non-coordinator and empty replicaPath targets without IPC calls", async () => {
      await requestInactiveCoordinatorResetCleanClose(target({ isCoordinator: false }));
      await requestInactiveCoordinatorResetCleanClose(target({ replicaPath: "" }));

      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(0);
      expect(toastStore.items).toHaveLength(0);
    });

    it("normalizes path variants and cross-locks active and inactive in-flight calls", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);
      const first = createDeferred();
      fake.onInvoke("reset_clean_close_coordinator_at", () => first.promise);

      const p1 = requestInactiveCoordinatorResetCleanClose(target());
      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(true);
      expect(isInactiveResetCleanCloseInFlight(REPLICA_VARIANT)).toBe(true);

      // Duplicate inactive invoke with Windows case/slash variant is suppressed.
      await requestInactiveCoordinatorResetCleanClose(target({ replicaPath: REPLICA_VARIANT }));
      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1);

      // Concurrent confirmed modal invoke for variant path is also suppressed.
      setPendingCoordinatorClose(pendingBusy({ replicaPath: REPLICA_VARIANT }));
      await confirmPendingCoordinatorClose();
      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1);
      setPendingCoordinatorClose(null);

      first.resolve(okOutcome());
      await p1;
      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(false);
      expect(isInactiveResetCleanCloseInFlight(REPLICA_VARIANT)).toBe(false);

      // Active in-flight call locks its normalized workingDirectory for inactive checks too.
      const second = createDeferred();
      fake.onInvoke("reset_clean_close_coordinator", () => second.promise);
      const activeCoord = session({
        id: "s-active-cross",
        name: COORD_NAME,
        workingDirectory: REPLICA_PATH,
        isCoordinator: true,
        isRootAgent: false,
      });

      const p2 = requestCoordinatorResetCleanClose(activeCoord, WG_PATH);
      expect(isResetCleanCloseInFlight("s-active-cross")).toBe(true);
      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(true);
      expect(isInactiveResetCleanCloseInFlight(REPLICA_VARIANT)).toBe(true);

      await requestInactiveCoordinatorResetCleanClose(target({ replicaPath: REPLICA_VARIANT }));
      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1);

      second.resolve(okOutcome());
      await p2;
      expect(isResetCleanCloseInFlight("s-active-cross")).toBe(false);
      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(false);
      expect(refresh).toHaveBeenCalledTimes(2);
    });

    it("surfaces task clean errors, publish warnings, and clock warnings via toasts", async () => {
      const refresh = vi.spyOn(projectStore, "refreshTaskSnapshot").mockResolvedValue(undefined);

      // Uncommitted task clean failure -> error toast with retry guidance.
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ taskCleaned: false, taskError: "conflict" }),
      );
      await requestInactiveCoordinatorResetCleanClose(target());
      expect(refresh).toHaveBeenCalledWith(WG_PATH);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("conflict");
      expect(toastStore.items[0].message).toContain("Clear task title");

      // Committed publish failure -> warning toast without retry guidance.
      toastStore.clear();
      const publishErr = "task mutation already committed; event delivery failed";
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ taskCleaned: true, taskError: publishErr }),
      );
      await requestInactiveCoordinatorResetCleanClose(target());
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain(publishErr);
      expect(toastStore.items[0].message).not.toContain("Clear task title");

      // Clocks warning -> warning toast.
      toastStore.clear();
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ clocksWarning: "io error" }),
      );
      await requestInactiveCoordinatorResetCleanClose(target());
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain("io error");
    });

    it(
      "clears in-flight on initial/confirmed rejection and survives refresh failures",
      async () => {
      const errSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
      fake.reject("reset_clean_close_coordinator_at", "replica missing");

      await requestInactiveCoordinatorResetCleanClose(target());

      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(false);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("replica missing");

      toastStore.clear();
      setPendingCoordinatorClose(pendingBusy({ workingCount: 1 }));
      fake.onInvoke("reset_clean_close_coordinator_at", () => {
        throw new Error("confirm at boom");
      });

      await confirmPendingCoordinatorClose();

      expect(isInactiveResetCleanCloseInFlight(REPLICA_PATH)).toBe(false);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("confirm at boom");

      // refreshTaskSnapshot failure does not mask backend outcome warnings.
      toastStore.clear();
      vi.spyOn(projectStore, "refreshTaskSnapshot").mockRejectedValue(new Error("snap fail"));
      fake.resolve(
        "reset_clean_close_coordinator_at",
        okOutcome({ clocksWarning: "clock warn" }),
      );

      await requestInactiveCoordinatorResetCleanClose(target());

      expect(errSpy).toHaveBeenCalledTimes(3);
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain("clock warn");
    });
  });
});
