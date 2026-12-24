// @vitest-environment jsdom
//
// Non-stop watchdog client. Tests the pure detection (buildSnapshot) against
// seeded stores: the disparity signal is computed with the exact rail code
// (roomIsWorking + projectStore.projects), so this proves counter parity and
// the onset/clear flip. The alarm listener wiring in
// startNonStopWatchdogClient is driven below inside a Solid root with the
// FakeTransport seam; the createEffect + 10s keepalive path stays audited by
// review (team-idle-watcher convention).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRoot, onCleanup } from "solid-js";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { acquireRoomActivityObserver } from "../stores/room-activity";
import { NonStopAPI, __setTransportForTests } from "../../shared/ipc";
import {
  baseSettings,
  discovery,
  resetUiStoresForTests,
  session
} from "../../shared/testing/ui-harness";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import { tempRoomsStore } from "../stores/temp-rooms";
import { settingsStore } from "../../shared/stores/settings";
import {
  defaultGroupsConfig,
  defaultNonStop,
  workgroupGroupsStore
} from "../stores/workgroup-groups";
import type { CiState, NonStopGroupConfig } from "../../shared/types";
import { remoteActivityStore } from "../stores/remote-activity";
import { playNonStopAlarm, stopNonStopAlarm, stopAllNonStopAlarms } from "../../shared/sound";
import { buildSnapshot, startNonStopWatchdogClient } from "./non-stop-watchdog-client";

// Total on purpose: seed() reaches settingsStore.load(), whose last statement is
// setSoundsEnabled(...); a three-key factory would make it undefined and throw.
vi.mock("../../shared/sound", () => ({
  playNonStopAlarm: vi.fn(),
  stopNonStopAlarm: vi.fn(),
  stopAllNonStopAlarms: vi.fn(),
  setSoundsEnabled: vi.fn(),
  primeAudio: vi.fn(),
  playTeamIdleBeep: vi.fn(),
}));

const projectPath = "C:\\Project";
const wgPath = (name: string) => `${projectPath}\\.ac\\${name}`;
const agentPath = (name: string) => `${wgPath(name)}\\__agent_dev-webpage-ui`;

// Every room carries a CI-capable repo so a CI-only room can be seeded.
// The path is the EXACT string the remote-activity map is keyed by.
const ciRepoPath = (name: string) => `${wgPath(name)}\\repo-AgentsCommander`;

function wgDiscovery(names: string[] = ["wg-1-dev-team", "wg-2-dev-team"]) {
  return discovery({
    workgroups: names.map((name) => ({
      name,
      path: wgPath(name),
      task: null,
      agents: [
        {
          name: "dev-webpage-ui",
          path: agentPath(name),
          repoPaths: [ciRepoPath(name)],
          isCoordinator: true
        },
      ],
    })),
  });
}

/** The store replaces the WHOLE map per update, so all repos go in ONE call. */
function publishCi(entries: [string, CiState][]): void {
  remoteActivityStore.applyRemoteActivityUpdate({
    repoPaths: entries.map(([repoPath]) => repoPath),
    ciStates: entries.map(([, ci]) => ci),
    stalenessStates: entries.map(() => "current" as const),
    behindBy: entries.map(() => null),
  });
}

function workingSession(wgName: string) {
  return session({
    id: `s-${wgName}`,
    name: `${wgName}/dev-webpage-ui`,
    workingDirectory: agentPath(wgName),
    status: "running",
  });
}

async function seed(nonStop: NonStopGroupConfig | null, names?: string[]) {
  const fake = new FakeTransport();
  fake.resolve("new_project", { path: projectPath, registered: true, created: false });
  fake.resolve("get_settings", baseSettings());
  fake.resolve("discover_project", wgDiscovery(names));
  fake.resolve("get_project_groups", { ...defaultGroupsConfig(), nonStop });
  fake.resolve("non_stop_report", undefined);
  const restore = __setTransportForTests(fake);
  await settingsStore.load();
  await projectStore.createAndLoad(projectPath);
  await workgroupGroupsStore.ensureLoaded(projectPath);
  return restore;
}

