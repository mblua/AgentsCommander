import { expect, vi } from "vitest";
import type { AcWorkgroup, CiState, Session, WorkgroupGroupsConfig } from "../../shared/types";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { settingsStore } from "../../shared/stores/settings";
import {
  click,
  contextMenu,
  renderWithFakeTransport,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import { sessionsStore } from "../stores/sessions";
import { remoteActivityStore } from "../stores/remote-activity";
import { defaultGroupsConfig, exactGroupRegexForWorkgroup } from "../stores/workgroup-groups";
import RoomGroupRail from "../components/RoomGroupRail";
import { type RailDiagnosticRecord } from "../../shared/ipc";
import { type ProjectState } from "../stores/project";

export const projectPath = "C:\\Project";

export function diagnostics(fake: FakeTransport): RailDiagnosticRecord[] {
  return fake.callsFor("append_rail_diagnostic").map(call => call.args.record as RailDiagnosticRecord);
}

export function room(name: string): AcWorkgroup {
  return {
    name,
    path: `${projectPath}\\.ac\\${name}`,
    task: null,
    taskTitle: null,
    agents: [
      {
        name: "dev-webpage-ui",
        path: `${projectPath}\\.ac\\${name}\\__agent_dev-webpage-ui`,
        repoPaths: [],
        isCoordinator: true,
      },
    ],
  };
}

export function project(): ProjectState {
  return {
    path: projectPath,
    folderName: "Project",
    workgroups: [room("wg-1-dev-team"), room("wg-2-rust-team"), room("wg-3-docs-team")],
    agents: [],
    teams: [],
    loops: [],
    contextTemplateUpdates: [],
  };
}

export function otherProject(): ProjectState {
  const path = "C:\\OtherProject";
  const otherWg = (name: string): AcWorkgroup => ({
    name,
    path: `${path}\\.ac\\${name}`,
    task: null,
    taskTitle: null,
    agents: [],
  });
  return {
    path,
    folderName: "OtherProject",
    workgroups: [otherWg("wg-9-other-team")],
    agents: [],
    teams: [],
    loops: [],
    contextTemplateUpdates: [],
  };
}

export function groupsConfig(overrides: Partial<WorkgroupGroupsConfig> = {}): WorkgroupGroupsConfig {
  return {
    ...defaultGroupsConfig(),
    ...overrides,
    groups:
      overrides.groups ?? [
        { id: "ui", name: "UI", regex: exactGroupRegexForWorkgroup("wg-1-dev-team") },
        { id: "rust", name: "Rust", regex: exactGroupRegexForWorkgroup("wg-2-rust-team") },
      ],
  };
}

export function target<T extends Element>(testId: string): T {
  const element = document.querySelector<T>(`[data-ac-testid="${testId}"]`);
  if (!element) throw new Error(`Missing element ${testId}`);
  return element;
}

export function scopedTarget<T extends Element>(root: ParentNode, testId: string): T {
  const element = root.querySelector<T>(`[data-ac-testid="${testId}"]`);
  if (!element) throw new Error(`Missing scoped element ${testId}`);
  return element;
}

function projectRail(projectFolder: string): HTMLElement {
  return target(`workgroupGroups.rail.${projectFolder}`);
}

export function railButton(projectFolder: string, buttonKey: string): HTMLElement {
  return scopedTarget(projectRail(projectFolder), `workgroupGroups.button.${buttonKey}`);
}

export function pointer(
  el: Element | Window,
  type: "pointerdown" | "pointermove" | "pointerup" | "pointercancel" | "lostpointercapture",
  init: { clientX?: number; clientY?: number; button?: number; pointerId?: number } = {}
): void {
  const event = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: init.clientX ?? 10,
    clientY: init.clientY ?? 10,
    button: init.button ?? 0,
  });
  Object.defineProperty(event, "pointerId", { value: init.pointerId ?? 1 });
  Object.defineProperty(event, "pointerType", { value: "mouse" });
  Object.defineProperty(event, "isPrimary", { value: true });
  el.dispatchEvent(event);
}

export function mockRect(el: HTMLElement, top: number, height = 30): void {
  vi.spyOn(el, "getBoundingClientRect").mockReturnValue({
    x: 0,
    y: top,
    top,
    left: 0,
    right: 68,
    bottom: top + height,
    width: 68,
    height,
    toJSON: () => ({}),
  } as DOMRect);
}

export function lastUpdatedGroupIds(fake: FakeTransport): string[] | undefined {
  const config = fake.lastCall("update_project_groups")?.args.config as WorkgroupGroupsConfig | undefined;
  return config?.groups.map((group) => group.id);
}

export function changeCheckbox(input: HTMLInputElement, checked: boolean): void {
  input.checked = checked;
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

export function railButtonOrder(): string[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('[data-ac-testid^="workgroupGroups.button."]')
  ).map((button) => button.dataset.acTestid!.replace("workgroupGroups.button.", ""));
}

export function railDots(): string[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('[data-ac-testid^="workgroupGroups.dot."]')
  ).map((dot) => dot.dataset.acTestid!.replace("workgroupGroups.dot.", ""));
}

