import { afterEach, beforeEach, expect, vi } from "vitest";
import ProjectPanel from "../components/ProjectPanel";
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
import type { AcDiscoveryResult, Session, TaskSnapshot } from "../../shared/types";
import { automationIdPart } from "../components/replica-repo-badges";

const projectPath = "C:\\Project";
const workgroupPath = `${projectPath}\\.ac\\wg-2-dev-team`;
const coordPath = `${workgroupPath}\\__agent_dev-webpage-ui`;
const memberPath = `${workgroupPath}\\__agent_dev-rust`;
const memberMatrixPath = `${projectPath}\\.ac\\_agent_dev-rust`;
const originAgentPath = `${projectPath}\\.ac\\_agent_dev-docs`;
const otherProjectPath = "D:\\OtherProject";
const otherWorkgroupPath = `${projectPath}\\.ac\\wg-3-other-team`;
const otherCoordPath = `${otherWorkgroupPath}\\__agent_dev-webpage-ui`;
const otherMemberPath = `${otherWorkgroupPath}\\__agent_dev-rust`;
// renderReplicaItem builds rowTestId() from rowContext + wg.name + replica.name
// via automationIdPart (which keeps these slugs verbatim). The non-coordinator
// member always renders in the "workgroups" section.
const memberRowTestId = "replica.row.workgroups.C-Project-.ac-wg-2-dev-team-__agent_dev-rust";
const otherRowTestId = "replica.row.workgroups.C-Project-.ac-wg-3-other-team-__agent_dev-rust";
const coordQuickRowTestId = "replica.row.quick.C-Project-.ac-wg-2-dev-team-__agent_dev-webpage-ui";

// taskTitle/task are parametrized so tests can drive the broom's
// snapshot-aware disable predicate across Clean/empty/real titles.
function sidebarSnapshot(root: string, overrides: Partial<TaskSnapshot> = {}): TaskSnapshot {
  return { workgroupRoot: root, task: "description", taskTitle: "USER title", description: "description",
    status: null, revision: "topic:0", statusRecord: null, tailIncomplete: false, ...overrides };
}

function projectDiscovery(
  taskTitle: string | null = "Context menu states",
  task: string | null = null
) {
  return discovery({
    workgroups: [
      {
        name: "wg-2-dev-team",
        path: workgroupPath,
        task,
        taskTitle,
        agents: [
          {
            name: "dev-webpage-ui",
            path: coordPath,
            identityPath: "../../_agent_dev-webpage-ui",
            repoPaths: [],
            isCoordinator: true,
          },
          {
            name: "dev-rust",
            path: memberPath,
            identityPath: "../../_agent_dev-rust",
            repoPaths: [],
            isCoordinator: false,
          },
        ],
      },
    ],
  });
}

function projectDiscoveryWithCoordinatorRepos(path: string, repoPaths: string[]): AcDiscoveryResult {
  const wgPath = `${path}\\.ac\\wg-2-dev-team`;
  const replicaPath = `${wgPath}\\__agent_dev-webpage-ui`;
  return discovery({
    workgroups: [
      {
        name: "wg-2-dev-team",
        path: wgPath,
        task: null,
        taskTitle: "Context menu states",
        agents: [
          {
            name: "dev-webpage-ui",
            path: replicaPath,
            identityPath: "../../_agent_dev-webpage-ui",
            repoPaths,
            isCoordinator: true,
          },
        ],
      },
    ],
  });
}

function coordSession(overrides: Partial<Session> = {}): Session {
  return session({
    id: "coord-session",
    name: "wg-2-dev-team/dev-webpage-ui",
    workingDirectory: coordPath,
    status: "running",
    isCoordinator: true,
    ...overrides,
  });
}

function memberSession(overrides: Partial<Session> = {}): Session {
  return session({
    id: "member-session",
    name: "wg-2-dev-team/dev-rust",
    workingDirectory: memberPath,
    status: "running",
    ...overrides,
  });
}

// A second workgroup for A->B menu-replacement tests. Same agent names
// as wg-2 but distinct paths, so rows and sessions stay unambiguous.
function otherSession(overrides: Partial<Session> = {}): Session {
  return session({
    id: "other-session",
    name: "wg-3-other-team/dev-rust",
    workingDirectory: otherMemberPath,
    status: "running",
    ...overrides,
  });
}

// wg-2-dev-team (same shape as projectDiscovery) plus wg-3-other-team.
function projectDiscoveryTwoWorkgroups(
  taskTitle: string | null = "Context menu states",
  task: string | null = null
): AcDiscoveryResult {
  return discovery({
    workgroups: [
      {
        name: "wg-2-dev-team",
        path: workgroupPath,
        task,
        taskTitle,
        agents: [
          {
            name: "dev-webpage-ui",
            path: coordPath,
            identityPath: "../../_agent_dev-webpage-ui",
            repoPaths: [],
            isCoordinator: true,
          },
          {
            name: "dev-rust",
            path: memberPath,
            identityPath: "../../_agent_dev-rust",
            repoPaths: [],
            isCoordinator: false,
          },
        ],
      },
      {
        name: "wg-3-other-team",
        path: otherWorkgroupPath,
        task: null,
        taskTitle: "Other team title",
        agents: [
          {
            name: "dev-webpage-ui",
            path: otherCoordPath,
            identityPath: "../../_agent_dev-webpage-ui",
            repoPaths: [],
            isCoordinator: true,
          },
          {
            name: "dev-rust",
            path: otherMemberPath,
            identityPath: "../../_agent_dev-rust",
            repoPaths: [],
            isCoordinator: false,
          },
        ],
      },
    ],
  });
}

