import { afterEach, beforeEach, expect } from "vitest";
import ResourceMonitorApp from "../../resource-monitor/App";
import { FakeTransport } from "./fake-transport";
import {
  baseSettings,
  click,
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  waitFor,
} from "./ui-harness";
import { resourceMonitorStore } from "../stores/resourceMonitor";
import { FILTER_DEBOUNCE_MS } from "../pid-filter";
import type {
  ResourceAgentGroupSnapshot,
  ResourceProcessSnapshot,
  ResourceSnapshot,
} from "../types";

// The integral Resource Monitor view: PID filter, search, sort with
// pinned expansions, the single counter, the process tree, and the kill
// dialog's keyboard and focus behaviour.
//
// Three helpers below carry most of the weight, and each exists against a
// specific way this suite could pass while proving nothing:
//   * the transport returns a DEEP CLONE every call, because setSnapshot
//     compares by reference — hand back the same object and every "survives the
//     next poll" assertion is vacuous. Test 0 guards that.
//   * settle() is a real wait past the debounce window. waitFor returns on its
//     FIRST passing sample, so against a condition that is already true before
//     the timer fires it returns immediately and proves nothing. No debounce
//     assertion here uses waitFor.
//   * must() throws on an absent node, so an assertion can never be satisfied
//     by querying nothing.

const MB = 1024 ** 2;

const process = (
  pid: number,
  overrides: Partial<ResourceProcessSnapshot> = {}
): ResourceProcessSnapshot => ({
  pid,
  name: `proc-${pid}.exe`,
  privateBytes: 32 * MB,
  workingSetBytes: 48 * MB,
  cpuPercent: 0.5,
  killAllowed: true,
  ...overrides,
});

/**
 * Three groups, each carrying a distinct shape this suite needs:
 *   session-a  a normal tree, fully observed, with real depths
 *   session-b  partially observed (descendantsObserved: false)
 *   session-c  terminated, unknown metrics, and a rootPid that is ABSENT from
 *              its own processes[] — the root-only match of 3.3
 */
export const baseSnapshot = (): ResourceSnapshot => ({
  capturedAt: "2026-09-19T08:30:00.000Z",
  overallState: "warn",
  monitorEnabled: true,
  activeAgentGroups: 2,
  maxConcurrentAgentGroups: 4,
  appPrivateBytes: 2 * 1024 ** 3,
  appWorkingSetBytes: 3 * 1024 ** 3,
  warnings: [],
  groups: [
    {
      sessionId: "session-a",
      name: "alpha-agent",
      workgroup: "wg-1-alpha",
      agent: "dev-rust",
      project: "ProjA",
      rootPid: 100,
      state: "running",
      descendantsObserved: true,
      processCount: 3,
      privateBytes: 300 * MB,
      workingSetBytes: 400 * MB,
      cpuPercent: 5,
      killAllowed: true,
      processes: [
        process(4242, { name: "node.exe", depth: 0 }),
        process(4243, { name: "child.exe", parentPid: 4242, depth: 2 }),
        process(4244, { name: "deep.exe", parentPid: 4243, depth: 9 }),
      ],
    },
    {
      sessionId: "session-b",
      name: "beta-agent",
      workgroup: "wg-2-beta",
      agent: "dev-ui",
      project: "ProjB",
      rootPid: 200,
      state: "running",
      descendantsObserved: false,
      processCount: 1,
      privateBytes: 100 * MB,
      workingSetBytes: 150 * MB,
      cpuPercent: 1,
      killAllowed: true,
      processes: [process(5120, { name: "python.exe" })],
    },
    {
      sessionId: "session-c",
      name: "gamma-agent",
      workgroup: "wg-3-gamma",
      agent: "dev-docs",
      project: "ProjC",
      rootPid: 300,
      state: "terminated",
      descendantsObserved: true,
      processCount: 1,
      privateBytes: null,
      workingSetBytes: null,
      cpuPercent: null,
      killAllowed: true,
      processes: [process(42, { name: "old.exe" })],
    },
  ],
});

/** Five evenly separated groups, for the pin tests only. Three rows cannot
 *  express "pinned at index 3 and 4, then the list shrinks to three". */
export const pinSnapshot = (): ResourceSnapshot => {
  const snapshot = baseSnapshot();
  snapshot.groups = [50, 40, 30, 20, 10].map((cpu, index) => ({
    sessionId: `p-${index + 1}`,
    name: `pin-${index + 1}`,
    workgroup: "wg-pin",
    agent: "dev-pin",
    project: "ProjPin",
    rootPid: 900 + index,
    state: "running",
    descendantsObserved: true,
    processCount: 1,
    privateBytes: cpu * MB,
    workingSetBytes: cpu * MB,
    cpuPercent: cpu,
    killAllowed: true,
    processes: [process(9000 + index)],
  })) satisfies ResourceAgentGroupSnapshot[];
  return snapshot;
};

/** Two groups tied on the metric, listed in DESCENDING sessionId order, so
 *  "kept snapshot order" and "sessionId ascending" are distinguishable. */
export const tieSnapshot = (): ResourceSnapshot => {
  const snapshot = pinSnapshot();
  snapshot.groups = snapshot.groups.slice(0, 2).map((group, index) => ({
    ...group,
    sessionId: index === 0 ? "tie-z" : "tie-a",
    name: index === 0 ? "tie-z" : "tie-a",
    cpuPercent: 7,
  }));
  return snapshot;
};

/** Twelve groups, so recorded pin indices run past 9 and a string ordering of
 *  them ("10" < "2") is distinguishable from a numeric one. CPU descends by
 *  index, so the CPU-desc order is n-00 .. n-11 and each group's recorded pin
 *  index equals its own number. */
