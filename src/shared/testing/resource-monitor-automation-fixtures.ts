import { FakeTransport } from "./fake-transport";
import { baseSettings } from "./ui-harness";
import type { ResourceSnapshot } from "../types";

export const activeSnapshot = (): ResourceSnapshot => ({
  capturedAt: "2026-06-15T01:00:00.000Z",
  overallState: "warn",
  monitorEnabled: true,
  activeAgentGroups: 1,
  maxConcurrentAgentGroups: 1,
  appPrivateBytes: 2 * 1024 ** 3,
  appWorkingSetBytes: 3 * 1024 ** 3,
  warnings: ["Resource Monitor cap reached"],
  groups: [
    {
      sessionId: "session-1",
      name: "cap-one",
      workgroup: "wg-5-dev-team",
      agent: "dev-rust",
      project: "AgentsCommander_ac",
      rootPid: 100,
      state: "running",
      descendantsObserved: true,
      processCount: 1,
      privateBytes: 512 * 1024 ** 2,
      workingSetBytes: 768 * 1024 ** 2,
      cpuPercent: 1.2,
      killAllowed: true,
      processes: [
        {
          pid: 4242,
          name: "powershell.exe",
          privateBytes: 256 * 1024 ** 2,
          workingSetBytes: 300 * 1024 ** 2,
          cpuPercent: 0.4,
          killAllowed: true,
        },
      ],
    },
  ],
});

// Multiple groups spanning projects / workgroups / roles / states so the
// filter dimensions visibly change the rendered row count.
export const multiGroupSnapshot = (): ResourceSnapshot => {
  const snapshot = activeSnapshot();
  snapshot.activeAgentGroups = 2;
  snapshot.maxConcurrentAgentGroups = 3;
  snapshot.groups = [
    {
      ...snapshot.groups[0]!,
      sessionId: "session-1",
      name: "cap-one",
      workgroup: "wg-5-dev-team",
      agent: "dev-rust",
      project: "AgentsCommander_ac",
      state: "running",
    },
    {
      ...snapshot.groups[0]!,
      sessionId: "session-2",
      name: "cap-two",
      workgroup: "wg-9-other-team",
      agent: "tech-lead",
      project: "OtherProject_ac",
      state: "running",
    },
    {
      ...snapshot.groups[0]!,
      sessionId: "session-3",
      name: "cap-dead",
      workgroup: "wg-5-dev-team",
      agent: "shipper",
      project: "AgentsCommander_ac",
      state: "terminated",
    },
  ];
  return snapshot;
};

export const groupRowCount = (root: ParentNode): number =>
  root.querySelectorAll(".rm-group-row").length;

export function setupResourceMonitor(fake: FakeTransport, snapshot: ResourceSnapshot): void {
  fake.resolve("get_settings", baseSettings());
  fake.onInvoke("get_resource_snapshot", () => snapshot);
  fake.resolve("kill_resource_group", {
    sessionId: "session-1",
    state: "terminated",
    quarantined: false,
    message: "resource group terminated and verified",
    blockedBySecurity: false,
    finalized: true,
  });
}