function projectDiscoveryWithTeam(): AcDiscoveryResult {
  const result = projectDiscovery();
  return {
    ...result,
    teams: [
      {
        name: "team-alpha",
        coordinator: "dev-webpage-ui",
        agents: ["dev-webpage-ui", "dev-rust"],
      },
    ],
  };
}

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

type TelegramBotFixture = { id: string; label: string; color: string };
type TelegramBridgeFixture = {
  sessionId: string;
  botId: string;
  botLabel: string;
  color: string;
};

async function testBridgesStore() {
  const actual = await vi.importActual("../stores/bridges");
  return (
    actual as {
      bridgesStore: {
        setBridges: (bridges: TelegramBridgeFixture[]) => void;
      };
    }
  ).bridgesStore;
}

function replicaMenu(): HTMLElement | null {
  // Context menus render through a Portal into document.body, not the panel root.
  return document.querySelector<HTMLElement>(".session-context-menu");
}

// The Coding Agent item carries exactly one of the two testids.
const LIVE_CODING_AGENT = "replica.member-session.menu.coding-agent";
const INACTIVE_CODING_AGENT = `replica.inactive.${automationIdPart(memberPath)}.menu.coding-agent`;
function expectCodingAgentTestId(menu: HTMLElement, present: string, absent: string): HTMLButtonElement {
  const codingAgent = menu.querySelector<HTMLButtonElement>(`[data-ac-testid="${present}"]`);
  expect(codingAgent).not.toBeNull();
  expect(codingAgent!.getAttribute("data-ac-role")).toBe("menuitem");
  expect(codingAgent!.textContent).toContain("Coding Agent");
  expect(menu.querySelector(`[data-ac-testid="${absent}"]`)).toBeNull();
  return codingAgent!;
}

async function expectClickOpensPicker(codingAgent: HTMLButtonElement): Promise<void> {
  click(codingAgent);
  await waitFor(() => {
    expect(replicaMenu()).toBeNull();
    expect(document.querySelector(".agent-picker-eyebrow")).not.toBeNull();
  });
}

function findBroom(menu: HTMLElement): HTMLButtonElement | null {
  return (
    Array.from(menu.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Clear task title")
    ) ?? null
  );
}

// The Edit TASK title item (mirrors findBroom; no data-ac-testid).
function findEditTitleButton(menu: HTMLElement): HTMLButtonElement | null {
  return (
    Array.from(menu.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Edit TASK title")
    ) ?? null
  );
}

function findTitleInput(menu: HTMLElement): HTMLInputElement | null {
  return menu.querySelector<HTMLInputElement>(".session-context-title-input");
}

function findSaveTitleButton(menu: HTMLElement): HTMLButtonElement | null {
  return menu.querySelector<HTMLButtonElement>(".session-context-title-btn.save");
}

function findMatrixFolderAction(menu: HTMLElement): HTMLButtonElement | null {
  return (
    Array.from(menu.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Open Matrix folder")
    ) ?? null
  );
}

function findReplicaFolderAction(menu: HTMLElement): HTMLButtonElement | null {
  return (
    Array.from(menu.querySelectorAll("button")).find((b) =>
      b.textContent?.includes("Open Replica's Folder")
    ) ?? null
  );
}

function repoFolderActions(menu: HTMLElement): HTMLButtonElement[] {
  return Array.from(menu.querySelectorAll<HTMLButtonElement>(".session-context-repo-option"));
}

function repoFolderLabel(item: HTMLElement): string | null {
  return item.querySelector<HTMLElement>(".session-context-repo-label")?.textContent ?? null;
}

function menuButtonLabel(button: HTMLButtonElement): string {
  return (button.textContent ?? "")
    .trim()
    .replace(/\u203a/g, "")
    .replace(/^[^A-Za-z0-9]+/, "")
    .trim();
}

function menuButtonLabels(menu: HTMLElement): string[] {
  return Array.from(menu.querySelectorAll<HTMLButtonElement>("button")).map(menuButtonLabel);
}

function findRow(root: ParentNode, testId: string): HTMLElement {
  const el = root.querySelector<HTMLElement>(`[data-ac-testid="${testId}"]`);
  if (!el) throw new Error(`Row not found: ${testId}`);
  return el;
}

