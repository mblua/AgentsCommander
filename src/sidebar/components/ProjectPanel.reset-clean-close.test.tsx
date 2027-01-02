// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ProjectPanel from "./ProjectPanel";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  contextMenu,
  discovery,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import { toastStore } from "../../shared/stores/toasts";
import {
  setPendingCoordinatorClose,
  __resetCoordinatorCloseInFlightForTests,
  __resetCoordinatorCloseModalHostForTests,
} from "../stores/coordinator-close";
import type { Session } from "../../shared/types";

const WORKSPACE = String.raw`C:\Workspace`;
const ROOM_ROOT = String.raw`${WORKSPACE}\.ac\room-9-ops`;
const ORCH_DIR = String.raw`${ROOM_ROOT}\__agent_orchestrator`;
const WORKER_DIR = String.raw`${ROOM_ROOT}\__agent_worker`;
const ORCH_ROW_ID =
  "replica.row.quick.C-Workspace-.ac-room-9-ops-__agent_orchestrator";
const WORKER_ROW_ID =
  "replica.row.workgroups.C-Workspace-.ac-room-9-ops-__agent_worker";
const ORCH_SESSION_ID = "orch-9";
const WORKER_SESSION_ID = "worker-9";
const RESET_TEST_ID = `replica.${ORCH_SESSION_ID}.menu.resetCleanClose`;
const INACTIVE_PART = "C-Workspace-.ac-room-9-ops-__agent_orchestrator";
const INACTIVE_RESET_TEST_ID = `replica.inactive.${INACTIVE_PART}.menu.resetCleanClose`;
const INACTIVE_CLEAR_TEST_ID = `replica.inactive.${INACTIVE_PART}.menu.clearTaskTitle`;
const INACTIVE_WORKER_RESET_TEST_ID =
  "replica.inactive.C-Workspace-.ac-room-9-ops-__agent_worker.menu.resetCleanClose";

const settleTick = () => new Promise((resolve) => setTimeout(resolve, 0));
const queryId = (id: string) =>
  document.querySelector<HTMLElement>(`[data-ac-testid="${id}"]`);
const openMenuEl = () =>
  document.querySelector<HTMLElement>(".session-context-menu");
const menuLabels = (menuEl: HTMLElement) =>
  Array.from(menuEl.querySelectorAll("button")).map((b) =>
    (b.textContent ?? "").replace(/^[^\p{L}\p{N}]+/u, "").replace(/\s+/g, " ").trim(),
  );
const rccOutcome = (overrides: Record<string, unknown> = {}) => ({
  closed: true,
  workingCount: 0,
  taskCleaned: true,
  taskError: null,
  clocksWarning: null,
  ...overrides,
});

function resetAllState(): void {
  resetUiStoresForTests();
  setPendingCoordinatorClose(null);
  __resetCoordinatorCloseInFlightForTests();
  __resetCoordinatorCloseModalHostForTests();
  toastStore.clear();
}