const activeNonStop = (): NonStopGroupConfig => ({
  ...defaultNonStop(),
  show: true,
  regex: "^wg-",
  telegram: { enabled: true, botId: null },
});

describe("nonStopWatchdogClient buildSnapshot", () => {
  let restore: (() => void) | null = null;

  beforeEach(() => {
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
  });

  afterEach(() => {
    restore?.();
    restore = null;
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
  });

  it("flips disparity true<->false as a member goes not-working and recovers (parity with the rail counter)", async () => {
    restore = await seed(activeNonStop());

    // Both members working -> no disparity.
    sessionsStore.setSessions([workingSession("wg-1-dev-team"), workingSession("wg-2-dev-team")]);
    let snap = buildSnapshot();
    expect(snap).toHaveLength(1);
    expect(snap[0]).toMatchObject({
      disparity: false,
      working: 2,
      total: 2,
      notWorkingWorkgroups: []
    });

    // wg-2 goes not-working (session removed) -> disparity, counter 1/2.
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    snap = buildSnapshot();
    expect(snap[0]).toMatchObject({
      disparity: true,
      working: 1,
      total: 2,
      notWorkingWorkgroups: ["wg-2-dev-team"]
    });

    // Recovery -> disparity clears.
    sessionsStore.setSessions([workingSession("wg-1-dev-team"), workingSession("wg-2-dev-team")]);
    expect(buildSnapshot()[0]).toMatchObject({ disparity: false, working: 2, total: 2 });
  });

  it("does not report when the group is hidden, absent, or has no measures enabled", async () => {
    restore = await seed({ ...activeNonStop(), show: false });
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    expect(buildSnapshot()).toEqual([]); // hidden

    restore?.();
    workgroupGroupsStore.resetForTests();
    // Shown but no measures enabled -> silent by design.
    restore = await seed({ ...defaultNonStop(), show: true, regex: "^wg-" });
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    expect(buildSnapshot()).toEqual([]);

    restore?.();
    workgroupGroupsStore.resetForTests();
    restore = await seed(null); // absent slot
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    expect(buildSnapshot()).toEqual([]);
  });

  it("produces a byte-stable snapshot for unchanged state (the dedupe basis)", async () => {
    restore = await seed(activeNonStop());
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    expect(JSON.stringify(buildSnapshot())).toBe(JSON.stringify(buildSnapshot()));
  });

  it("a room waiting on CI is working: no disparity, no alert", async () => {
    restore = await seed(activeNonStop());

    // wg-1 has a working session, wg-2 only runs CI. Before the fix this reported
    // disparity: true / working: 1 / ["wg-2-dev-team"] and fired Telegram + beep.
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    publishCi([[ciRepoPath("wg-2-dev-team"), "running"]]);
    expect(buildSnapshot()[0]).toMatchObject({
      disparity: false,
      working: 2,
      total: 2,
      notWorkingWorkgroups: [],
    });

    // Control in the same run: with CI idle the old answer returns.
    publishCi([[ciRepoPath("wg-2-dev-team"), "idle"]]);
    expect(buildSnapshot()[0]).toMatchObject({
      disparity: true,
      working: 1,
      total: 2,
      notWorkingWorkgroups: ["wg-2-dev-team"],
    });
  });

  it("a single CI-only room reports no disparity, and a wholly idle group still does", async () => {
    restore = await seed(activeNonStop(), ["wg-1-dev-team"]);

    publishCi([[ciRepoPath("wg-1-dev-team"), "running"]]);
    expect(buildSnapshot()[0]).toMatchObject({
      disparity: false,
      working: 1,
      total: 1,
      notWorkingWorkgroups: [],
    });

    publishCi([]);
    expect(buildSnapshot()[0]).toMatchObject({
      disparity: true,
      working: 0,
      total: 1,
      notWorkingWorkgroups: ["wg-1-dev-team"],
    });
  });
});

