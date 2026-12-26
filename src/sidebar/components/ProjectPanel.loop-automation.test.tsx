// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ProjectPanel from "./ProjectPanel";
import type { AcLoopSummary, Session, TaskSnapshot } from "../../shared/types";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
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
import { automationIdPart } from "./replica-repo-badges";

const projectPath = "C:\\Project";
const workgroupName = "wg-1-dev-team";
const workgroupPath = `${projectPath}\\.ac\\${workgroupName}`;

function disabledLoop(): AcLoopSummary {
  return {
    id: "weekday-standup",
    name: "Weekday standup",
    enabled: false,
    expr: "0 9 * * 1-5",
    timezone: "local",
    targetKind: "workgroupCoordinator",
    workgroup: workgroupName,
    promptPreview: "Short preview",
    busyCoordinator: "skip",
    sessionStart: "fresh",
    path: `${projectPath}\\.ac\\_loop_weekday-standup`,
    configPath: `${projectPath}\\.ac\\_loop_weekday-standup\\config.toml`,
    lastCheckedAt: null,
    lastDueAt: null,
    lastDeliveredAt: null,
    lastResult: null,
    pendingDueAt: null,
    lastMissedClosedAt: null,
    nextDueAt: null,
  };
}

function enabledLoop(): AcLoopSummary {
  return { ...disabledLoop(), enabled: true };
}

function dailyReportLoop(): AcLoopSummary {
  return {
    ...disabledLoop(),
    id: "daily-report",
    name: "Daily report",
    enabled: true,
    expr: "0 17 * * 1-5",
    path: `${projectPath}\\.ac\\_loop_daily-report`,
    configPath: `${projectPath}\\.ac\\_loop_daily-report\\config.toml`,
  };
}

function deferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function discoveryWithLoops(loops: AcLoopSummary[]) {
  return discovery({
    teams: [
      {
        name: "dev-team",
        agents: ["architect"],
        coordinator: "architect",
      },
    ],
    workgroups: [
      {
        name: workgroupName,
        path: workgroupPath,
        task: null,
        taskTitle: "Loop automation",
        teamName: "dev-team",
        agents: [
          {
            name: "architect",
            path: `${workgroupPath}\\__agent_architect`,
            repoPaths: [],
            isCoordinator: true,
          },
        ],
      },
    ],
    loops,
  });
}

function discoveryWithLoop(loop: AcLoopSummary) {
  return discoveryWithLoops([loop]);
}

function setupProject(fake: FakeTransport): void {
  fake.resolve("new_project", {
    path: projectPath,
    registered: true,
    created: false,
  });
  fake.resolve("discover_project", discoveryWithLoop(disabledLoop()));
}

function taskFixture(fake: FakeTransport) {
  let latest: TaskSnapshot | undefined;
  fake.onInvoke("task_get_snapshot_at", (args) => {
    expect(args).toEqual({ workgroupRoot: workgroupPath });
    latest = {
      workgroupRoot: workgroupPath, task: null, taskTitle: "Loop automation",
      description: "", status: null, revision: "legacy:0", statusRecord: null,
      tailIncomplete: false,
    };
    return latest;
  });
  return {
    current: () => projectStore.taskSnapshot(workgroupPath),
    applied: async (previous?: TaskSnapshot) => {
      await waitFor(() => {
        expect(latest).toBeDefined();
        expect(latest).not.toBe(previous);
        expect(projectStore.taskSnapshot(workgroupPath)).toBe(latest);
      });
    },
  };
}

async function actionFinished(root: HTMLElement, loopId: string) {
  const suffix = `${automationIdPart(projectPath)}.${automationIdPart(loopId)}`;
  const row = root.querySelector(`[data-ac-testid="loop.row.${suffix}"]`);
  if (!(row instanceof HTMLElement)) throw new Error("Retained loop row not found");
  contextMenu(row);
  await waitFor(() => {
    const action = document.body.querySelector(`[data-ac-testid="loop.action.delete.${suffix}"]`);
    expect(action instanceof HTMLButtonElement && !action.disabled).toBe(true);
  });
  await waitFor(() => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    const action = document.body.querySelector(`[data-ac-testid="loop.action.delete.${suffix}"]`);
    expect(action).toBeNull();
  });
}

