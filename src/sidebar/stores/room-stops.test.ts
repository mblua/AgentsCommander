// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __setTransportForTests } from "../../shared/ipc";
import type { RoomStopEntry, RoomStopRecord } from "../../shared/room-stops";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { discovery, resetUiStoresForTests, session } from "../../shared/testing/ui-harness";
import type { AcWorkgroup, CiState } from "../../shared/types";
import { projectStore } from "./project";
import { remoteActivityStore } from "./remote-activity";
import { roomStopsStore } from "./room-stops";
import { sessionsStore } from "./sessions";
import { tempRoomsStore } from "./temp-rooms";

const PROJECT = "C:/Project";
const ROOM = `${PROJECT}/.ac/room-1`;
const REPO = `${ROOM}/repo-main`;
const TEMP_ROOM = "C:/config/temp-room-tr01";
const STOP: RoomStopEntry = {
  stoppedAt: 1_000, opened: false, dismissed: false, closedWhileWorking: false,
};

const room: AcWorkgroup = {
  name: "room-1", path: ROOM, task: null,
  agents: [
    { name: "coord", path: `${ROOM}/__agent_coord`, repoPaths: [REPO], isCoordinator: true },
  ],
};
const record = (overrides: Partial<RoomStopRecord> = {}): RoomStopRecord => ({
  path: ROOM, working: false, markedAt: 500, entry: STOP, ...overrides,
});
const content = (revision: number, ...rooms: RoomStopRecord[]) => ({ revision, rooms });
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const stoppedPaths = () => roomStopsStore.entries().map(({ path }) => path);

function setCi(ci: CiState): void {
  remoteActivityStore.applyRemoteActivityUpdate({
    repoPaths: [REPO], ciStates: [ci], stalenessStates: ["unknown"], behindBy: [null],
  });
}

function setCoordinator(status: "idle" | { exited: number }): void {
  sessionsStore.setSessions([session({
    id: "coord", name: "room-1/coord", workingDirectory: room.agents[0].path, status,
  })]);
}