function findProjectPanel(root: ParentNode, path: string): HTMLElement {
  const panel = Array.from(root.querySelectorAll<HTMLElement>(".project-panel")).find((candidate) =>
    candidate.querySelector<HTMLElement>(".project-header")?.getAttribute("title") === path
  );
  if (!panel) throw new Error(`Project panel not found: ${path}`);
  return panel;
}

function findAgentRow(root: ParentNode, label: string): HTMLElement {
  const el = Array.from(root.querySelectorAll<HTMLElement>(".replica-item")).find((row) =>
    row.textContent?.includes(label)
  );
  if (!el) throw new Error(`Agent row not found: ${label}`);
  return el;
}

function findAgentsHeader(root: ParentNode): HTMLElement {
  const el = Array.from(root.querySelectorAll<HTMLElement>(".ac-wg-header")).find((row) =>
    row.textContent?.includes("Agents")
  );
  if (!el) throw new Error("Agents header not found");
  return el;
}

function findExactMenuButton(menu: HTMLElement, label: string): HTMLButtonElement | null {
  return (
    Array.from(menu.querySelectorAll<HTMLButtonElement>("button")).find((button) =>
      menuButtonLabel(button) === label
    ) ?? null
  );
}

function registerTaskPanelTransport({ fake, discoveryResult }: { fake: FakeTransport; discoveryResult: AcDiscoveryResult }): void {
  fake.resolve("new_project", { path: projectPath, registered: true, created: false });
  fake.resolve("discover_project", discoveryResult);
  fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => {
    const wg = discoveryResult.workgroups.find(wg => wg.path === workgroupRoot);
    return sidebarSnapshot(String(workgroupRoot), {
      taskTitle: wg?.taskTitle ?? null,
      description: wg?.task?.includes("stale body") ? "stale body text" : "",
    });
  });
  fake.resolve("task_clean", { workgroupRoot: workgroupPath, task: null });
  fake.resolve("task_clean_at", { workgroupRoot: workgroupPath, task: null });
  fake.resolve("open_in_explorer", null);
}

async function renderTaskPanel({ fake, sessions, expectedText }: { fake: FakeTransport; sessions: Session[]; expectedText: string }) {
  sessionsStore.setSessions(sessions);
  const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
  await projectStore.createAndLoad(projectPath);
  await waitFor(() => expect(rendered.root.textContent).toContain(expectedText));
  return rendered;
}

function registerTaskPanelLifecycle({ cleanupRendered }: { cleanupRendered: () => void }): void {
  let cleanupDom: (() => void) | null = null;
  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });
  afterEach(() => {
    cleanupRendered();
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });
}

function registerTaskPanelFixture({ onRendered }: { onRendered: (next: ReturnType<typeof renderWithFakeTransport> | null) => void }) {
  let rendered: ReturnType<typeof renderWithFakeTransport> | null = null;
  registerTaskPanelLifecycle({ cleanupRendered: () => {
    rendered?.cleanup();
    rendered = null;
    onRendered(null);
  } });
  return async function setupPanel(
    sessions: Session[] = [],
    discoveryResult: AcDiscoveryResult = projectDiscovery(),
    expectedText = "dev-rust"
  ): Promise<FakeTransport> {
    const fake = new FakeTransport();
    registerTaskPanelTransport({ fake, discoveryResult });
    rendered = await renderTaskPanel({ fake, sessions, expectedText });
    onRendered(rendered);
    return fake;
  };
}

async function assertBroomState({ root, disabled, title }: { root: ParentNode; disabled: boolean; title: string }): Promise<void> {
  contextMenu(findRow(root, memberRowTestId));
  let broom: HTMLButtonElement | null = null;
  await waitFor(() => {
    const menu = replicaMenu();
    expect(menu).not.toBeNull();
    broom = findBroom(menu!);
    expect(broom).not.toBeNull();
  });
  expect(broom!.disabled).toBe(disabled);
  expect(broom!.title).toBe(title);
}

export {
  projectPath,
  workgroupPath,
  coordPath,
  memberPath,
  memberMatrixPath,
  originAgentPath,
  otherProjectPath,
  otherWorkgroupPath,
  otherMemberPath,
  memberRowTestId,
  otherRowTestId,
  coordQuickRowTestId,
  sidebarSnapshot,
  projectDiscovery,
  projectDiscoveryWithCoordinatorRepos,
  coordSession,
  memberSession,
  otherSession,
  projectDiscoveryTwoWorkgroups,
  projectDiscoveryWithTeam,
  deferred,
  testBridgesStore,
  replicaMenu,
  LIVE_CODING_AGENT,
  INACTIVE_CODING_AGENT,
  expectCodingAgentTestId,
  expectClickOpensPicker,
  findBroom,
  findEditTitleButton,
  findTitleInput,
  findSaveTitleButton,
  findMatrixFolderAction,
  findReplicaFolderAction,
  repoFolderActions,
  repoFolderLabel,
  menuButtonLabels,
  findRow,
  findProjectPanel,
  findAgentRow,
  findAgentsHeader,
  findExactMenuButton,
  registerTaskPanelTransport,
  registerTaskPanelFixture,
  assertBroomState,
};
export type { TelegramBotFixture };