export async function openGroupsEditorFrom(el: Element): Promise<void> {
  contextMenu(el);
  await waitFor(() => expect(target("workgroupGroups.contextMenu").textContent).toContain("Edit"));
  click(target("workgroupGroups.contextMenu.edit"));
  await waitFor(() => expect(target("workgroupGroups.modal")).not.toBeNull());
  await settingsStore.load().catch(() => {});
}

/** A session that makes the given workgroup "working" (running dot class). */
export function replicaSession(roomName: string, overrides: Partial<Session> = {}): Session {
  return session({
    id: `session-${roomName}`,
    name: `${roomName}/dev-webpage-ui`,
    workingDirectory: `${projectPath}\\.ac\\${roomName}\\__agent_dev-webpage-ui`,
    status: "running",
    ...overrides,
  });
}

// The CI half of the rail. The replica's configured `repoPaths` carries
// the EXACT string the remote-activity payload is keyed by (the map normalizes
// nothing), and the store replaces the WHOLE map per update, so every repo of
// interest is published in ONE call.
export const ciRepoPath = (roomName: string): string => `${projectPath}\\.ac\\${roomName}\\repo-AgentsCommander`;

export function publishCi(entries: [string, CiState][]): void {
  remoteActivityStore.applyRemoteActivityUpdate({
    repoPaths: entries.map(([repoPath]) => repoPath),
    ciStates: entries.map(([, ci]) => ci),
    stalenessStates: entries.map(() => "current" as const),
    behindBy: entries.map(() => null),
  });
}

/** A project whose rooms carry a CI-capable repo; `coordinator: false` makes the
 *  room's only replica a non-coordinator, whose CI must count nowhere. */
export function ciProject(names: string[], coordinator = true): ProjectState {
  return {
    path: projectPath,
    folderName: "Project",
    workgroups: names.map((name) => ({
      name,
      path: `${projectPath}\\.ac\\${name}`,
      task: null,
      taskTitle: null,
      agents: [
        {
          name: "dev-webpage-ui",
          path: `${projectPath}\\.ac\\${name}\\__agent_dev-webpage-ui`,
          repoPaths: [ciRepoPath(name)],
          isCoordinator: coordinator,
        },
      ],
    })),
    agents: [],
    teams: [],
    loops: [],
    contextTemplateUpdates: [],
  };
}

export function createTwoProjectRailFake(): FakeTransport {
  const fake = new FakeTransport();
  fake.onInvoke("get_project_groups", (args) =>
    args.path === projectPath
      ? groupsConfig()
      : groupsConfig({ groups: [{ id: "other", name: "Other", regex: exactGroupRegexForWorkgroup("wg-9-other-team") }] })
  );
  return fake;
}

export function mountTwoProjectRail(fake: FakeTransport) {
  return renderWithFakeTransport(
    () => <RoomGroupRail projects={[project(), otherProject()]} />,
    fake
  );
}

export function createThreeGroupReorderConfig(): WorkgroupGroupsConfig {
  return groupsConfig({
    groups: [
      { id: "ui", name: "UI", regex: exactGroupRegexForWorkgroup("wg-1-dev-team") },
      { id: "rust", name: "Rust", regex: exactGroupRegexForWorkgroup("wg-2-rust-team") },
      { id: "docs", name: "Docs", regex: exactGroupRegexForWorkgroup("wg-3-docs-team") },
    ],
  });
}

export function mountPreparedRail(sessions?: Session[], allowUpdates = false) {
  const fake = new FakeTransport();
  fake.resolve("get_project_groups", groupsConfig());
  if (allowUpdates) fake.onInvoke("update_project_groups", (args) => args.config);
  if (sessions) sessionsStore.setSessions(sessions);
  return { fake, rendered: renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake) };
}

export function mountReorderRail(config = groupsConfig(), fake = new FakeTransport()) {
  fake.resolve("get_project_groups", config);
  return { fake, rendered: renderWithFakeTransport(() => <RoomGroupRail projects={[project()]} />, fake) };
}

export async function measureReorderTargets(includeDocs: true): Promise<{ projectRail: HTMLElement; ui: HTMLElement; rust: HTMLElement; docs: HTMLElement }>;
export async function measureReorderTargets(includeDocs?: false): Promise<{ projectRail: HTMLElement; ui: HTMLElement; rust: HTMLElement }>;
export async function measureReorderTargets(includeDocs = false) {
  await waitFor(() => expect(railButtonOrder()).toEqual(
    includeDocs ? ["all", "ungrouped", "ui", "rust", "docs"] : ["all", "ungrouped", "ui", "rust"]
  ));
  const projectRail = target<HTMLElement>("workgroupGroups.rail.Project");
  const ui = target<HTMLElement>("workgroupGroups.button.ui");
  const rust = target<HTMLElement>("workgroupGroups.button.rust");
  mockRect(projectRail, 0, includeDocs ? 200 : 160);
  mockRect(ui, 80);
  mockRect(rust, 114);
  if (includeDocs) {
    const docs = target<HTMLElement>("workgroupGroups.button.docs");
    mockRect(docs, 148);
    return { projectRail, ui, rust, docs };
  }
  return { projectRail, ui, rust };
}