describe("nonStopWatchdogClient alarm listener", () => {
  let restore: (() => void) | null = null;

  beforeEach(() => {
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
    vi.clearAllMocks();
  });

  afterEach(() => {
    restore?.();
    restore = null;
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
  });

  async function seedClient(): Promise<FakeTransport> {
    const transport = new FakeTransport();
    transport.resolve("new_project", { path: projectPath, registered: true, created: false });
    transport.resolve("get_settings", baseSettings());
    transport.resolve("discover_project", wgDiscovery());
    transport.resolve("get_project_groups", { ...defaultGroupsConfig(), nonStop: activeNonStop() });
    transport.resolve("non_stop_report", undefined);
    restore = __setTransportForTests(transport);
    await settingsStore.load();
    await projectStore.createAndLoad(projectPath);
    await workgroupGroupsStore.ensureLoaded(projectPath);
    return transport;
  }

  function startInRoot(): () => void {
    return createRoot((dispose) => {
      startNonStopWatchdogClient();
      return dispose;
    });
  }

  it("registers exactly one listener for the non_stop_alarm event", async () => {
    const fake = await seedClient();
    const dispose = startInRoot();

    expect(fake.listensFor("non_stop_alarm")).toHaveLength(1);

    dispose();
  });

  it("plays a start event with the project path and the reported seconds", async () => {
    const fake = await seedClient();
    const dispose = startInRoot();

    fake.emitFromBackend("non_stop_alarm", {
      projectPath: "C:\\P",
      groupName: "Alert me!",
      seconds: 7,
      action: "start",
    });

    expect(vi.mocked(playNonStopAlarm)).toHaveBeenCalledTimes(1);
    expect(vi.mocked(playNonStopAlarm)).toHaveBeenCalledWith("C:\\P", 7);

    dispose();
  });

  it("stops a stop event by project path and never plays", async () => {
    const fake = await seedClient();
    const dispose = startInRoot();

    fake.emitFromBackend("non_stop_alarm", {
      projectPath: "C:\\P",
      groupName: "",
      seconds: 0,
      action: "stop",
    });

    expect(vi.mocked(stopNonStopAlarm)).toHaveBeenCalledTimes(1);
    expect(vi.mocked(stopNonStopAlarm)).toHaveBeenCalledWith("C:\\P");
    expect(vi.mocked(playNonStopAlarm)).not.toHaveBeenCalled();

    dispose();
  });

  it.each([
    ["before the listener registers", false],
    ["after the listener registered", true],
  ] as const)(
    "cleanup stops every alarm and detaches the listener %s",
    async (_label, registered) => {
      const fake = await seedClient();
      const dispose = startInRoot();
      if (registered) await Promise.resolve();

      dispose();
      expect(vi.mocked(stopAllNonStopAlarms)).toHaveBeenCalledTimes(1);

      // Before registration the unlisten lands one microtask after dispose() via
      // the disposed latch; after it, onCleanup calls the stored unlisten directly.
      // advanceTimersByTime would not settle either because no timer is involved.
      await Promise.resolve();
      fake.emitFromBackend("non_stop_alarm", {
        projectPath: "C:\\P",
        groupName: "Alert me!",
        seconds: 7,
        action: "start",
      });

      expect(vi.mocked(playNonStopAlarm)).not.toHaveBeenCalled();
      expect(vi.mocked(stopNonStopAlarm)).not.toHaveBeenCalled();
    }
  );

  it("does not play anything before an event arrives", async () => {
    await seedClient();
    const dispose = startInRoot();

    expect(vi.mocked(playNonStopAlarm)).not.toHaveBeenCalled();

    dispose();
  });
});