async function openLoopDeleteDialog({ root, rowSelector, deleteActionSelector }: {
  root: HTMLElement;
  rowSelector: string;
  deleteActionSelector: string;
}) {
  const row = root.querySelector(rowSelector);
  if (!(row instanceof HTMLElement)) {
    throw new Error("Loop row not found");
  }

  contextMenu(row);
  await waitFor(() => expect(document.body.querySelector(deleteActionSelector)).toBeTruthy());
  const deleteAction = document.body.querySelector(deleteActionSelector);
  if (!(deleteAction instanceof HTMLButtonElement)) {
    throw new Error("Loop delete action not found");
  }
  click(deleteAction);
}

async function openLoopDeleteConfirmation({
  root, rowSelector, deleteActionSelector, confirmSelector,
}: {
  root: HTMLElement;
  rowSelector: string;
  deleteActionSelector: string;
  confirmSelector: string;
}) {
  await openLoopDeleteDialog({ root, rowSelector, deleteActionSelector });

  await waitFor(() => expect(document.body.querySelector(confirmSelector)).toBeTruthy());
  const confirmAction = document.body.querySelector(confirmSelector);
  if (!(confirmAction instanceof HTMLButtonElement)) {
    throw new Error("Loop delete confirm action not found");
  }
  return confirmAction;
}

function installDiscoverySequence({ fake, responses }: {
  fake: FakeTransport;
  responses: AsyncGenerator<ReturnType<typeof discoveryWithLoop>, void, unknown>;
}) {
  fake.resolve("new_project", {
    path: projectPath,
    registered: true,
    created: false,
  });
  const counter = { calls: 0 };
  fake.onInvoke("discover_project", async () => {
    counter.calls += 1;
    const response = await responses.next();
    return response.value ?? discoveryWithLoop(enabledLoop());
  });
  return counter;
}

async function enableLoopDuringStaleReload({ root, fake, loopId, discoveryCounter }: {
  root: HTMLElement;
  fake: FakeTransport;
  loopId: string;
  discoveryCounter: { calls: number };
}) {
  const projectId = automationIdPart(projectPath);
  const encodedLoopId = automationIdPart(loopId);
  const rowSelector = `[data-ac-testid="loop.row.${projectId}.${encodedLoopId}"]`;
  const toggleSelector = `[data-ac-testid="loop.action.toggle.${projectId}.${encodedLoopId}"]`;

  await waitFor(() => {
    expect(root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
      "loop-disabled",
    );
  });

  const staleReloadPromise = projectStore.reloadProject(projectPath);
  await waitFor(() => expect(discoveryCounter.calls).toBe(2));

  const row = root.querySelector(rowSelector);
  if (!(row instanceof HTMLElement)) {
    throw new Error("Loop row not found");
  }
  contextMenu(row);

  await waitFor(() => {
    expect(document.body.querySelector(toggleSelector)?.textContent?.trim()).toBe("Enable");
  });

  const enableAction = document.body.querySelector(toggleSelector);
  if (!(enableAction instanceof HTMLButtonElement)) {
    throw new Error("Loop toggle action not found");
  }
  click(enableAction);

  await waitFor(() => expect(fake.callsFor("toggle_loop")).toHaveLength(1));
  await waitFor(() => {
    expect(root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
      "enabled",
    );
  });

  return { rowSelector, toggleSelector, staleReloadPromise };
}