export const numericPinSnapshot = (): ResourceSnapshot => {
  const snapshot = baseSnapshot();
  snapshot.groups = Array.from({ length: 12 }, (_, index) => ({
    sessionId: `n-${String(index).padStart(2, "0")}`,
    name: `numeric-${index}`,
    workgroup: "wg-numeric",
    agent: "dev-numeric",
    project: "ProjNumeric",
    rootPid: 7000 + index,
    state: "running" as const,
    descendantsObserved: true,
    processCount: 1,
    privateBytes: MB,
    workingSetBytes: MB,
    // Distinct values, so nothing here rests on the sessionId tie-break.
    cpuPercent: 120 - index * 10,
    killAllowed: true,
    processes: [process(8000 + index)],
  }));
  return snapshot;
};

export const DEFAULT_KILL_RESULT = {
  sessionId: "session-a",
  state: "terminated",
  quarantined: false,
  message: "resource group terminated and verified",
  blockedBySecurity: false,
  finalized: true,
};

interface Harness {
  fake: FakeTransport;
  state: { current: ResourceSnapshot; fail: boolean };
}

export function makeHarness(
  initial: ResourceSnapshot = baseSnapshot(),
  killHandler?: () => unknown
): Harness {
  const fake = new FakeTransport();
  const state = { current: initial, fail: false };
  fake.resolve("get_settings", baseSettings());
  fake.onInvoke("get_resource_snapshot", () => {
    if (state.fail) throw new Error("snapshot failed");
    // A DEEP CLONE, never the same object: setSnapshot compares by reference.
    return structuredClone(state.current);
  });
  fake.onInvoke("kill_resource_group", () =>
    killHandler ? killHandler() : DEFAULT_KILL_RESULT
  );
  return { fake, state };
}

/** Renders, then takes the polling timer out of the picture so every later
 *  snapshot change in a test is one the test asked for. */
export async function renderApp(
  harness: Harness,
  props: { embedded?: boolean } = {}
): Promise<{ root: HTMLElement; cleanup: () => void }> {
  const rendered = renderWithFakeTransport(
    () => <ResourceMonitorApp {...props} />,
    harness.fake
  );
  await waitFor(() => {
    expect(resourceMonitorStore.polling).toBe(true);
  });
  resourceMonitorStore.stopPolling();
  await resourceMonitorStore.refresh();
  return rendered;
}

export const advance = async (
  harness: Harness,
  mutate?: (snapshot: ResourceSnapshot) => void
): Promise<void> => {
  if (mutate) mutate(harness.state.current);
  await resourceMonitorStore.refresh();
};

/** A real wait, past the debounce window. Never a waitFor. */
export const settle = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, FILTER_DEBOUNCE_MS + 120));
  await Promise.resolve();
};

export const must = (root: HTMLElement, testid: string): HTMLElement => {
  const el = root.querySelector(`[data-ac-testid="${testid}"]`);
  if (!el) throw new Error(`missing ${testid}`);
  return el as HTMLElement;
};

export const maybe = (root: HTMLElement, testid: string): Element | null =>
  root.querySelector(`[data-ac-testid="${testid}"]`);

export const counter = (root: HTMLElement): string =>
  must(root, "resourceMonitor.filter.count").textContent ?? "";

export const order = (root: HTMLElement): string[] =>
  Array.from(root.querySelectorAll(".rm-group-row")).map((el) =>
    (el.getAttribute("data-ac-testid") ?? "").replace("resourceMonitor.group.", "")
  );

export const chips = (root: HTMLElement): HTMLElement[] =>
  Array.from(root.querySelectorAll<HTMLElement>(".rm-pid-chip"));

export const pidInput = (root: HTMLElement): HTMLInputElement =>
  must(root, "resourceMonitor.filter.pid.input") as HTMLInputElement;

export const searchInput = (root: HTMLElement): HTMLInputElement =>
  must(root, "resourceMonitor.filter.search.input") as HTMLInputElement;

/** `input()` from the shared harness is typed HTMLInputElement and dispatches
 *  an InputEvent, which a <select> onChange handler never receives. The sort
 *  FIELD is a select and the sort DIRECTION is a button, so they are driven
 *  differently on purpose. */
const selectOption = (el: HTMLSelectElement, value: string): void => {
  el.value = value;
  el.dispatchEvent(new Event("change", { bubbles: true }));
};

export const sortBy = async (root: HTMLElement, value: string): Promise<void> => {
  selectOption(must(root, "resourceMonitor.sort.field") as HTMLSelectElement, value);
  await Promise.resolve();
};

export const flipDirection = async (root: HTMLElement): Promise<void> => {
  click(must(root, "resourceMonitor.sort.direction"));
  await Promise.resolve();
};

export const typePid = async (root: HTMLElement, value: string): Promise<void> => {
  input(pidInput(root), value);
  await settle();
};

export const typeSearch = async (root: HTMLElement, value: string): Promise<void> => {
  input(searchInput(root), value);
  await settle();
};

export const key = (el: HTMLElement, init: KeyboardEventInit): KeyboardEvent => {
  const event = new KeyboardEvent("keydown", {
    bubbles: true,
    cancelable: true,
    ...init,
  });
  el.dispatchEvent(event);
  return event;
};

export function installIntegralViewHooks(): void {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resourceMonitorStore.stopPolling();
  });

  afterEach(() => {
    resourceMonitorStore.stopPolling();
    cleanupDom?.();
    cleanupDom = null;
  });
}
