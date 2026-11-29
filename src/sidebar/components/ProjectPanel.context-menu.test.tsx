// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import ProjectPanel, { isTaskClean } from "./ProjectPanel";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  contextMenu,
  discovery,
  renderWithFakeTransport,
  waitFor,
} from "../../shared/testing/ui-harness";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import type { Session } from "../../shared/types";
import { automationIdPart } from "./replica-repo-badges";
import {
  projectPath,
  workgroupPath,
  coordPath,
  memberPath,
  memberMatrixPath,
  originAgentPath,
  otherProjectPath,
  memberRowTestId,
  coordQuickRowTestId,
  sidebarSnapshot,
  projectDiscovery,
  projectDiscoveryWithCoordinatorRepos,
  coordSession,
  memberSession,
  replicaMenu,
  LIVE_CODING_AGENT,
  INACTIVE_CODING_AGENT,
  expectCodingAgentTestId,
  expectClickOpensPicker,
  findBroom,
  findMatrixFolderAction,
  findReplicaFolderAction,
  repoFolderActions,
  repoFolderLabel,
  menuButtonLabels,
  findRow,
  findProjectPanel,
  findAgentRow,
  registerTaskPanelFixture,
} from "../testing/project-panel-context-menu";

// Gray (never launched) and red (exited) replicas could not open a
// right-click menu, blocking the Coding Agent selector and the clear-task broom
// before/between launches.
//   - gray (no session): Coding Agent + Matrix folder + Replica folder + broom menu.
//   - red (exited): the FULL active-replica menu (Restart Session, Coding Agent,
//     Matrix/Replica folders, Detach session) PLUS the clear-task broom.
//   - green (running): the full menu, including the broom.