describe("confirmed activity report effect", () => {
  let restore: () => void;
  let dispose: () => void;
  beforeEach(() => {
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
  });
  afterEach(() => {
    dispose?.();
    restore?.();
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });
  it("reports at expiry, keepalive cannot reset it, removal omits the group and cleanup stops reports", async () => {
    restore = await seed(activeNonStop(), ["wg-1-dev-team"]);
    vi.useFakeTimers({
      toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance"]
    });
    sessionsStore.setSessions([workingSession("wg-1-dev-team")]);
    const report = vi.spyOn(NonStopAPI, "report");
    dispose = createRoot((d) => {
      onCleanup(acquireRoomActivityObserver());
      startNonStopWatchdogClient();
      return d;
    });
    const last = () => report.mock.calls[report.mock.calls.length - 1][0];
    expect(last()[0]).toMatchObject({ working: 1, disparity: false });
    const initial = report.mock.calls.length;
    sessionsStore.setSessions([]);
    vi.advanceTimersByTime(10000);
    expect(report).toHaveBeenCalledTimes(initial + 1);
    expect(last()[0]).toMatchObject({ working: 1, disparity: false });
    vi.advanceTimersByTime(4999);
    expect(last()[0].working).toBe(1);
    vi.advanceTimersByTime(1);
    expect(report).toHaveBeenCalledTimes(initial + 2);
    expect(last()[0]).toMatchObject({
      working: 0,
      disparity: true,
      notWorkingWorkgroups: ["wg-1-dev-team"]
    });
    projectStore.clear();
    expect(last()).toEqual([]);
    vi.advanceTimersByTime(10000);
    expect(last()).toEqual([]);
    dispose();
    const count = report.mock.calls.length;
    vi.advanceTimersByTime(30000);
    expect(report).toHaveBeenCalledTimes(count);
  });
});

// The Temporary Rooms group set feeds the watchdog like a project.
describe("buildSnapshot - temp rooms", () => {
  const TEMP_PATH = "agentscommander://temp-rooms";
  const ROOM = { name: "temp-room-tr01", path: "/cfg/temp-room-tr01", unleashed: false };
  let restore: (() => void) | null = null;

  async function seedTemp(rooms: (typeof ROOM)[]) {
    restore = await seed(activeNonStop());
    const fake = new FakeTransport();
    fake.resolve("list_temp_rooms", rooms);
    fake.resolve("get_temp_room_groups", {
      ...defaultGroupsConfig(),
      nonStop: {
        ...defaultNonStop(),
        show: true,
        regex: "^(temp-room-tr01)$",
        sound: { enabled: true, seconds: 5 },
      },
    });
    const prev = restore;
    const back = __setTransportForTests(fake);
    restore = () => {
      back();
      prev();
    };
    await tempRoomsStore.refresh();
    await workgroupGroupsStore.ensureLoaded(TEMP_PATH);
  }

  beforeEach(() => {
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
    tempRoomsStore.resetForTests();
  });
  afterEach(() => {
    restore?.();
    restore = null;
    resetUiStoresForTests();
    workgroupGroupsStore.resetForTests();
    tempRoomsStore.resetForTests();
  });

  it("a temp room in Alert me! with no session is one not-working entry", async () => {
    await seedTemp([ROOM]);
    const temp = buildSnapshot().filter((r) => r.projectPath === TEMP_PATH);
    expect(temp).toHaveLength(1);
    expect(temp[0]).toMatchObject({ total: 1, working: 0, notWorkingWorkgroups: [ROOM.name] });
  });

  it("a working session at the room path counts as working", async () => {
    await seedTemp([ROOM]);
    sessionsStore.setSessions([
      session({ id: "t1", name: ROOM.name, workingDirectory: ROOM.path, status: "running" }),
    ]);
    const temp = buildSnapshot().find((r) => r.projectPath === TEMP_PATH);
    expect(temp).toMatchObject({ total: 1, working: 1, notWorkingWorkgroups: [] });
  });

  it("no temp rooms: no temp entry, the project entry is unchanged", async () => {
    await seedTemp([]);
    const snap = buildSnapshot();
    expect(snap.map((r) => r.projectPath)).toEqual([projectPath]);
  });
});
