// @vitest-environment jsdom
import { createComponent, createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { centralViewStore, __resetCentralViewStoreForTests } from "../../main/stores/centralView";
import { homeStore } from "../../main/stores/home";
import { __setTransportForTests } from "../../shared/ipc";
import type { RoomStopRecord } from "../../shared/room-stops";
import {
  settingsStore, __disposeSettingsSubscriptionsForTests,
} from "../../shared/stores/settings";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings, discovery, installBrowserDomStubs, renderWithFakeTransport,
  resetUiStoresForTests, session,
} from "../../shared/testing/ui-harness";
import { initialSelection } from "../../shared/testing/session-selection";
import type { AcWorkgroup, CiState, Session } from "../../shared/types";
import SidebarApp from "../App";
import SidebarBody from "../components/SidebarBody";
import { projectStore } from "./project";
import { remoteActivityStore } from "./remote-activity";
import { acquireRoomActivityObserver } from "./room-activity";
import { roomStopsStore } from "./room-stops";
import { startRoomStopsRecorder } from "./room-stops-recorder";
import { sessionsStore } from "./sessions";
import { startTeamIdleWatcher } from "./team-idle-watcher";
import { tempRoomsStore } from "./temp-rooms";

const host = vi.hoisted(() => ({
  desktop: true,
  setFocus: (_focused: boolean): void => {},
}));
vi.mock("../../shared/platform", () => ({
  get isTauri() { return host.desktop; },
  get isBrowser() { return !host.desktop; },
  isWindows: false,
  isQuestionsPage: false,
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "main",
    isFocused: async () => true,
    onFocusChanged: async (callback: (event: { payload: boolean }) => void) => {
      host.setFocus = (payload) => callback({ payload });
      return () => {};
    },
  }),
}));
vi.mock("../../shared/sound", () => ({
  playTeamIdleBeep: vi.fn(), primeAudio: vi.fn(), setSoundsEnabled: vi.fn(),
}));
vi.mock("../audio-sink-warning", () => ({ checkAudioSink: vi.fn() }));
vi.mock("../components/ActionBar", () => ({ default: () => null }));
vi.mock("../components/RootAgentBanner", () => ({ default: () => null }));
vi.mock("../components/ProjectPanel", () => ({ default: () => null }));
vi.mock("../components/RoomGroupRail", () => ({ default: () => null }));
vi.mock("../components/TemporaryRoomsPanel", () => ({ default: () => null }));

const PROJECT = "C:/Project";
const ROOM = `${PROJECT}/.ac/room-1`;
const REPO = `${ROOM}/repo-main`;
const TEMP_ROOM = "C:/config/temp-room-tr01";
const NOW = 1_800_000_000_000;
const HOUR = 3_600_000;

const room: AcWorkgroup = {
  name: "room-1", path: ROOM, task: null,
  agents: [
    { name: "coord", path: `${ROOM}/__agent_coord`, repoPaths: [REPO], isCoordinator: true },
  ],
};
const coordinator = (waitingForInput: boolean): Session => session({
  id: "coord", name: "room-1/coord", workingDirectory: room.agents[0].path, waitingForInput,
});

/** The room-stops worker of the backend: one list, and a settle that confirms. */
class RoomStopsBackend {
  revision = 1;
  rooms = new Map<string, RoomStopRecord>();
  constructor(private readonly fake: FakeTransport) {
    fake.onInvoke("room_stops_list", () => this.content());
    this.confirm();
    fake.onInvoke("room_stops_mark", ({ path }) => {
      const stop = this.rooms.get(path as string);
      if (stop?.entry) this.set({ ...stop, entry: { ...stop.entry, opened: true } });
      return this.content();
    });
  }
  content() {
    return { revision: this.revision, rooms: [...this.rooms.values()] };
  }
  set(record: RoomStopRecord): void {
    this.rooms.set(record.path, record);
    this.revision += 1;
  }
  /** Marks the room as working and tells the interface. */
  mark(path: string, markedAt: number): void {
    this.set({ path, working: true, markedAt, entry: null });
    this.emit();
  }
  emit(): void {
    this.fake.emitFromBackend("room_stops_changed", this.content());
  }
  confirm(): void {
    this.fake.onInvoke("room_stops_settle", ({ path, viewed }) => {
      const entry = {
        stoppedAt: Date.now(), opened: false, dismissed: false, closedWhileWorking: false,
      };
      const markedAt = this.rooms.get(path as string)?.markedAt ?? 0;
      this.set({ path: path as string, working: false, markedAt, entry: viewed ? null : entry });
      return this.content();
    });
  }
  /** The command answers, but a session of the room still works. */
  refuse(): void {
    this.fake.onInvoke("room_stops_settle", () => this.content());
  }
}