describe("ProjectPanel replica context menu — gray/red", () => {
  let rendered: ReturnType<typeof renderWithFakeTransport> | null = null;

  const setupPanel = registerTaskPanelFixture({ onRendered: next => { rendered = next; } });

  it("opens a Coding Agent + Matrix folder + broom menu on a gray replica", async () => {
    const fake = await setupPanel([coordSession()]);
    fake.resolve("get_settings", baseSettings());

    contextMenu(findRow(rendered!.root, memberRowTestId));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).toContain("Coding Agent");
      expect(menu!.textContent).toContain("Open Replica's Folder");
      expect(menu!.textContent).toContain("Clear task title");
    });
    const menu = replicaMenu()!;
    expect(menu.textContent).not.toContain("Restart Session");
    expect(menu.textContent).not.toContain("Detach session");
    // Gray menu Coding Agent carries the static inactive testid.
    await expectClickOpensPicker(expectCodingAgentTestId(menu, INACTIVE_CODING_AGENT, LIVE_CODING_AGENT));
  });

  for (const active of [false, true]) {
    it.each([
      ["legacy LF", "Ready to start a new topic\n", true],
      ["CRLF", "Ready to start a new topic\r\n", true],
      ["no framing LF", "Ready to start a new topic", true],
      ["extra blank", "Ready to start a new topic\n\n", false],
      ["extra space", "Ready to start a new topic \n", false],
      ["case change", "ready to start a new topic\n", false],
      ["custom multiline", "human\nnotes", false],
      ["empty body", "", true],
      ["space", " ", false],
      ["tab", "	", false],
      ["LF", "\n", false],
      ["CRLF whitespace", "\r\n", false],
      ["multiple LF", "\n\n", false],
    ])(`Clean description %s in ${active ? "active" : "inactive"} menu`, async (_label, description, disabled) => {
      const fake = await setupPanel(active ? [coordSession(), memberSession()] : [], projectDiscovery("Clean"));
      fake.resolve("task_get_snapshot_at", sidebarSnapshot(workgroupPath, { taskTitle: "Clean", description }));
      await projectStore.refreshTaskSnapshot(workgroupPath);
      contextMenu(findRow(rendered!.root, memberRowTestId));
      const broom = findBroom(replicaMenu()!)!;
      expect(broom.disabled).toBe(disabled);
      expect(broom.title).toBe(disabled ? "Nothing to clear" : "Clear task title");
    });

    it.each(["title", "status", "status record"])(`allows %s and unknown snapshots in ${active ? "active" : "inactive"} menu`, async (guard) => {
      const fake = await setupPanel(active ? [coordSession(), memberSession()] : [], projectDiscovery("Clean"));
      fake.resolve("task_get_snapshot_at", sidebarSnapshot(workgroupPath, {
        taskTitle: guard === "title" ? "USER title" : "Clean", description: "",
        status: guard === "status" ? "complete status" : null,
        statusRecord: guard === "status record" ? { schemaVersion: 1, kind: "status", topicId: "topic", sequence: 1,
          requestId: null, baseRevision: null, recordedAt: "now", author: null, status: "complete status" } : null,
      }));
      await projectStore.refreshTaskSnapshot(workgroupPath);
      contextMenu(findRow(rendered!.root, memberRowTestId));
      expect(findBroom(replicaMenu()!)!.disabled).toBe(false);
      projectStore.invalidateTaskSnapshots();
      expect(findBroom(replicaMenu()!)!.disabled).toBe(false);
    });
  }

  function taskLabels(): HTMLElement[] {
    return [...rendered!.root.querySelectorAll<HTMLElement>(".sidebar-task-label")];
  }
  async function statusPanel(status = "full status\n<b>escaped</b>") {
    const fake = await setupPanel([], projectDiscovery("USER title", "human description"));
    fake.resolve("task_get_snapshot_at", sidebarSnapshot(workgroupPath, { status, description: "never a tooltip" }));
    await projectStore.refreshTaskSnapshot(workgroupPath);
    return fake;
  }

  function expectTaskLabelsWithTitleTooltip(title = "USER title"): void {
    const labels = taskLabels();
    expect(labels.some(label => label.classList.contains("ac-wg-task"))).toBe(true);
    expect(labels.some(label => label.classList.contains("coord-task-title"))).toBe(true);
    for (const label of labels) {
      expect(label.textContent).toBe(title);
      expect(label.tabIndex).toBe(0);
      expect(label.hasAttribute("aria-describedby")).toBe(false);
      expect(label.getAttribute("title")).toBe(title);
      if (label.classList.contains("ac-wg-task")) {
        expect(label.getAttribute("data-ac-testid")).toBe(
          "workgroup.taskTitle." + automationIdPart(projectPath) + ".workgroups.wg-2-dev-team"
        );
        expect(label.getAttribute("data-ac-role")).toBe("text");
        expect(label.getAttribute("data-ac-state")).toBe(title === "Clean" ? "clean" : "task");
      }
    }
    expect(document.querySelector(".sidebar-task-tooltip, [role='tooltip']")).toBeNull();
  }

  function exerciseTaskLabelsWithTitleTooltip(): void {
    vi.useFakeTimers();
    try {
      for (const label of taskLabels()) {
        label.dispatchEvent(new Event("pointerenter"));
        label.focus();
        expect(document.activeElement).toBe(label);
        vi.advanceTimersByTime(500);
        expectTaskLabelsWithTitleTooltip();
        label.blur();
        label.focus();
        vi.advanceTimersByTime(500);
        expectTaskLabelsWithTitleTooltip();
        label.blur();
        label.dispatchEvent(new Event("pointerleave"));
        vi.advanceTimersByTime(500);
        expectTaskLabelsWithTitleTooltip();
      }
    } finally { vi.useRealTimers(); }
  }

  it("keeps header and quick-row titles focusable without tooltips on hover or refocus", async () => {
    await statusPanel();
    expectTaskLabelsWithTitleTooltip();
    exerciseTaskLabelsWithTitleTooltip();
  });

  it("keeps titles without tooltips after status refresh, null and failed reads", async () => {
    const fake = await statusPanel();
    for (const status of ["new status", null]) {
      fake.resolve("task_get_snapshot_at", sidebarSnapshot(workgroupPath, { status }));
      await projectStore.refreshTaskSnapshot(workgroupPath);
      expect(projectStore.taskSnapshot(workgroupPath)?.status).toBe(status);
      exerciseTaskLabelsWithTitleTooltip();
    }
    fake.reject("task_get_snapshot_at", "unreadable");
    await projectStore.refreshTaskSnapshot(workgroupPath);
    expectTaskLabelsWithTitleTooltip();
    exerciseTaskLabelsWithTitleTooltip();
  });

  it("refreshes repeated titles after successful Clean and preserves snapshot on failure", async () => {
    const fake = await statusPanel();
    const snapshot = projectStore.taskSnapshot(workgroupPath);
    contextMenu(findRow(rendered!.root, memberRowTestId));
    const error = vi.spyOn(console, "error");
    fake.reject("task_clean_at", "failed Clean");
    click(findBroom(replicaMenu()!)!);
    try {
      await waitFor(() => expect(error).toHaveBeenCalledWith("Failed to clear task title:", "failed Clean"));
    } finally { error.mockRestore(); }
    expect(projectStore.taskSnapshot(workgroupPath)).toEqual(snapshot);
    expectTaskLabelsWithTitleTooltip();
    fake.resolve("task_clean_at", { workgroupRoot: workgroupPath, task: null });
    fake.resolve("task_get_snapshot_at", sidebarSnapshot(workgroupPath, { taskTitle: "Clean", status: null }));
    contextMenu(findRow(rendered!.root, memberRowTestId));
    click(findBroom(replicaMenu()!)!);
    await waitFor(() => expect(projectStore.taskSnapshot(workgroupPath)?.taskTitle).toBe("Clean"));
    // Titles follow discovery; snapshot refresh owns status independently.
    fake.resolve("discover_project", projectDiscovery("Clean"));
    await projectStore.reloadProject(projectPath);
    await waitFor(() => expectTaskLabelsWithTitleTooltip("Clean"));
    expect(projectStore.taskSnapshot(workgroupPath)?.status).toBeNull();
  });

  it("project header has no regex filter row; right-click opens the replica menu", async () => {
    await setupPanel([coordSession()]);

    const header = rendered!.root.querySelector<HTMLElement>(".project-header");
    expect(header).not.toBeNull();
    expect(rendered!.root.querySelector(".project-header .project-filter-input")).toBeNull();

    contextMenu(header!);

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).toContain("New Agent");
    });
  });

  it("opens the canonical Matrix folder from a gray workgroup replica", async () => {
    const fake = await setupPanel([coordSession()]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findMatrixFolderAction(menu!);
      expect(action).not.toBeNull();
      expect(action!.querySelector(".session-context-matrix-icon")).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(memberMatrixPath);
    });
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(memberPath);
  });

  // normalizePath (module-private) is reached through the Matrix folder
  // action: identityPath -> matrixFolderFromIdentityPath -> normalizePath.
  it.each([
    ["C:\\a\\..\\b\\identity.json", "C:\\b"],
    ["C:\\a\\..\\..", "C:\\"],
    ["\\\\srv\\share\\x\\..\\identity.json", "\\\\srv\\share\\"],
    ["/a/./b/../identity.json", "\\a"],
    ["/../x/identity.json", "\\x"],
    ["../../x", `${projectPath}\\.ac\\x`],
    ["../../../../../x", "C:\\x"],
  ])("normalizes identityPath %j to Matrix folder %j", async (identityPath, expected) => {
    const discoveryResult = projectDiscovery();
    discoveryResult.workgroups[0].agents[1].identityPath = identityPath;
    const fake = await setupPanel([coordSession()], discoveryResult);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findMatrixFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      expect(fake.lastCall("open_in_explorer")?.args.path).toBe(expected);
    });
  });

  it("opens the workgroup replica folder from a gray workgroup replica", async () => {
    const fake = await setupPanel([coordSession()]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findReplicaFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(memberPath);
    });
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(memberMatrixPath);
  });

  it("opens the canonical Matrix folder from a live workgroup replica", async () => {
    const fake = await setupPanel([coordSession(), memberSession()]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findMatrixFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(memberMatrixPath);
    });
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(memberPath);
  });

  it("opens the workgroup replica folder from a live workgroup replica", async () => {
    const fake = await setupPanel([coordSession(), memberSession()]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findReplicaFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(memberPath);
    });
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(memberMatrixPath);
  });

  it("renders coordinator repo folder actions from live gitRepos and opens duplicate labels by index", async () => {
    const repos = [
      { label: "AgentsCommander", sourcePath: "C:\\Project\\.ac\\wg-2-dev-team\\repo-AgentsCommander", branch: "feature/x" },
      { label: "empty", sourcePath: "", branch: null },
      { label: "missing", branch: null },
      { label: "number", sourcePath: 42, branch: null },
      { label: "spaces", sourcePath: "   ", branch: null },
      { label: "docs", sourcePath: "C:\\Project\\.ac\\wg-2-dev-team\\repo-docs-primary", branch: null },
      { label: "docs", sourcePath: "C:\\Project\\.ac\\wg-2-dev-team\\repo-docs-secondary", branch: "docs-alt" },
      { label: "cli", sourcePath: "C:\\Project\\.ac\\wg-2-dev-team\\repo-cli", branch: "main" },
    ] as unknown as Session["gitRepos"];
    const fake = await setupPanel([coordSession({ gitRepos: repos })], projectDiscovery(), "dev-webpage-ui");

    contextMenu(findRow(rendered!.root, coordQuickRowTestId));

    let items: HTMLButtonElement[] = [];
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      items = repoFolderActions(menu!);
      expect(items).toHaveLength(4);
      expect(items.map(repoFolderLabel)).toEqual(["AgentsCommander", "docs", "docs", "cli"]);
    });

    expect(items.map((item) => item.textContent?.trim())).toEqual(["AgentsCommander", "docs", "docs", "cli"]);
    expect(items[0].textContent).not.toContain("Open");
    expect(items[0].textContent).not.toContain("feature/x");
    expect(items[2].textContent).not.toContain("docs-alt");
    expect(items[3].textContent).not.toContain("main");
    expect(menuButtonLabels(replicaMenu()!)).toEqual([
      "Restart Session",
      "Coding Agent",
      "Open Replica's Folder",
      "AgentsCommander",
      "docs",
      "docs",
      "cli",
      "Open Matrix folder",
      "Unleash",
      "Close Session (Ctrl+Shift+W)",
      "Detach session",
      "Attach Telegram",
      "Add to Group",
      "Edit TASK title",
      "Clear task title",
    ]);

    click(document.querySelector('[data-ac-testid="replica.coord-session.menu.repo.2"]')!);

    await waitFor(() =>
      expect(fake.lastCall("open_in_explorer")?.args).toEqual({
        path: "C:\\Project\\.ac\\wg-2-dev-team\\repo-docs-secondary",
      }),
    );
    expect(replicaMenu()).toBeNull();
  });

  it("falls back to the row's configured repos when a same-name live session belongs to another project", async () => {
    const wrongLiveRepo = `${projectPath}\\.ac\\wg-2-dev-team\\repo-wrong-live`;
    const otherConfiguredRepo = `${otherProjectPath}\\.ac\\wg-2-dev-team\\repo-correct-fallback`;
    const fake = new FakeTransport();
    fake.onInvoke("new_project", (args) => ({
      path: args.path as string,
      registered: true,
      created: false,
    }));
    fake.onInvoke("discover_project", (args) => {
      const path = args.path as string;
      if (path === projectPath) return projectDiscoveryWithCoordinatorRepos(projectPath, [wrongLiveRepo]);
      if (path === otherProjectPath) return projectDiscoveryWithCoordinatorRepos(otherProjectPath, [otherConfiguredRepo]);
      throw new Error(`unexpected discovery path: ${path}`);
    });
    fake.resolve("open_in_explorer", null);
    sessionsStore.setSessions([
      coordSession({
        id: "same-name-other-project",
        workingDirectory: coordPath,
        gitRepos: [{ label: "wrong-live", sourcePath: wrongLiveRepo, branch: "main", dirty: null }],
      }),
    ]);
    rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
    await projectStore.createAndLoad(projectPath);
    await projectStore.createAndLoad(otherProjectPath);
    await waitFor(() => expect(rendered!.root.textContent).toContain("OtherProject"));

    contextMenu(findRow(findProjectPanel(rendered!.root, otherProjectPath), coordQuickRowTestId.replace("C-", "D-Other")));

    let items: HTMLButtonElement[] = [];
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).not.toContain("Restart Session");
      items = repoFolderActions(menu!);
      expect(items).toHaveLength(1);
      expect(repoFolderLabel(items[0])).toBe("correct-fallback");
      expect(items[0].title).toBe(otherConfiguredRepo);
    });

    click(items[0]);

    await waitFor(() =>
      expect(fake.lastCall("open_in_explorer")?.args).toEqual({
        path: otherConfiguredRepo,
      }),
    );
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(wrongLiveRepo);
  });

  it("renders repo folder actions for a gray inactive coordinator from configured repo paths", async () => {
    const repos = [
      `${projectPath}\\.ac\\wg-2-dev-team\\repo-AgentsCommander`,
      `${projectPath}\\.ac\\wg-2-dev-team\\repo-docs`,
    ];
    const fake = await setupPanel(
      [],
      projectDiscoveryWithCoordinatorRepos(projectPath, repos),
      "dev-webpage-ui"
    );

    contextMenu(findRow(rendered!.root, coordQuickRowTestId));

    let items: HTMLButtonElement[] = [];
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).not.toContain("Restart Session");
      items = repoFolderActions(menu!);
      expect(items).toHaveLength(2);
      expect(items.map(repoFolderLabel)).toEqual(["AgentsCommander", "docs"]);
      expect(items[0].title).toBe(repos[0]);
      expect(items[1].title).toBe(repos[1]);
      expect(menuButtonLabels(menu!)).toEqual([
        "Coding Agent",
        "Open Replica's Folder",
        "AgentsCommander",
        "docs",
        "Open Matrix folder",
        "Add to Group",
        "Edit TASK title",
        "Clear task title",
      ]);
    });

    click(items[1]);

    await waitFor(() =>
      expect(fake.lastCall("open_in_explorer")?.args).toEqual({
        path: repos[1],
      }),
    );
  });

  it("hides the Matrix folder action for a workgroup replica without identityPath", async () => {
    const fake = await setupPanel(
      [coordSession()],
      discovery({
        workgroups: [
          {
            name: "wg-2-dev-team",
            path: workgroupPath,
            task: null,
            taskTitle: "Context menu states",
            agents: [
              { name: "dev-webpage-ui", path: coordPath, repoPaths: [], isCoordinator: true },
              { name: "dev-rust", path: memberPath, repoPaths: [], isCoordinator: false },
            ],
          },
        ],
      })
    );

    contextMenu(findRow(rendered!.root, memberRowTestId));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(findMatrixFolderAction(menu!)).toBeNull();
      expect(findReplicaFolderAction(menu!)).not.toBeNull();
    });
    expect(fake.lastCall("open_in_explorer")).toBeUndefined();
  });

  it("opens the Matrix folder from an origin agent row", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findMatrixFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(originAgentPath);
    });
  });
});

describe("isTaskClean", () => {
  it("treats empty/missing and the exact Clean sentinel as clean", () => {
    expect(isTaskClean("")).toBe(true);
    expect(isTaskClean(null)).toBe(true);
    expect(isTaskClean(undefined)).toBe(true);
    expect(isTaskClean("   ")).toBe(true);
    expect(isTaskClean(" Clean ")).toBe(true);
    expect(isTaskClean("Clean")).toBe(true);
  });

  it("is case-sensitive and treats real titles as not clean (G4)", () => {
    expect(isTaskClean("clean")).toBe(false);
    expect(isTaskClean("CLEAN")).toBe(false);
    expect(isTaskClean("Cleanup")).toBe(false);
    expect(isTaskClean("Real")).toBe(false);
  });
});
