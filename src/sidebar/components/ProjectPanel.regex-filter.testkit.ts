import { FakeTransport } from "../../shared/testing/fake-transport";
import { click, discovery } from "../../shared/testing/ui-harness";
import type { AcLoopSummary, AgentConfig } from "../../shared/types";

export const projectPath = String.raw`C:\Project`;
export const workgroupPath = String.raw`${projectPath}\.ac\wg-2-dev-team`;

export function projectDiscovery() {
  return discovery({
    agents: [],
    teams: [
      {
        name: "frontend-team",
        agents: ["AgentsCommander_ac/__agent_dev-webpage-ui"],
        coordinator: "AgentsCommander_ac/__agent_dev-webpage-ui",
      },
    ],
    workgroups: [
      {
        name: "wg-2-dev-team",
        path: workgroupPath,
        task: null,
        taskTitle: "Sidebar regex filter",
        agents: [
          {
            name: "dev-webpage-ui",
            path: String.raw`${workgroupPath}\__agent_dev-webpage-ui`,
            repoPaths: [],
            isCoordinator: true,
          },
          {
            name: "dev-rust",
            path: String.raw`${workgroupPath}\__agent_dev-rust`,
            repoPaths: [],
            isCoordinator: false,
          },
        ],
      },
    ],
  });
}

export function discoveryWithLoops(loops: AcLoopSummary[]) {
  return { ...projectDiscovery(), loops };
}

export function twoWorkgroupDiscovery() {
  return discovery({
    agents: [],
    teams: [],
    workgroups: [
      {
        name: "wg-2-dev-team",
        path: workgroupPath,
        task: null,
        taskTitle: "Sidebar regex filter",
        agents: [
          {
            name: "dev-webpage-ui",
            path: String.raw`${workgroupPath}\__agent_dev-webpage-ui`,
            repoPaths: [],
            isCoordinator: true,
          },
        ],
      },
      {
        name: "wg-3-ops-team",
        path: String.raw`${projectPath}\.ac\wg-3-ops-team`,
        task: null,
        taskTitle: "Ops rotation",
        agents: [
          {
            name: "ops-lead",
            path: String.raw`${projectPath}\.ac\wg-3-ops-team\__agent_ops-lead`,
            repoPaths: [],
            isCoordinator: true,
          },
        ],
      },
    ],
  });
}

export function findByTestId<T extends Element>(root: ParentNode, testId: string): T {
  const element = root.querySelector(`[data-ac-testid="${testId}"]`);
  if (!element) {
    throw new Error(`Element not found: ${testId}`);
  }
  return element as T;
}

/** The shared filter controls (row, magnifier, input), mounted in `beforeEach`. */
export function filterControls(root: ParentNode = document) {
  return {
    row: findByTestId<HTMLDivElement>(root, "sidebar.regexFilter.row"),
    toggle: findByTestId<HTMLButtonElement>(root, "sidebar.regexFilter.toggle"),
    filterInput: findByTestId<HTMLInputElement>(root, "sidebar.regexFilter.input"),
  };
}

/** Transport that loads the default test project. */
export function projectFake() {
  const fake = new FakeTransport();
  fake.resolve("new_project", { path: projectPath, registered: true, created: false });
  fake.resolve("discover_project", projectDiscovery());
  return fake;
}

/** Opens the shared filter with the magnifier and returns its controls. */
export function openFilter() {
  const controls = filterControls();
  click(controls.toggle);
  return controls;
}

/** Minimal valid coding-agent config so a session's `agentId` resolves to a
 *  badge label via settings (the `agent_label: None` runtime path). */
export function agentConfig(fields: Pick<AgentConfig, "id" | "label" | "command">): AgentConfig {
  return {
    color: "#888888",
    envs: [],
    isolatedHome: false,
    ...fields,
  };
}