describe("ProjectPanel Reset - Clean - Close menu item", () => {
  let restoreDom: (() => void) | null = null;
  let mounted: ReturnType<typeof renderWithFakeTransport> | null = null;

  beforeEach(() => {
    restoreDom = installBrowserDomStubs();
    resetAllState();
  });

  afterEach(() => {
    mounted?.cleanup();
    mounted = null;
    restoreDom?.();
    restoreDom = null;
    resetAllState();
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  interface MountOptions {
    orchSession?: Partial<Session> | null;
    workerSession?: Partial<Session> | null;
    taskTitle?: string | null;
  }

  async function mountPanel(opts: MountOptions = {}): Promise<FakeTransport> {
    const taskTitle = opts.taskTitle === undefined ? "Active task" : opts.taskTitle;
    const fake = new FakeTransport();
    const disc = discovery({
      workgroups: [
        {
          name: "room-9-ops",
          path: ROOM_ROOT,
          task: taskTitle === "Clean" ? null : "body",
          taskTitle,
          agents: [
            {
              name: "orchestrator",
              path: ORCH_DIR,
              identityPath: "../../_agent_orchestrator",
              repoPaths: [],
              isCoordinator: true,
            },
            {
              name: "worker",
              path: WORKER_DIR,
              identityPath: "../../_agent_worker",
              repoPaths: [],
              isCoordinator: false,
            },
          ],
        },
      ],
    });
    fake.resolve("new_project", { path: WORKSPACE, registered: true, created: false });
    fake.resolve("discover_project", { ...disc, teams: [] });
    fake.resolve("get_settings", baseSettings());
    fake.resolve("co_managed_get", { enabled: false });
    fake.resolve("co_managed_effective_state", { active: false, offReason: null });
    fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({
      workgroupRoot: String(workgroupRoot),
      task: taskTitle === "Clean" ? null : "body",
      taskTitle,
      description: taskTitle === "Clean" ? "" : "body",
      status: null,
      revision: "topic:1",
      statusRecord: null,
      tailIncomplete: false,
    }));

    const activeSessions: Session[] = [];
    if (opts.orchSession !== null) {
      activeSessions.push(
        session({
          id: ORCH_SESSION_ID,
          name: "room-9-ops/orchestrator",
          workingDirectory: ORCH_DIR,
          status: "running",
          isCoordinator: true,
          isRootAgent: false,
          ...opts.orchSession,
        }),
      );
    }
    if (opts.workerSession !== null) {
      activeSessions.push(
        session({
          id: WORKER_SESSION_ID,
          name: "room-9-ops/worker",
          workingDirectory: WORKER_DIR,
          status: "running",
          isCoordinator: false,
          isRootAgent: false,
          ...opts.workerSession,
        }),
      );
    }
    sessionsStore.setSessions(activeSessions);
    mounted = renderWithFakeTransport(() => <ProjectPanel />, fake);
    await projectStore.createAndLoad(WORKSPACE);
    await waitFor(() => expect(queryId(ORCH_ROW_ID)).not.toBeNull());
    return fake;
  }

  async function openRowMenu(rowTestId: string): Promise<HTMLElement> {
    contextMenu(queryId(rowTestId)!);
    await waitFor(() => expect(openMenuEl()).not.toBeNull());
    await settleTick();
    return openMenuEl()!;
  }

  it("places Reset - Clean - Close 3rd in live coordinator menu with no trailing separator",
    async () => {
    await mountPanel();
    const menuEl = await openRowMenu(ORCH_ROW_ID);
    const btn = queryId(RESET_TEST_ID) as HTMLButtonElement | null;
    expect(btn).not.toBeNull();
    expect(btn!.textContent).toContain("Reset - Clean - Close");
    expect(btn!.getAttribute("data-ac-role")).toBe("menuitem");
    expect(btn!.classList.contains("context-option-danger")).toBe(true);
    expect(btn!.previousElementSibling?.classList.contains("context-separator")).toBe(false);
    const buttons = Array.from(menuEl.querySelectorAll("button"));
    expect(buttons.indexOf(btn!)).toBe(2);
    expect(menuLabels(menuEl).slice(0, 4)).toEqual([
      "Restart Session",
      "Coding Agent",
      "Reset - Clean - Close",
      "Open Replica's Folder",
    ]);
    const clearBtn = queryId(`replica.${ORCH_SESSION_ID}.menu.clearTaskTitle`);
    expect(clearBtn).not.toBeNull();
    expect(clearBtn!.nextElementSibling).toBeNull();
  });

  it("places Reset - Clean - Close 3rd on exited (red) coordinator rows and invokes IPC",
    async () => {
    const fake = await mountPanel({ orchSession: { status: { exited: 0 } } });
    fake.resolve("reset_clean_close_coordinator", rccOutcome());
    const menuEl = await openRowMenu(ORCH_ROW_ID);
    const btn = queryId(RESET_TEST_ID) as HTMLButtonElement | null;
    expect(btn).not.toBeNull();
    expect(Array.from(menuEl.querySelectorAll("button")).indexOf(btn!)).toBe(2);
    expect(menuLabels(menuEl).slice(0, 4)).toEqual([
      "Restart Session",
      "Coding Agent",
      "Reset - Clean - Close",
      "Open Replica's Folder",
    ]);
    click(btn!);
    await waitFor(() =>
      expect(fake.callsFor("reset_clean_close_coordinator")).toEqual([
        { cmd: "reset_clean_close_coordinator", args: { id: ORCH_SESSION_ID, confirmed: false } },
      ]),
    );
  });

  it(
    "hides the option for active/inactive workers, non-coord sessions, and Root Agent",
    async () => {
    // 1. Active non-coordinator worker row.
    await mountPanel();
    await openRowMenu(WORKER_ROW_ID);
    expect(queryId(`replica.${WORKER_SESSION_ID}.menu.resetCleanClose`)).toBeNull();
    expect(openMenuEl()!.textContent).not.toContain("Reset - Clean - Close");

    // 2. Coordinator replica whose live session has isCoordinator: false.
    mounted?.cleanup();
    resetAllState();
    await mountPanel({ orchSession: { isCoordinator: false } });
    await openRowMenu(ORCH_ROW_ID);
    expect(queryId(RESET_TEST_ID)).toBeNull();

    // 3. Inactive (gray) worker row (no sessions).
    mounted?.cleanup();
    resetAllState();
    await mountPanel({ orchSession: null, workerSession: null });
    await openRowMenu(WORKER_ROW_ID);
    expect(queryId(INACTIVE_WORKER_RESET_TEST_ID)).toBeNull();
    expect(openMenuEl()!.textContent).not.toContain("Reset - Clean - Close");

    // 4. Root Agent session.
    mounted?.cleanup();
    resetAllState();
    await mountPanel({ orchSession: { isRootAgent: true } });
    await openRowMenu(ORCH_ROW_ID);
    expect(queryId(RESET_TEST_ID)).toBeNull();
  });

  it("stays enabled when TASK.md is already Clean while Clear task title is disabled", async () => {
    const fake = await mountPanel({ taskTitle: "Clean" });
    fake.resolve("reset_clean_close_coordinator", {
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: null,
      clocksWarning: null,
    });
    await openRowMenu(ORCH_ROW_ID);
    const clearBtn = queryId(
      `replica.${ORCH_SESSION_ID}.menu.clearTaskTitle`,
    ) as HTMLButtonElement | null;
    const resetBtn = queryId(RESET_TEST_ID) as HTMLButtonElement | null;
    expect(clearBtn?.disabled).toBe(true);
    expect(resetBtn?.disabled).toBe(false);
    click(resetBtn!);
    await waitFor(() =>
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(1),
    );
  });

  it("closes the menu immediately on click, awaits IPC, and refreshes task snapshot", async () => {
    const fake = await mountPanel();
    let release!: (val: unknown) => void;
    fake.onInvoke(
      "reset_clean_close_coordinator",
      () => new Promise((res) => { release = res; }),
    );
    await openRowMenu(ORCH_ROW_ID);
    const beforeRefreshCount = fake.callsFor("task_get_snapshot_at").length;
    click(queryId(RESET_TEST_ID)!);
    // Menu closes synchronously before IPC resolves.
    expect(openMenuEl()).toBeNull();
    await waitFor(() =>
      expect(fake.callsFor("reset_clean_close_coordinator")).toEqual([
        { cmd: "reset_clean_close_coordinator", args: { id: ORCH_SESSION_ID, confirmed: false } },
      ]),
    );
    release({
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: null,
      clocksWarning: null,
    });
    await waitFor(() =>
      expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThan(beforeRefreshCount),
    );
    expect(toastStore.items).toHaveLength(0);
  });

  it(
    "opens custom modal when busy, respects Cancel, and confirms with confirmed:true",
    async () => {
    const fake = await mountPanel();
    fake.onInvoke("reset_clean_close_coordinator", ({ confirmed }) =>
      confirmed
        ? { closed: true, workingCount: 0, taskCleaned: true, taskError: null, clocksWarning: null }
        : {
          closed: false,
          workingCount: 2,
          taskCleaned: false,
          taskError: null,
          clocksWarning: null,
        },
    );

    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);

    await waitFor(() => expect(queryId("coordinatorClose.modal")).not.toBeNull());
    const modal = queryId("coordinatorClose.modal")!;
    expect(modal.textContent).toContain("Reset, clean, and close room?");
    expect(modal.textContent).toContain("2 team agents are still working.");
    expect(modal.textContent).toContain("start fresh, clean TASK.md, and close the team.");
    expect(queryId("coordinatorClose.confirm")!.textContent).toContain("Reset, clean & close");

    click(queryId("coordinatorClose.cancel")!);
    await waitFor(() => expect(queryId("coordinatorClose.modal")).toBeNull());
    expect(
      fake.callsFor("reset_clean_close_coordinator").filter((c) => c.args.confirmed === true),
    ).toHaveLength(0);

    // Re-trigger and confirm.
    const beforeRefreshCount = fake.callsFor("task_get_snapshot_at").length;
    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);
    await waitFor(() => expect(queryId("coordinatorClose.modal")).not.toBeNull());
    click(queryId("coordinatorClose.confirm")!);
    await waitFor(() => expect(queryId("coordinatorClose.modal")).toBeNull());
    await waitFor(() =>
      expect(
        fake.callsFor("reset_clean_close_coordinator").filter((c) => c.args.confirmed === true),
      ).toEqual([
        { cmd: "reset_clean_close_coordinator", args: { id: ORCH_SESSION_ID, confirmed: true } },
      ]),
    );
    await waitFor(() =>
      expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThan(beforeRefreshCount),
    );
  });

  it("surfaces failure and partial-failure toasts via toastStore", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const fake = await mountPanel();

    // Uncommitted task clean failure -> error toast with retry guidance.
    fake.resolve("reset_clean_close_coordinator", {
      closed: true,
      workingCount: 0,
      taskCleaned: false,
      taskError: "lock busy",
      clocksWarning: null,
    });
    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);
    await waitFor(() => expect(toastStore.items).toHaveLength(1));
    expect(toastStore.items[0].kind).toBe("error");
    expect(toastStore.items[0].message).toContain("lock busy");
    expect(toastStore.items[0].message).toContain("Clear task title");

    // Committed publish warning -> warning toast without retry guidance.
    toastStore.clear();
    fake.resolve("reset_clean_close_coordinator", {
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: "event delivery failed",
      clocksWarning: null,
    });
    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);
    await waitFor(() => expect(toastStore.items).toHaveLength(1));
    expect(toastStore.items[0].kind).toBe("warning");
    expect(toastStore.items[0].message).toContain("event delivery failed");
    expect(toastStore.items[0].message).not.toContain("Clear task title");

    // Hard IPC rejection -> error toast.
    toastStore.clear();
    fake.reject("reset_clean_close_coordinator", "session missing");
    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);
    await waitFor(() => expect(toastStore.items).toHaveLength(1));
    expect(toastStore.items[0].kind).toBe("error");
    expect(toastStore.items[0].message).toContain("session missing");
  });

  it("disables the menu button while a request is in flight and re-enables on settle", async () => {
    const fake = await mountPanel();
    let release!: (val: unknown) => void;
    fake.onInvoke(
      "reset_clean_close_coordinator",
      () => new Promise((res) => { release = res; }),
    );

    await openRowMenu(ORCH_ROW_ID);
    click(queryId(RESET_TEST_ID)!);
    await waitFor(() =>
      expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(1),
    );

    await openRowMenu(ORCH_ROW_ID);
    const disabledBtn = queryId(RESET_TEST_ID) as HTMLButtonElement | null;
    expect(disabledBtn?.disabled).toBe(true);
    expect(disabledBtn?.classList.contains("context-option-disabled")).toBe(true);
    click(disabledBtn!);
    await settleTick();
    expect(fake.callsFor("reset_clean_close_coordinator")).toHaveLength(1);

    release({
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: null,
      clocksWarning: null,
    });
    await waitFor(() => expect(disabledBtn?.disabled).toBe(false));
    expect(disabledBtn?.classList.contains("context-option-disabled")).toBe(false);
  });

  describe("inactive coordinator menu", () => {
    it("places Reset - Clean - Close 2nd with expected testid, role, and danger class",
      async () => {
      await mountPanel({ orchSession: null, workerSession: null });
      const menuEl = await openRowMenu(ORCH_ROW_ID);
      const btn = queryId(INACTIVE_RESET_TEST_ID) as HTMLButtonElement | null;
      expect(btn).not.toBeNull();
      expect(btn!.textContent).toContain("Reset - Clean - Close");
      expect(btn!.getAttribute("data-ac-role")).toBe("menuitem");
      expect(btn!.classList.contains("context-option-danger")).toBe(true);
      const buttons = Array.from(menuEl.querySelectorAll("button"));
      expect(buttons.indexOf(btn!)).toBe(1);
      expect(menuLabels(menuEl).slice(0, 3)).toEqual([
        "Coding Agent",
        "Reset - Clean - Close",
        "Open Replica's Folder",
      ]);
    });

    it("stays enabled when TASK.md is Clean while Clear task title is disabled", async () => {
      const fake = await mountPanel({ orchSession: null, taskTitle: "Clean" });
      fake.resolve("reset_clean_close_coordinator_at", rccOutcome());
      await openRowMenu(ORCH_ROW_ID);
      const clearBtn = queryId(INACTIVE_CLEAR_TEST_ID) as HTMLButtonElement | null;
      const resetBtn = queryId(INACTIVE_RESET_TEST_ID) as HTMLButtonElement | null;
      expect(clearBtn?.disabled).toBe(true);
      expect(resetBtn?.disabled).toBe(false);
      click(resetBtn!);
      await waitFor(() =>
        expect(fake.callsFor("reset_clean_close_coordinator_at")).toEqual([
          {
            cmd: "reset_clean_close_coordinator_at",
            args: { replicaPath: ORCH_DIR, confirmed: false },
          },
        ]),
      );
    });

    it("closes menu synchronously, calls coordinatorAt, and refreshes snapshot", async () => {
      const fake = await mountPanel({ orchSession: null });
      let release!: (val: unknown) => void;
      fake.onInvoke(
        "reset_clean_close_coordinator_at",
        () => new Promise((res) => { release = res; }),
      );
      await openRowMenu(ORCH_ROW_ID);
      const beforeRefreshCount = fake.callsFor("task_get_snapshot_at").length;
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      expect(openMenuEl()).toBeNull();
      await waitFor(() =>
        expect(fake.callsFor("reset_clean_close_coordinator_at")).toEqual([
          {
            cmd: "reset_clean_close_coordinator_at",
            args: { replicaPath: ORCH_DIR, confirmed: false },
          },
        ]),
      );
      release(rccOutcome());
      await waitFor(() =>
        expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThan(beforeRefreshCount),
      );
      expect(toastStore.items).toHaveLength(0);
    });

    it("opens busy modal, respects Cancel, and confirms with confirmed:true", async () => {
      const fake = await mountPanel({ orchSession: null });
      fake.onInvoke("reset_clean_close_coordinator_at", ({ confirmed }) =>
        confirmed
          ? rccOutcome()
          : rccOutcome({ closed: false, workingCount: 2, taskCleaned: false }),
      );

      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);

      await waitFor(() => expect(queryId("coordinatorClose.modal")).not.toBeNull());
      const modal = queryId("coordinatorClose.modal")!;
      expect(modal.textContent).toContain("Reset, clean, and close room?");
      expect(modal.textContent).toContain("2 team agents are still working.");
      expect(modal.textContent).toContain("room-9-ops/orchestrator");

      click(queryId("coordinatorClose.cancel")!);
      await waitFor(() => expect(queryId("coordinatorClose.modal")).toBeNull());
      expect(
        fake.callsFor("reset_clean_close_coordinator_at").filter((c) => c.args.confirmed === true),
      ).toHaveLength(0);

      const beforeRefreshCount = fake.callsFor("task_get_snapshot_at").length;
      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      await waitFor(() => expect(queryId("coordinatorClose.modal")).not.toBeNull());
      click(queryId("coordinatorClose.confirm")!);
      await waitFor(() => expect(queryId("coordinatorClose.modal")).toBeNull());
      await waitFor(() =>
        expect(
          fake
            .callsFor("reset_clean_close_coordinator_at")
            .filter((c) => c.args.confirmed === true),
        ).toEqual([
          {
            cmd: "reset_clean_close_coordinator_at",
            args: { replicaPath: ORCH_DIR, confirmed: true },
          },
        ]),
      );
      await waitFor(() =>
        expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThan(beforeRefreshCount),
      );
    });

    it("surfaces inactive failure and partial-failure toasts via toastStore", async () => {
      vi.spyOn(console, "error").mockImplementation(() => undefined);
      const fake = await mountPanel({ orchSession: null });

      fake.resolve(
        "reset_clean_close_coordinator_at",
        rccOutcome({ taskCleaned: false, taskError: "lock busy" }),
      );
      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      await waitFor(() => expect(toastStore.items).toHaveLength(1));
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("lock busy");
      expect(toastStore.items[0].message).toContain("Clear task title");

      toastStore.clear();
      fake.resolve(
        "reset_clean_close_coordinator_at",
        rccOutcome({ taskCleaned: true, taskError: "event delivery failed" }),
      );
      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      await waitFor(() => expect(toastStore.items).toHaveLength(1));
      expect(toastStore.items[0].kind).toBe("warning");
      expect(toastStore.items[0].message).toContain("event delivery failed");
      expect(toastStore.items[0].message).not.toContain("Clear task title");

      toastStore.clear();
      fake.reject("reset_clean_close_coordinator_at", "replica missing");
      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      await waitFor(() => expect(toastStore.items).toHaveLength(1));
      expect(toastStore.items[0].kind).toBe("error");
      expect(toastStore.items[0].message).toContain("replica missing");
    });

    it("disables the inactive button while in flight and re-enables on settle", async () => {
      const fake = await mountPanel({ orchSession: null });
      let release!: (val: unknown) => void;
      fake.onInvoke(
        "reset_clean_close_coordinator_at",
        () => new Promise((res) => { release = res; }),
      );

      await openRowMenu(ORCH_ROW_ID);
      click(queryId(INACTIVE_RESET_TEST_ID)!);
      await waitFor(() =>
        expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1),
      );

      await openRowMenu(ORCH_ROW_ID);
      const disabledBtn = queryId(INACTIVE_RESET_TEST_ID) as HTMLButtonElement | null;
      expect(disabledBtn?.disabled).toBe(true);
      expect(disabledBtn?.classList.contains("context-option-disabled")).toBe(true);
      click(disabledBtn!);
      await settleTick();
      expect(fake.callsFor("reset_clean_close_coordinator_at")).toHaveLength(1);

      release(rccOutcome());
      await waitFor(() => expect(disabledBtn?.disabled).toBe(false));
      expect(disabledBtn?.classList.contains("context-option-disabled")).toBe(false);
    });
  });
});