describe("roomStopsStore", () => {
  let fake: FakeTransport;
  let restore: () => void;
  let stop: (() => void) | undefined;

  beforeEach(() => {
    resetUiStoresForTests();
    roomStopsStore.resetForTests();
    vi.spyOn(console, "error").mockImplementation(() => {});
    fake = new FakeTransport();
    restore = __setTransportForTests(fake);
  });
  afterEach(() => {
    stop?.();
    stop = undefined;
    restore();
    roomStopsStore.resetForTests();
    tempRoomsStore.resetForTests();
    resetUiStoresForTests();
    vi.restoreAllMocks();
  });

  const connect = (generation: number) =>
    sessionsStore.observeConnection({ state: "connected", generation });
  const push = (...args: Parameters<typeof content>) =>
    fake.emitFromBackend("room_stops_changed", content(...args));

  async function start(): Promise<void> {
    connect(0);
    stop = roomStopsStore.start();
    await settled();
  }

  async function loadProject(): Promise<void> {
    fake.resolve("new_project", { path: PROJECT, registered: true, created: false });
    fake.resolve("discover_project", discovery({ workgroups: [room] }));
    await projectStore.createAndLoad(PROJECT);
  }

  describe("loading", () => {
    it("listens before it asks for the list", async () => {
      const order: string[] = [];
      const listen = fake.listen.bind(fake);
      fake.listen = (async (event, callback, options) => {
        await settled();
        order.push(event);
        return listen(event, callback, options);
      }) as FakeTransport["listen"];
      fake.onInvoke("room_stops_list", () => {
        order.push("room_stops_list");
        return content(1);
      });
      await start();
      await vi.waitFor(() => expect(roomStopsStore.status()).toBe("ready"));
      expect(order).toEqual(["room_stops_changed", "room_stops_list"]);
    });

    it("goes through error, loading and ready when the first request fails", async () => {
      expect(roomStopsStore.status()).toBe("loading");
      fake.reject("room_stops_list", "roomStopsUnavailable");
      await start();
      expect(roomStopsStore.status()).toBe("error");

      fake.resolve("room_stops_list", content(1, record()));
      const reloaded = roomStopsStore.reload();
      expect(roomStopsStore.status()).toBe("loading");
      await reloaded;
      expect(roomStopsStore.status()).toBe("ready");
      expect(roomStopsStore.records()).toEqual([record()]);
    });

    it("keeps the list and the status when a later request fails", async () => {
      fake.resolve("room_stops_list", content(1, record()));
      await start();
      fake.reject("room_stops_list", "roomStopsTimeout");
      await roomStopsStore.reload();
      expect(roomStopsStore.status()).toBe("ready");
      expect(roomStopsStore.records()).toEqual([record()]);
      expect(console.error).toHaveBeenCalledOnce();
    });

    it("asks again when the connection comes back", async () => {
      fake.resolve("room_stops_list", content(1));
      await start();
      expect(fake.callsFor("room_stops_list")).toHaveLength(1);
      sessionsStore.observeConnection({ state: "disconnected", generation: 0 });
      await settled();
      expect(fake.callsFor("room_stops_list")).toHaveLength(1);
      fake.resolve("room_stops_list", content(2, record()));
      connect(1);
      await settled();
      expect(fake.callsFor("room_stops_list")).toHaveLength(2);
      expect(roomStopsStore.records()).toEqual([record()]);
    });

    it("stops listening and asking once it is stopped", async () => {
      fake.resolve("room_stops_list", content(1));
      await start();
      stop?.();
      push(2, record());
      connect(1);
      await settled();
      expect(roomStopsStore.records()).toEqual([]);
      expect(fake.callsFor("room_stops_list")).toHaveLength(1);
    });
  });

  describe("order of the contents", () => {
    it("drops an older event", async () => {
      fake.resolve("room_stops_list", content(1));
      await start();
      push(3, record({ markedAt: 3 }));
      push(2, record({ markedAt: 2 }));
      expect(roomStopsStore.records()).toEqual([record({ markedAt: 3 })]);
    });

    it.each([
      ["room_stops_list", () => roomStopsStore.reload()],
      ["room_stops_mark", () => roomStopsStore.mark(ROOM, "opened")],
      ["room_stops_settle", () => roomStopsStore.settle(ROOM, 500, false)],
    ])("drops an answer of %s older than an event", async (cmd, call) => {
      fake.resolve("room_stops_list", content(1));
      await start();
      let answer: (value: unknown) => void = () => {};
      fake.onInvoke(cmd, () => new Promise((resolve) => { answer = resolve; }));
      const pending = call();
      await settled();
      push(3, record({ markedAt: 3 }));
      answer(content(2, record({ markedAt: 2 })));
      await pending;
      expect(roomStopsStore.records()).toEqual([record({ markedAt: 3 })]);
    });

    it("applies the answer of a mark and lets its error reach the caller", async () => {
      fake.resolve("room_stops_list", content(1, record()));
      await start();
      const dismissed = record({ entry: { ...STOP, dismissed: true } });
      fake.resolve("room_stops_mark", content(2, dismissed));
      await roomStopsStore.mark(ROOM, "dismissed");
      expect(roomStopsStore.records()).toEqual([dismissed]);
      fake.reject("room_stops_mark", "roomStopsTimeout");
      await expect(roomStopsStore.mark(ROOM, "restored")).rejects.toBe("roomStopsTimeout");
    });
  });

  describe("entries", () => {
    beforeEach(async () => {
      fake.resolve("room_stops_list", content(1));
      await start();
    });

    it("shows only stops, of loaded rooms, that are not working", async () => {
      push(2, record({ path: ROOM.replaceAll("/", "\\") }));
      expect(stoppedPaths()).toEqual([]);
      await loadProject();
      expect(stoppedPaths()).toEqual([ROOM.replaceAll("/", "\\")]);
      push(3, record({ working: true }));
      expect(stoppedPaths()).toEqual([]);
      push(4, record({ entry: null }));
      expect(stoppedPaths()).toEqual([]);
      push(5, record({ path: `${PROJECT}/.ac/room-2` }));
      expect(stoppedPaths()).toEqual([]);
    });

    it("shows the stop of a temporary room", async () => {
      push(2, record({ path: TEMP_ROOM }));
      expect(stoppedPaths()).toEqual([]);
      fake.resolve("list_temp_rooms", [
        { name: "temp-room-tr01", path: TEMP_ROOM, unleashed: false },
      ]);
      await tempRoomsStore.refresh();
      expect(stoppedPaths()).toEqual([TEMP_ROOM]);
    });

    it("hides a stop while CI runs and gives it back with its time", async () => {
      await loadProject();
      setCoordinator("idle");
      push(2, record());
      expect(roomStopsStore.visible()).toEqual([record()]);
      setCi("running");
      expect(roomStopsStore.visible()).toEqual([]);
      setCi("idle");
      expect(roomStopsStore.visible()).toEqual([record()]);
    });

    it("keeps the stop of a room without a live session while CI runs", async () => {
      await loadProject();
      push(2, record());
      setCi("running");
      expect(stoppedPaths()).toEqual([ROOM]);
      setCoordinator({ exited: 0 });
      expect(stoppedPaths()).toEqual([ROOM]);
    });

    it("splits the stops by dismissed", async () => {
      await loadProject();
      push(2, record());
      expect(roomStopsStore.visible()).toHaveLength(1);
      expect(roomStopsStore.dismissed()).toHaveLength(0);
      push(3, record({ entry: { ...STOP, dismissed: true } }));
      expect(roomStopsStore.visible()).toHaveLength(0);
      expect(roomStopsStore.dismissed()).toHaveLength(1);
    });
  });
});