let fake: FakeTransport;
let backend: RoomStopsBackend;
let restoreTransport: () => void;
let disposals: (() => void)[] = [];

const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const settles = () => fake.callsFor("room_stops_settle").map(({ args }) => args);

beforeEach(() => {
  vi.useFakeTimers({
    toFake: [
      "setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance", "Date",
    ],
    now: NOW,
  });
  host.desktop = true;
  resetUiStoresForTests();
  roomStopsStore.resetForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  fake = new FakeTransport();
  backend = new RoomStopsBackend(fake);
  restoreTransport = __setTransportForTests(fake);
  fake.resolve("get_settings", baseSettings());
});

afterEach(() => {
  for (const dispose of disposals.splice(0).reverse()) dispose();
  __disposeSettingsSubscriptionsForTests();
  __resetCentralViewStoreForTests();
  roomStopsStore.resetForTests();
  tempRoomsStore.resetForTests();
  resetUiStoresForTests();
  restoreTransport();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("room stops recorder", () => {
  function owned(start: () => () => void): () => void {
    const dispose = createRoot((disposeRoot) => {
      const stop = start();
      return () => { stop(); disposeRoot(); };
    });
    disposals.push(dispose);
    return dispose;
  }

  /** What the sidebar runs once its first session list is applied. */
  async function start(): Promise<() => void> {
    const stops = [
      acquireRoomActivityObserver, startTeamIdleWatcher,
      roomStopsStore.start, startRoomStopsRecorder,
    ].map(owned);
    await advance(0);
    return () => stops.reverse().forEach((stop) => stop());
  }

  function setCi(ci: CiState): void {
    remoteActivityStore.applyRemoteActivityUpdate({
      repoPaths: [REPO], ciStates: [ci], stalenessStates: ["unknown"], behindBy: [null],
    });
  }

  beforeEach(async () => {
    sessionsStore.observeConnection({ state: "connected", generation: 0 });
    fake.resolve("new_project", { path: PROJECT, registered: true, created: false });
    fake.resolve("discover_project", discovery({ workgroups: [room] }));
    await projectStore.createAndLoad(PROJECT);
    await settingsStore.load();
  });

  describe("when it confirms", () => {
    it.each([true, false])("waits 15 s after the stop, with the beep set to %s", async (beep) => {
      fake.resolve("get_settings", baseSettings({ teamIdleBeepEnabled: beep }));
      await settingsStore.load();
      sessionsStore.setSessions([coordinator(false)]);
      await start();
      backend.mark(ROOM, NOW - HOUR);
      await advance(1_000);
      sessionsStore.setSessionWaiting("coord", true);
      await advance(14_900);
      expect(settles()).toEqual([]);
      await advance(100);
      expect(settles()).toEqual([{ path: ROOM, markedAt: NOW - HOUR, viewed: false }]);
      expect(roomStopsStore.visible().map(({ path }) => path)).toEqual([ROOM]);
      await advance(HOUR);
      expect(settles()).toHaveLength(1);
    });

    it("waits 15 s from the mark while the room still looks quiet", async () => {
      sessionsStore.setSessions([coordinator(true)]);
      await start();
      backend.mark(ROOM, NOW);
      await advance(14_999);
      expect(settles()).toEqual([]);
      await advance(1);
      expect(settles()).toHaveLength(1);
    });

    it("drops the wait when the busy edge follows the mark", async () => {
      sessionsStore.setSessions([coordinator(true)]);
      await start();
      backend.mark(ROOM, NOW);
      await advance(2_000);
      sessionsStore.setSessionWaiting("coord", false);
      await advance(HOUR);
      expect(settles()).toEqual([]);
    });

    it("starts the wait again on a new mark", async () => {
      sessionsStore.setSessions([coordinator(true)]);
      await start();
      backend.mark(ROOM, NOW);
      await advance(10_000);
      backend.mark(ROOM, NOW + 10_000);
      await advance(14_999);
      expect(settles()).toEqual([]);
      await advance(1);
      expect(settles()).toEqual([{ path: ROOM, markedAt: NOW + 10_000, viewed: false }]);
    });

    it("follows the setting, also when the clock moved back", async () => {
      fake.resolve("get_settings", baseSettings({ roomIdleConfirmationSeconds: 3 }));
      await settingsStore.load();
      await start();
      backend.mark(ROOM, NOW + HOUR);
      await advance(2_999);
      expect(settles()).toEqual([]);
      await advance(1);
      expect(settles()).toHaveLength(1);
    });

    it("waits for CI that was running at the stop", async () => {
      sessionsStore.setSessions([coordinator(false)]);
      setCi("running");
      await start();
      backend.mark(ROOM, NOW);
      sessionsStore.setSessionWaiting("coord", true);
      await advance(60_000);
      expect(settles()).toEqual([]);
      setCi("idle");
      await advance(14_999);
      expect(settles()).toEqual([]);
      await advance(1);
      expect(settles()).toHaveLength(1);
    });

    it("hides the stop when CI shows up later, and gives it back with its time", async () => {
      sessionsStore.setSessions([coordinator(true)]);
      backend.mark(ROOM, NOW - HOUR);
      await start();
      const [before] = roomStopsStore.visible();
      expect(before?.entry.stoppedAt).toBe(NOW);
      await advance(30_000);
      setCi("running");
      expect(roomStopsStore.visible()).toEqual([]);
      await advance(60_000);
      setCi("idle");
      await advance(60_000);
      expect(roomStopsStore.visible()).toEqual([before]);
    });

    it("confirms a stop that was pending when the sidebar loads again", async () => {
      sessionsStore.setSessions([coordinator(true)]);
      const stop = await start();
      backend.mark(ROOM, NOW);
      await advance(5_000);
      stop();
      await advance(60_000);
      expect(settles()).toEqual([]);
      await start();
      expect(settles()).toEqual([{ path: ROOM, markedAt: NOW, viewed: false }]);
    });

    it("confirms the stop of a temporary room", async () => {
      fake.resolve("list_temp_rooms", [
        { name: "temp-room-tr01", path: TEMP_ROOM, unleashed: false },
      ]);
      await tempRoomsStore.refresh();
      await start();
      backend.mark(TEMP_ROOM, NOW);
      await advance(15_000);
      expect(settles()).toEqual([{ path: TEMP_ROOM, markedAt: NOW, viewed: false }]);
    });

    it("leaves a room that is not loaded alone", async () => {
      await start();
      backend.mark(`${PROJECT}/.ac/room-2`, NOW - HOUR);
      await advance(HOUR);
      expect(settles()).toEqual([]);
    });

    it("never confirms from a browser", async () => {
      host.desktop = false;
      await start();
      backend.mark(ROOM, NOW - HOUR);
      await advance(HOUR);
      expect(roomStopsStore.records()).toHaveLength(1);
      expect(settles()).toEqual([]);
    });

    it("confirms nothing until the sidebar is ready", async () => {
      backend.mark(ROOM, NOW - HOUR);
      const [ready, setReady] = createSignal(false);
      const rendered = renderWithFakeTransport(() => createComponent(SidebarBody, {
        railProjects: [], railSide: "right", surface: "embedded", scrollRef: () => {},
        get ready() { return ready(); },
      }), fake);
      disposals.push(rendered.cleanup);
      await advance(60_000);
      expect(roomStopsStore.records()).toHaveLength(1);
      expect(settles()).toEqual([]);
      setReady(true);
      await advance(0);
      expect(settles()).toHaveLength(1);
    });
  });

  describe("retries", () => {
    it.each([
      ["fails", () => fake.reject("room_stops_settle", "roomStopsTimeout")],
      ["leaves the room working", () => backend.refuse()],
    ])("tries again on its own when settle %s", async (_name, arrange) => {
      arrange();
      backend.mark(ROOM, NOW - HOUR);
      await start();
      expect(settles()).toHaveLength(1);
      let expected = 1;
      for (const seconds of [5, 10, 20, 40, 60, 60]) {
        await advance(seconds * 1000 - 1);
        expect(settles()).toHaveLength(expected);
        await advance(1);
        expected += 1;
        expect(settles()).toHaveLength(expected);
      }
      backend.confirm();
      await advance(60_000);
      expect(roomStopsStore.visible()).toHaveLength(1);
      await advance(HOUR);
      expect(settles()).toHaveLength(expected + 1);
    });

    it.each([
      ["the room works again", () => sessionsStore.setSessions([coordinator(false)])],
      ["the mark is new", () => backend.mark(ROOM, NOW + HOUR)],
      ["the record left working", () => {
        backend.set({ path: ROOM, working: false, markedAt: NOW - HOUR, entry: null });
        backend.emit();
      }],
      ["the sidebar goes away", () => disposals.splice(0).reverse().forEach((stop) => stop())],
    ])("stops trying when %s", async (_name, change) => {
      backend.refuse();
      backend.mark(ROOM, NOW - HOUR);
      await start();
      expect(settles()).toHaveLength(1);
      change();
      await advance(14_999);
      expect(settles()).toHaveLength(1);
    });
  });

  describe("a room in view", () => {
    async function look(): Promise<void> {
      sessionsStore.setSessions([coordinator(true)]);
      sessionsStore.setVisibleActiveIdForTests("coord");
      await start();
    }

    it.each([
      ["with the focus", true, () => {}],
      ["without the focus", false, () => host.setFocus(false)],
      ["behind the Question Board", false, () => centralViewStore.setInitialView("browser")],
      ["behind Home", false, () => homeStore.show()],
      ["with another session active", false, () =>
        sessionsStore.setVisibleActiveIdForTests("other")],
    ])("is viewed only on screen: %s", async (_name, viewed, arrange) => {
      await look();
      arrange();
      backend.mark(ROOM, NOW - HOUR);
      await advance(0);
      expect(settles()).toEqual([{ path: ROOM, markedAt: NOW - HOUR, viewed }]);
    });

    it("looks again on every attempt", async () => {
      await look();
      backend.refuse();
      backend.mark(ROOM, NOW - HOUR);
      await advance(0);
      host.setFocus(false);
      await advance(5_000);
      expect(settles().map(({ viewed }) => viewed)).toEqual([true, false]);
    });

    it("marks its stop as opened once the user looks at it", async () => {
      await look();
      host.setFocus(false);
      backend.mark(ROOM, NOW - HOUR);
      await advance(0);
      expect(roomStopsStore.visible()).toHaveLength(1);
      expect(fake.callsFor("room_stops_mark")).toEqual([]);
      host.setFocus(true);
      await advance(0);
      expect(fake.callsFor("room_stops_mark").map(({ args }) => args)).toEqual([
        { path: ROOM, mark: "opened" },
      ]);
      expect(roomStopsStore.visible()[0]?.entry.opened).toBe(true);
    });
  });
});

describe("first session list of the sidebar", () => {
  it("asks again after 250 ms when a session was created meanwhile", async () => {
    fake.resolve("get_settings", baseSettings({
      projectPaths: [PROJECT], projectPath: PROJECT,
    }));
    fake.resolve("open_project", { path: PROJECT, registered: true, created: false });
    fake.resolve("discover_project", discovery({ workgroups: [room] }));
    fake.resolve("get_project_groups", { groups: [], showAll: true, showUngrouped: true });
    fake.resolve("get_active_session", initialSelection());
    fake.resolve("get_update_status", null);
    fake.resolve("drain_session_warnings", []);
    fake.resolve("search_repos", []);
    fake.resolve("list_detached_sessions", []);
    fake.resolve("telegram_list_bridges", []);
    const answers: ((sessions: Session[]) => void)[] = [];
    fake.onInvoke("list_sessions", () => new Promise((resolve) => { answers.push(resolve); }));
    backend.mark(ROOM, NOW - HOUR);

    const disposeStubs = installBrowserDomStubs();
    const rendered = renderWithFakeTransport(
      () => createComponent(SidebarApp, { embedded: true }), fake,
    );
    disposals.push(disposeStubs, rendered.cleanup);
    for (let turn = 0; turn < 200 && answers.length === 0; turn += 1) await advance(0);
    expect(answers).toHaveLength(1);

    const other = session({ id: "other", name: "other", workingDirectory: "C:/other" });
    fake.emitFromBackend("session_created", other);
    // The profile refresh that follows a new session asks for its own list; it is not a retry.
    await advance(250);
    expect(answers).toHaveLength(2);
    answers[0]?.([]);
    await advance(249);
    expect(answers).toHaveLength(2);
    await advance(1);
    expect(answers).toHaveLength(3);
    expect(roomStopsStore.records()).toHaveLength(1);
    expect(settles()).toEqual([]);

    answers[2]?.([other, coordinator(true)]);
    await advance(0);
    expect(sessionsStore.sessions.map(({ id }) => id)).toEqual(["other", "coord"]);
    expect(settles()).toEqual([{ path: ROOM, markedAt: NOW - HOUR, viewed: false }]);
  });
});