describe("ProjectPanel loop automation hooks", () => {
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

  it.each([true, false])("opens New loop only for an orchestrator (active %s)", async (active) => {
    const fake = new FakeTransport();
    setupProject(fake);
    fake.resolve("list_unresolved_loop_targets", []);
    const data = discoveryWithLoop(disabledLoop());
    const room = data.workgroups[0];
    const coord = room.agents[0];
    const member = {
      ...coord, name: "dev", path: `${room.path}\\__agent_dev`, isCoordinator: false,
    };
    room.agents.push(member);
    const otherPath = `${workgroupPath}-other`;
    data.workgroups.push({
      ...room, name: "other", path: otherPath,
      agents: [{ ...coord, path: `${otherPath}\\__agent_architect` }],
    });
    fake.resolve("discover_project", data);
    fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({
      workgroupRoot, task: null, taskTitle: "", description: "", status: null,
      revision: "legacy:0", statusRecord: null, tailIncomplete: false,
    }));
    const running: Session = session({
      name: coord.sessionName ?? `${room.name}/${coord.name}`,
      workingDirectory: coord.path,
      status: "running",
      isCoordinator: true,
    });
    sessionsStore.setSessions(active ? [running] : []);
    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    const byId = (id: string) =>
      document.querySelector<HTMLElement>(`[data-ac-testid="${id}"]`);
    const row = (path: string) => byId(`replica.row.workgroups.${automationIdPart(path)}`)!;
    const prefix = `replica.${automationIdPart(room.path)}`;
    const menu = () => document.querySelector<HTMLElement>(".session-context-menu");
    const escape = () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    const select = () => byId("loop.new.workgroup") as HTMLSelectElement | null;
    try {
      await projectStore.createAndLoad(projectPath);
      await waitFor(() => expect(row(member.path)).toBeTruthy());
      contextMenu(row(member.path));
      await waitFor(() => expect(menu()).toBeTruthy());
      expect(menu()?.textContent).not.toContain("New loop");
      escape();

      contextMenu(row(coord.path));
      await waitFor(() => expect(byId(`${prefix}.newLoop`)).toBeTruthy());
      expect(menu()?.textContent?.includes("Restart Session")).toBe(active);
      const action = byId(`${prefix}.newLoop`)!;
      expect(action.previousElementSibling?.classList.contains("context-separator")).toBe(true);
      expect(action.nextElementSibling).toBe(byId(`${prefix}.groups.trigger`));
      expect(action.textContent?.trim()).toBe("New loop");
      const before = fake.calls.length;
      click(action);
      await waitFor(() => expect(byId("loop.new.name")).toBeTruthy());
      expect(menu()).toBeNull();
      expect(fake.calls.slice(before).filter(({ cmd }) => cmd.includes("session"))).toEqual([]);
      expect(select()).toBeNull();
      const modal = document.querySelector(".loop-modal")!;
      expect(modal.textContent).toContain(`${room.name} - ${coord.name}`);
      const buttons = Array.from(modal.querySelectorAll("button"));
      click(buttons.find((button) => button.textContent === "Change room")!);
      expect(select()?.value).toBe(room.name);
      expect(document.activeElement).toBe(select());
      expect(select()?.options).toHaveLength(3);
      escape();

      const project = automationIdPart(projectPath);
      for (const [header, suffix] of [
        [".project-header", ".projectMenu"],
        [`[data-ac-testid="project.loops.header.${project}"]`, ""],
      ]) {
        contextMenu(rendered.root.querySelector(header)!);
        const entry = `loop.action.new.${project}${suffix}`;
        await waitFor(() => expect(byId(entry)).toBeTruthy());
        click(byId(entry)!);
        expect(select()?.value).toBe("");
        escape();
      }

      contextMenu(row(coord.path));
      await waitFor(() => expect(byId(`${prefix}.groups.trigger`)).toBeTruthy());
      click(byId(`${prefix}.groups.trigger`)!);
      await waitFor(() => expect(byId(`${prefix}.groups.flyout`)).toBeTruthy());
    } finally {
      projectStore.invalidateTaskSnapshots();
      rendered.cleanup();
    }
  });

  it("keeps disabled loop rows context-menuable for automation", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    setupProject(fake);

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const projectId = automationIdPart(projectPath);
      const loopId = automationIdPart("weekday-standup");
      await waitFor(() => {
        const candidate = rendered.root.querySelector(
          `[data-ac-testid="loop.row.${projectId}.${loopId}"]`,
        );
        expect(candidate).toBeTruthy();
      });
      const row = rendered.root.querySelector(
        `[data-ac-testid="loop.row.${projectId}.${loopId}"]`,
      );
      if (!(row instanceof HTMLElement)) {
        throw new Error("Loop row not found");
      }

      expect(row.getAttribute("data-ac-state")).toBe("loop-disabled");

      contextMenu(row);

      await waitFor(() => {
        const toggle = document.body.querySelector(
          `[data-ac-testid="loop.action.toggle.${projectId}.${loopId}"]`,
        );
        const deleteAction = document.body.querySelector(
          `[data-ac-testid="loop.action.delete.${projectId}.${loopId}"]`,
        );
        expect(toggle?.textContent?.trim()).toBe("Enable");
        expect(deleteAction?.textContent?.trim()).toBe("Delete Loop");
      });
    } finally {
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("opens selector-addressable delete confirmation and keeps the loop on cancel", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    setupProject(fake);

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const projectId = automationIdPart(projectPath);
      const loopId = automationIdPart("weekday-standup");
      const rowSelector = `[data-ac-testid="loop.row.${projectId}.${loopId}"]`;
      const deleteActionSelector = `[data-ac-testid="loop.action.delete.${projectId}.${loopId}"]`;
      const cancelSelector = `[data-ac-testid="loop.delete.cancel.${projectId}.${loopId}"]`;

      await waitFor(() => expect(rendered.root.querySelector(rowSelector)).toBeTruthy());
      await openLoopDeleteDialog({ root: rendered.root, rowSelector, deleteActionSelector });

      await waitFor(() => expect(document.body.querySelector(cancelSelector)).toBeTruthy());
      const cancelAction = document.body.querySelector(cancelSelector);
      if (!(cancelAction instanceof HTMLButtonElement)) {
        throw new Error("Loop delete cancel action not found");
      }
      click(cancelAction);

      expect(fake.callsFor("delete_loop")).toHaveLength(0);
      expect(rendered.root.querySelector(rowSelector)).toBeTruthy();
      expect(document.body.querySelector(cancelSelector)).toBeNull();
    } finally {
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("confirms loop delete through selectors and removes the visible loop", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    let deleted = false;

    fake.resolve("new_project", {
      path: projectPath,
      registered: true,
      created: false,
    });
    fake.onInvoke("discover_project", () =>
      deleted ? discoveryWithLoops([]) : discoveryWithLoop(disabledLoop())
    );
    fake.onInvoke("delete_loop", (args) => {
      expect(args).toEqual({
        projectPath,
        id: "weekday-standup",
      });
      deleted = true;
    });

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const projectId = automationIdPart(projectPath);
      const loopId = automationIdPart("weekday-standup");
      const rowSelector = `[data-ac-testid="loop.row.${projectId}.${loopId}"]`;
      const deleteActionSelector = `[data-ac-testid="loop.action.delete.${projectId}.${loopId}"]`;
      const confirmSelector = `[data-ac-testid="loop.delete.confirm.${projectId}.${loopId}"]`;

      await waitFor(() => expect(rendered.root.querySelector(rowSelector)).toBeTruthy());
      const confirmAction = await openLoopDeleteConfirmation({
        root: rendered.root, rowSelector, deleteActionSelector, confirmSelector,
      });
      const initialSnapshot = snapshots.current();
      click(confirmAction);

      await waitFor(() => expect(fake.callsFor("delete_loop")).toHaveLength(1));
      await waitFor(() => expect(rendered.root.querySelector(rowSelector)).toBeNull());
      expect(document.body.querySelector(confirmSelector)).toBeNull();
      await snapshots.applied(initialSnapshot);
    } finally {
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("blocks opening loop delete while an unrelated loop action is in progress", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    const runNow = deferred();
    const primaryLoop = disabledLoop();
    const unrelatedLoop = dailyReportLoop();

    fake.resolve("new_project", {
      path: projectPath,
      registered: true,
      created: false,
    });
    fake.onInvoke("discover_project", () => discoveryWithLoops([primaryLoop, unrelatedLoop]));
    fake.onInvoke("run_loop_now", async (args) => {
      expect(args).toEqual({
        projectPath,
        id: primaryLoop.id,
      });
      await runNow.promise;
      return {
        summary: primaryLoop,
        promptBody: "Short preview",
      };
    });

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const projectId = automationIdPart(projectPath);
      const primaryLoopId = automationIdPart(primaryLoop.id);
      const unrelatedLoopId = automationIdPart(unrelatedLoop.id);
      const primaryRowSelector = `[data-ac-testid="loop.row.${projectId}.${primaryLoopId}"]`;
      const unrelatedRowSelector = `[data-ac-testid="loop.row.${projectId}.${unrelatedLoopId}"]`;
      const runSelector = `[data-ac-testid="loop.action.runNow.${projectId}.${primaryLoopId}"]`;
      const deleteActionSelector =
        `[data-ac-testid="loop.action.delete.${projectId}.${unrelatedLoopId}"]`;
      const deleteDialogSelector =
        `[data-ac-testid="loop.delete.dialog.${projectId}.${unrelatedLoopId}"]`;

      await waitFor(() => expect(rendered.root.querySelector(primaryRowSelector)).toBeTruthy());
      await waitFor(() => expect(rendered.root.querySelector(unrelatedRowSelector)).toBeTruthy());

      const primaryRow = rendered.root.querySelector(primaryRowSelector);
      if (!(primaryRow instanceof HTMLElement)) {
        throw new Error("Primary Loop row not found");
      }
      contextMenu(primaryRow);
      await waitFor(() => expect(document.body.querySelector(runSelector)).toBeTruthy());
      const runAction = document.body.querySelector(runSelector);
      if (!(runAction instanceof HTMLButtonElement)) {
        throw new Error("Loop run action not found");
      }
      click(runAction);
      await waitFor(() => expect(fake.callsFor("run_loop_now")).toHaveLength(1));

      const unrelatedRow = rendered.root.querySelector(unrelatedRowSelector);
      if (!(unrelatedRow instanceof HTMLElement)) {
        throw new Error("Unrelated Loop row not found");
      }
      contextMenu(unrelatedRow);
      await waitFor(() => expect(document.body.querySelector(deleteActionSelector)).toBeTruthy());
      const deleteAction = document.body.querySelector(deleteActionSelector);
      if (!(deleteAction instanceof HTMLButtonElement)) {
        throw new Error("Loop delete action not found");
      }

      expect(deleteAction.disabled).toBe(true);
      click(deleteAction);
      expect(document.body.querySelector(deleteDialogSelector)).toBeNull();

      const beforeRun = snapshots.current();
      runNow.resolve();
      await snapshots.applied(beforeRun);
      await actionFinished(rendered.root, primaryLoop.id);
    } finally {
      runNow.resolve();
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("keeps loop delete cancel and Escape available during an unrelated loop action", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    const pendingRuns = [deferred(), deferred()];
    const primaryLoop = disabledLoop();
    const unrelatedLoop = dailyReportLoop();
    let runIndex = 0;

    fake.resolve("new_project", {
      path: projectPath,
      registered: true,
      created: false,
    });
    fake.onInvoke("discover_project", () => discoveryWithLoops([primaryLoop, unrelatedLoop]));
    fake.onInvoke("run_loop_now", async (args) => {
      expect(args).toEqual({
        projectPath,
        id: unrelatedLoop.id,
      });
      const pendingRun = pendingRuns[runIndex];
      runIndex += 1;
      await pendingRun.promise;
      return {
        summary: unrelatedLoop,
        promptBody: "Daily preview",
      };
    });

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    const projectId = automationIdPart(projectPath);
    const primaryLoopId = automationIdPart(primaryLoop.id);
    const unrelatedLoopId = automationIdPart(unrelatedLoop.id);
    const primaryRowSelector = `[data-ac-testid="loop.row.${projectId}.${primaryLoopId}"]`;
    const unrelatedRowSelector = `[data-ac-testid="loop.row.${projectId}.${unrelatedLoopId}"]`;
    const deleteActionSelector =
      `[data-ac-testid="loop.action.delete.${projectId}.${primaryLoopId}"]`;
    const runSelector = `[data-ac-testid="loop.action.runNow.${projectId}.${unrelatedLoopId}"]`;
    const dialogSelector = `[data-ac-testid="loop.delete.dialog.${projectId}.${primaryLoopId}"]`;
    const cancelSelector = `[data-ac-testid="loop.delete.cancel.${projectId}.${primaryLoopId}"]`;
    const confirmSelector = `[data-ac-testid="loop.delete.confirm.${projectId}.${primaryLoopId}"]`;

    const openDeleteDialog = async () => {
      const primaryRow = rendered.root.querySelector(primaryRowSelector);
      if (!(primaryRow instanceof HTMLElement)) {
        throw new Error("Primary Loop row not found");
      }
      contextMenu(primaryRow);
      await waitFor(() => {
        const deleteAction = document.body.querySelector(deleteActionSelector);
        expect(deleteAction instanceof HTMLButtonElement && !deleteAction.disabled).toBe(true);
      });
      const deleteAction = document.body.querySelector(deleteActionSelector);
      if (!(deleteAction instanceof HTMLButtonElement)) {
        throw new Error("Loop delete action not found");
      }
      click(deleteAction);
      await waitFor(() => expect(document.body.querySelector(dialogSelector)).toBeTruthy());
    };

    const startUnrelatedRun = async (expectedCalls: number) => {
      const unrelatedRow = rendered.root.querySelector(unrelatedRowSelector);
      if (!(unrelatedRow instanceof HTMLElement)) {
        throw new Error("Unrelated Loop row not found");
      }
      contextMenu(unrelatedRow);
      await waitFor(() => expect(document.body.querySelector(runSelector)).toBeTruthy());
      const runAction = document.body.querySelector(runSelector);
      if (!(runAction instanceof HTMLButtonElement)) {
        throw new Error("Loop run action not found");
      }
      click(runAction);
      await waitFor(() => expect(fake.callsFor("run_loop_now")).toHaveLength(expectedCalls));
    };

    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();
      await waitFor(() => expect(rendered.root.querySelector(primaryRowSelector)).toBeTruthy());
      await waitFor(() => expect(rendered.root.querySelector(unrelatedRowSelector)).toBeTruthy());

      await openDeleteDialog();
      await startUnrelatedRun(1);

      const cancelAction = document.body.querySelector(cancelSelector);
      const confirmAction = document.body.querySelector(confirmSelector);
      if (!(cancelAction instanceof HTMLButtonElement) ||
        !(confirmAction instanceof HTMLButtonElement)) {
        throw new Error("Loop delete modal actions not found");
      }
      expect(cancelAction.disabled).toBe(false);
      expect(confirmAction.disabled).toBe(true);
      click(cancelAction);
      await waitFor(() => expect(document.body.querySelector(dialogSelector)).toBeNull());
      expect(fake.callsFor("delete_loop")).toHaveLength(0);

      const beforeFirstRun = snapshots.current();
      pendingRuns[0].resolve();
      await snapshots.applied(beforeFirstRun);
      await actionFinished(rendered.root, unrelatedLoop.id);

      await openDeleteDialog();
      await startUnrelatedRun(2);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await waitFor(() => expect(document.body.querySelector(dialogSelector)).toBeNull());
      expect(fake.callsFor("delete_loop")).toHaveLength(0);

      const beforeSecondRun = snapshots.current();
      pendingRuns[1].resolve();
      await snapshots.applied(beforeSecondRun);
      await actionFinished(rendered.root, unrelatedLoop.id);
    } finally {
      pendingRuns[0].resolve();
      pendingRuns[1].resolve();
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it(
    "keeps loop delete cancel and Escape guarded while the current delete is in progress",
  async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    const deletePending = deferred();
    const primaryLoop = disabledLoop();
    const unrelatedLoop = dailyReportLoop();
    let deleted = false;

    fake.resolve("new_project", {
      path: projectPath,
      registered: true,
      created: false,
    });
    fake.onInvoke("discover_project", () =>
      deleted
        ? discoveryWithLoops([unrelatedLoop])
        : discoveryWithLoops([primaryLoop, unrelatedLoop])
    );
    fake.onInvoke("delete_loop", async (args) => {
      expect(args).toEqual({
        projectPath,
        id: primaryLoop.id,
      });
      await deletePending.promise;
      deleted = true;
    });

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const projectId = automationIdPart(projectPath);
      const primaryLoopId = automationIdPart(primaryLoop.id);
      const rowSelector = `[data-ac-testid="loop.row.${projectId}.${primaryLoopId}"]`;
      const deleteActionSelector =
        `[data-ac-testid="loop.action.delete.${projectId}.${primaryLoopId}"]`;
      const dialogSelector = `[data-ac-testid="loop.delete.dialog.${projectId}.${primaryLoopId}"]`;
      const cancelSelector = `[data-ac-testid="loop.delete.cancel.${projectId}.${primaryLoopId}"]`;
      const confirmSelector =
        `[data-ac-testid="loop.delete.confirm.${projectId}.${primaryLoopId}"]`;

      await waitFor(() => expect(rendered.root.querySelector(rowSelector)).toBeTruthy());
      const confirmAction = await openLoopDeleteConfirmation({
        root: rendered.root, rowSelector, deleteActionSelector, confirmSelector,
      });
      click(confirmAction);
      await waitFor(() => expect(fake.callsFor("delete_loop")).toHaveLength(1));

      const cancelAction = document.body.querySelector(cancelSelector);
      if (!(cancelAction instanceof HTMLButtonElement)) {
        throw new Error("Loop delete cancel action not found");
      }
      expect(cancelAction.disabled).toBe(true);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      expect(document.body.querySelector(dialogSelector)).toBeTruthy();
      click(cancelAction);
      expect(document.body.querySelector(dialogSelector)).toBeTruthy();

      const beforeDelete = snapshots.current();
      deletePending.resolve();
      await waitFor(() => expect(document.body.querySelector(dialogSelector)).toBeNull());
      await waitFor(() => expect(rendered.root.querySelector(rowSelector)).toBeNull());
      await snapshots.applied(beforeDelete);
    } finally {
      deletePending.resolve();
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it(
    "does not regress enabled loop row while a queued reload follows a stale response",
  async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    const staleReload = deferred<void>();
    const queuedReload = deferred<void>();

    async function* responses() {
      yield discoveryWithLoop(disabledLoop());
      await staleReload.promise;
      yield discoveryWithLoop(disabledLoop());
      await queuedReload.promise;
      yield discoveryWithLoop(enabledLoop());
    }
    const discoveryCounter = installDiscoverySequence({ fake, responses: responses() });
    fake.onInvoke("toggle_loop", (args) => {
      expect(args).toEqual({
        projectPath,
        id: "weekday-standup",
        enabled: true,
      });
      return {
        summary: enabledLoop(),
        promptBody: "Short preview",
      };
    });

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const {
        rowSelector, toggleSelector, staleReloadPromise,
      } = await enableLoopDuringStaleReload({
        root: rendered.root, fake, loopId: "weekday-standup", discoveryCounter,
      });
      const beforeQueuedReload = snapshots.current();
      staleReload.resolve();
      await waitFor(() => expect(discoveryCounter.calls).toBe(3));

      expect(rendered.root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
        "enabled",
      );

      queuedReload.resolve();
      await staleReloadPromise;
      await snapshots.applied(beforeQueuedReload);
      await actionFinished(rendered.root, "weekday-standup");

      await waitFor(() => {
        expect(discoveryCounter.calls).toBeGreaterThanOrEqual(3);
        expect(rendered.root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
          "enabled",
        );
      });

      const refreshedRow = rendered.root.querySelector(rowSelector);
      if (!(refreshedRow instanceof HTMLElement)) {
        throw new Error("Refreshed Loop row not found");
      }
      contextMenu(refreshedRow);

      await waitFor(() => {
        expect(document.body.querySelector(toggleSelector)?.textContent?.trim()).toBe("Disable");
      });
    } finally {
      staleReload.resolve();
      queuedReload.resolve();
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("keeps the enabled loop summary visible when the queued follow-up reload fails", async () => {
    const fake = new FakeTransport();
    const snapshots = taskFixture(fake);
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
    const staleReload = deferred<void>();
    const queuedReload = deferred<void>();

    async function* responses() {
      yield discoveryWithLoop(disabledLoop());
      await staleReload.promise;
      yield discoveryWithLoop(disabledLoop());
      await queuedReload.promise;
      throw new Error("queued reload failed");
    }
    const discoveryCounter = installDiscoverySequence({ fake, responses: responses() });
    fake.onInvoke("toggle_loop", () => ({
      summary: enabledLoop(),
      promptBody: "Short preview",
    }));

    const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    try {
      await projectStore.createAndLoad(projectPath);
      await snapshots.applied();

      const { rowSelector, staleReloadPromise } = await enableLoopDuringStaleReload({
        root: rendered.root, fake, loopId: "weekday-standup", discoveryCounter,
      });
      const beforeQueuedReload = snapshots.current();
      expect(beforeQueuedReload).toBeDefined();
      const snapshotCallsBeforeQueuedReload = fake.callsFor("task_get_snapshot_at").length;
      staleReload.resolve();
      await waitFor(() => expect(discoveryCounter.calls).toBe(3));
      expect(rendered.root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
        "enabled",
      );

      queuedReload.resolve();
      await staleReloadPromise;
      await actionFinished(rendered.root, "weekday-standup");
      expect(projectStore.taskSnapshot(workgroupPath)).toBe(beforeQueuedReload);
      expect(fake.callsFor("task_get_snapshot_at")).toHaveLength(snapshotCallsBeforeQueuedReload);

      expect(rendered.root.querySelector(rowSelector)?.getAttribute("data-ac-state")).toBe(
        "enabled",
      );
    } finally {
      staleReload.resolve();
      queuedReload.resolve();
      consoleError.mockRestore();
      try {
        projectStore.invalidateTaskSnapshots();
      } finally {
        rendered.cleanup();
      }
    }
  });
});
