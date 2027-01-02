// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RoomStopRecord } from "../../shared/room-stops";
import { settingsStore } from "../../shared/stores/settings";
import { TEMP_ROOMS_GROUPS_KEY } from "../../shared/temp-rooms";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings, click, contextMenu, discovery, renderWithFakeTransport, session, waitFor,
} from "../../shared/testing/ui-harness";
import type { AcWorkgroup, Session } from "../../shared/types";
import { toastStore } from "../../shared/stores/toasts";
import {
  setPendingCoordinatorClose,
  __resetCoordinatorCloseInFlightForTests,
  __resetCoordinatorCloseModalHostForTests,
} from "../stores/coordinator-close";
import { projectStore } from "../stores/project";
import { projectCollapseStore } from "../stores/project-collapse";
import { roomStopsStore } from "../stores/room-stops";
import { sessionsStore } from "../stores/sessions";
import { sidebarFilter } from "../stores/sidebar-filter";
import { sidebarViewStore } from "../stores/sidebar-view";
import { tempRoomsStore } from "../stores/temp-rooms";
import { installProjectPanelHooks } from "./ProjectPanel.testkit";
import SidebarBody from "./SidebarBody";

const FOO = "/a/Foo";
const BAR = "/b/Bar";
// The key the backend gives to /a/Foo/.ac/room-1-x; `ReplicaBadges.test.tsx` uses the same one.
const ROOM_1_KEY = "439db738f9ae42e39c2a292e978450d0";

/** The worker goes first, so taking the first agent is not taking the orchestrator. */
const roomOf = (project: string, name: string): AcWorkgroup => ({
  name, path: `${project}/.ac/${name}`, task: null, taskTitle: `Task of ${name}`,
  agents: ["dev", "lead"].map((agent) => ({
    name: agent, path: `${project}/.ac/${name}/__agent_${agent}`, repoPaths: [],
    isCoordinator: agent === "lead",
  })),
});
const LIVE = roomOf(FOO, "room-1-x");
const CLOSED = roomOf(FOO, "room-2-x");
const OTHER = roomOf(BAR, "room-3-y");
const TEMP = { name: "temp-room-1", path: "/config/temp-room-1", unleashed: false };

const leadPath = (room: AcWorkgroup) => `${room.path}/__agent_lead`;
const leadSession = (room: AcWorkgroup): Session => session({
  id: `${room.name}-lead`, name: `${room.name}/lead`, workingDirectory: leadPath(room),
  status: "idle", isCoordinator: true,
});
const SESSIONS = [
  leadSession(LIVE), leadSession(OTHER),
  session({ id: "temp", name: TEMP.name, workingDirectory: TEMP.path, status: "idle" }),
];

const rect = (left: number, top: number, width: number, height: number): DOMRect => ({
  left, top, width, height, right: left + width, bottom: top + height, x: left, y: top,
  toJSON: () => ({}),
});
const EMPTY = rect(0, 0, 0, 0);
const ENTRY = rect(10, 50, 220, 60);

let fake: FakeTransport;
let entryRect: DOMRect;
const cleanups: (() => void)[] = [];

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));

const menus = () => [...document.querySelectorAll<HTMLElement>(".session-context-menu")];
/** The texts of the only open menu. */
const texts = () => {
  expect(menus()).toHaveLength(1);
  return [...menus()[0].querySelectorAll("button")]
    .map((option) => option.textContent!.replace(/\s+/g, " ").trim());
};
const stripIcon = (label: string) => label.replace(/^[^\p{L}\p{N}]+/u, "").trim();
const option = (text: string) =>
  [...menus()[0].querySelectorAll("button")].find((b) => b.textContent!.includes(text))!;

/** Menus start to listen for what closes them one task after they open. */
async function rightClick(target: Element): Promise<void> {
  contextMenu(target);
  await settled();
}
async function closeMenu(): Promise<void> {
  click(document.body);
  await settled();
  expect(menus()).toEqual([]);
}

describe("menu of an Updates entry", () => {
  installProjectPanelHooks();

  beforeEach(() => {
    setPendingCoordinatorClose(null);
    __resetCoordinatorCloseInFlightForTests();
    __resetCoordinatorCloseModalHostForTests();
    toastStore.clear();
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(console, "warn").mockImplementation(() => {});
    entryRect = ENTRY;
    // jsdom has no layout. The hooks above already size the rows and what contains them.
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
      function (this: Element) {
        if (this.classList.contains("update-entry")) return entryRect;
        if (!this.querySelector(".update-entry")) return EMPTY;
        return rect(0, 0, window.innerWidth, window.innerHeight);
      },
    );
    fake = new FakeTransport();
    const paths = [LIVE.path, CLOSED.path, OTHER.path, TEMP.path];
    const rooms: RoomStopRecord[] = paths.map((path) => ({
      path, working: false, markedAt: 0,
      entry: { stoppedAt: 1, opened: false, dismissed: false, closedWhileWorking: false },
    }));
    fake.resolve("room_stops_list", { revision: 1, rooms });
    fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
    fake.onInvoke("discover_project", ({ path }) =>
      discovery({ workgroups: path === FOO ? [LIVE, CLOSED] : [OTHER] }));
    fake.resolve("list_temp_rooms", [TEMP]);
    fake.resolve("get_settings", baseSettings());
    fake.resolve("get_project_groups", { groups: [], showAll: true, showUngrouped: true });
    fake.resolve("open_in_explorer", null);
    fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({
      workgroupRoot: String(workgroupRoot),
      task: null,
      taskTitle: "Clean",
      description: "",
      status: null,
      revision: "topic:1",
      statusRecord: null,
      tailIncomplete: false,
    }));
    fake.resolve("question_board_status", {
      openCount: 1,
      rooms: [{ roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Merge the PR?" }],
    });
    sessionsStore.observeConnection({ state: "connected", generation: 0 });
    sessionsStore.setSessions(SESSIONS);
  });
  afterEach(() => {
    cleanups.splice(0).reverse().forEach((cleanup) => cleanup());
    setPendingCoordinatorClose(null);
    __resetCoordinatorCloseInFlightForTests();
    __resetCoordinatorCloseModalHostForTests();
    toastStore.clear();
    roomStopsStore.resetForTests();
    sidebarViewStore.resetForTests();
    tempRoomsStore.resetForTests();
    vi.restoreAllMocks();
  });

  async function mount() {
    const { root, cleanup } = renderWithFakeTransport(() => (
      <SidebarBody
        railProjects={projectStore.projects} railSide="right" surface="embedded"
        scrollRef={() => {}} ready={true}
      />
    ), fake);
    cleanups.push(cleanup);
    await settingsStore.load();
    await projectStore.createAndLoad(FOO);
    await projectStore.createAndLoad(BAR);
    sidebarViewStore.show("updates");
    await waitFor(() => expect(root.querySelectorAll(".update-entry")).toHaveLength(4));
    const byId = (id: string) => root.querySelector<HTMLElement>(`[data-ac-testid="${id}"]`)!;
    return {
      byId,
      entry: (room: { name: string }) => byId(`updates.entry.${room.name}`),
      tile: (path: string) =>
        root.querySelector<HTMLElement>(`#sidebar-rooms-panel .replica-item[title="${path}"]`),
      header: (project: string) =>
        root.querySelector<HTMLElement>(`.project-header[title="${project}"]`)!,
      rail: () => byId("workgroupGroups.projectLabel.Foo"),
    };
  }
  /** What the menu of the row says, opened from `Rooms`. */
  async function tileTexts(tile: Element): Promise<string[]> {
    sidebarViewStore.show("rooms");
    await rightClick(tile);
    const expected = texts();
    await closeMenu();
    sidebarViewStore.show("updates");
    return expected;
  }

  describe("is the menu of the row", () => {
    const CASES = [
      ["a live room", LIVE, leadPath(LIVE), FOO, true],
      ["a room without a session", CLOSED, leadPath(CLOSED), FOO, false],
      ["a temporary room", TEMP, TEMP.path, TEMP_ROOMS_GROUPS_KEY, true],
    ] as const;

    it.each(CASES)("of %s, and neither marks nor opens it", async (
      _which, room, path, _project, restarts,
    ) => {
      const { entry, tile } = await mount();
      const expected = await tileTexts(tile(path)!);
      fake.clearCalls();
      await rightClick(entry(room));
      expect(texts()).toEqual(expected);
      expect(expected.length).toBeGreaterThan(3);
      expect(expected.some((text) => text.includes("Restart Session"))).toBe(restarts);
      expect(fake.callsFor("room_stops_mark")).toEqual([]);
      expect(fake.callsFor("switch_session")).toEqual([]);
      expect(fake.callsFor("create_session")).toEqual([]);
    });

    it.each(CASES)("of %s, also with its row out of Rooms", async (
      _which, room, path, project,
    ) => {
      const { entry, tile } = await mount();
      const expected = await tileTexts(tile(path)!);
      projectCollapseStore.setProjectCollapsed(project, true);
      expect(tile(path)).toBeNull();
      await rightClick(entry(room));
      expect(texts()).toEqual(expected);
      await closeMenu();

      projectCollapseStore.setProjectCollapsed(project, false);
      sidebarFilter.setPattern("matches-no-room");
      expect(tile(path)).toBeNull();
      await rightClick(entry(room));
      expect(texts()).toEqual(expected);
    });
  });

  it("belongs to the entry, not to the hidden row", async () => {
    const { entry, tile } = await mount();
    expect(tile(leadPath(LIVE))!.getBoundingClientRect().width).toBe(0);
    await rightClick(entry(LIVE));
    await frame();
    await frame();
    expect(menus()).toHaveLength(1);
    const halo = document.querySelector<HTMLElement>(".replica-menu-halo")!;
    expect([halo.style.left, halo.style.top, halo.style.width, halo.style.height])
      .toEqual(["10px", "50px", "220px", "60px"]);
    await closeMenu();

    entryRect = EMPTY;
    await rightClick(entry(LIVE));
    await frame();
    expect(menus()).toEqual([]);
  });

  it("acts on the room of its entry", async () => {
    const { entry } = await mount();
    const opened = () => fake.callsFor("open_in_explorer").map(({ args }) => args.path);
    for (const room of [LIVE, CLOSED, OTHER]) {
      await rightClick(entry(room));
      click(option("Open Replica's Folder"));
      await settled();
    }
    await rightClick(entry(TEMP));
    click(option("Open Room's Folder"));
    await settled();
    expect(opened()).toEqual([leadPath(LIVE), leadPath(CLOSED), leadPath(OTHER), TEMP.path]);
  });

  it.each(["dismiss", "board"])("does not open on the %s button", async (name) => {
    const { entry, byId } = await mount();
    const button = byId(`updates.entry.${LIVE.name}.${name}`);
    fake.clearCalls();
    await rightClick(button);
    expect(menus()).toEqual([]);
    // It still closes the menu of another entry.
    await rightClick(entry(OTHER));
    expect(menus()).toHaveLength(1);
    await rightClick(button);
    expect(menus()).toEqual([]);
    for (const command of ["room_stops_mark", "switch_session", "question_board_open"]) {
      expect(fake.callsFor(command)).toEqual([]);
    }
  });

  describe("is the only open menu", () => {
    it.each([LIVE, TEMP])("and closes with Escape or a click outside, in $name", async (room) => {
      const { entry } = await mount();
      await rightClick(entry(room));
      expect(menus()).toHaveLength(1);
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      expect(menus()).toEqual([]);
      await rightClick(entry(room));
      expect(menus()).toHaveLength(1);
      await closeMenu();
    });

    type Page = Awaited<ReturnType<typeof mount>>;
    type Place = [view: "rooms" | "updates", find: (page: Page) => Element, says: string];
    const FROM_LIVE: Place = ["updates", (page) => page.entry(LIVE), "Restart Session"];
    const FROM_OTHER: Place = ["updates", (page) => page.entry(OTHER), "Restart Session"];
    const FROM_TEMP: Place = ["updates", (page) => page.entry(TEMP), "Open Room's Folder"];
    const FROM_RAIL: Place = ["updates", (page) => page.rail(), "Edit"];
    const FROM_FOO: Place = ["rooms", (page) => page.header(FOO), "Remove Project"];
    const FROM_BAR: Place = ["rooms", (page) => page.header(BAR), "Remove Project"];
    const FROM_TILE: Place = ["rooms", (page) => page.tile(leadPath(LIVE))!, "Restart Session"];
    const FROM_TEMP_HEADER: Place =
      ["rooms", (page) => page.byId("tempRooms.header"), "Create new Temp Room"];

    it.each([
      ["an entry to one of another project", FROM_LIVE, FROM_OTHER],
      ["an entry to a temporary room", FROM_LIVE, FROM_TEMP],
      ["a temporary room to an entry", FROM_TEMP, FROM_LIVE],
      ["an entry to the rail", FROM_LIVE, FROM_RAIL],
      ["the rail to an entry", FROM_RAIL, FROM_LIVE],
      ["one project header to another", FROM_FOO, FROM_BAR],
      ["a row to the Temporary Rooms header", FROM_TILE, FROM_TEMP_HEADER],
    ])("from %s", async (_way, [view, first, firstSays], [, second, secondSays]) => {
      const page = await mount();
      sidebarViewStore.show(view);
      await rightClick(first(page));
      const [before] = menus();
      expect(texts().join()).toContain(firstSays);
      await rightClick(second(page));
      expect(texts().join()).toContain(secondSays);
      expect(menus()[0]).not.toBe(before);
      expect(before.isConnected).toBe(false);
    });

    it("and stays open after a right click inside its submenu", async () => {
      const { entry } = await mount();
      await rightClick(entry(LIVE));
      click(option("Add to Group"));
      await settled();
      const flyout = document.querySelector(".session-context-flyout")!;
      await rightClick(flyout.querySelector("button")!);
      expect(flyout.isConnected).toBe(true);
      expect(menus()).toHaveLength(1);
    });

    it("and nothing hears a click when no menu was open", async () => {
      const { entry } = await mount();
      const heard = vi.fn();
      window.addEventListener("click", heard, true);
      cleanups.push(() => window.removeEventListener("click", heard, true));
      await rightClick(entry(LIVE));
      expect(menus()).toHaveLength(1);
      expect(heard).not.toHaveBeenCalled();
      await rightClick(entry(OTHER));
      expect(heard).toHaveBeenCalledTimes(1);
    });
  });

  describe("Reset - Clean - Close", () => {
    const okOutcome = (overrides: Record<string, unknown> = {}) => ({
      closed: true,
      workingCount: 0,
      taskCleaned: true,
      taskError: null,
      clocksWarning: null,
      ...overrides,
    });

    it("places Reset - Clean - Close 3rd for an open project room in Updates", async () => {
      const { entry } = await mount();
      await rightClick(entry(LIVE));
      expect(texts().slice(0, 4).map(stripIcon)).toEqual([
        "Restart Session",
        "Coding Agent",
        "Reset - Clean - Close",
        "Open Replica's Folder",
      ]);
    });

    it(
      "places Reset - Clean - Close 2nd for a closed project room and runs coordinatorAt",
      async () => {
        const { entry } = await mount();
        fake.resolve("reset_clean_close_coordinator_at", okOutcome());
        fake.clearCalls();

        await rightClick(entry(CLOSED));
        expect(texts().slice(0, 3).map(stripIcon)).toEqual([
          "Coding Agent",
          "Reset - Clean - Close",
          "Open Replica's Folder",
        ]);

        click(option("Reset - Clean - Close"));
        expect(menus()).toEqual([]);
        await waitFor(() =>
          expect(fake.callsFor("reset_clean_close_coordinator_at")).toEqual([
            {
              cmd: "reset_clean_close_coordinator_at",
              args: { replicaPath: leadPath(CLOSED), confirmed: false },
            },
          ]),
        );
        await waitFor(() =>
          expect(fake.callsFor("task_get_snapshot_at")).toEqual([
            { cmd: "task_get_snapshot_at", args: { workgroupRoot: CLOSED.path } },
          ]),
        );
        expect(fake.callsFor("room_stops_mark")).toEqual([]);
      },
    );

    it("shows the busy modal over Updates for a closed room and confirms via coordinatorAt",
      async () => {
        const { entry } = await mount();
        fake.onInvoke("reset_clean_close_coordinator_at", ({ confirmed }) =>
          confirmed
            ? okOutcome()
            : okOutcome({ closed: false, workingCount: 2, taskCleaned: false }),
        );
        fake.clearCalls();

        await rightClick(entry(CLOSED));
        click(option("Reset - Clean - Close"));

        const modalQuery = () =>
          document.querySelector<HTMLElement>('[data-ac-testid="coordinatorClose.modal"]');
        await waitFor(() => expect(modalQuery()).not.toBeNull());
        const modal = modalQuery()!;
        const roomsPanel = document.querySelector("#sidebar-rooms-panel");
        expect(roomsPanel?.contains(modal)).toBe(false);
        expect(modal.textContent).toContain("Reset, clean, and close room?");
        expect(modal.textContent).toContain("2 team agents are still working.");

        click(document.querySelector('[data-ac-testid="coordinatorClose.confirm"]')!);
        await waitFor(() => expect(modalQuery()).toBeNull());
        await waitFor(() =>
          expect(
            fake
              .callsFor("reset_clean_close_coordinator_at")
              .filter((c) => c.args.confirmed === true),
          ).toEqual([
            {
              cmd: "reset_clean_close_coordinator_at",
              args: { replicaPath: leadPath(CLOSED), confirmed: true },
            },
          ]),
        );
        await waitFor(() =>
          expect(fake.callsFor("task_get_snapshot_at")).toEqual([
            { cmd: "task_get_snapshot_at", args: { workgroupRoot: CLOSED.path } },
          ]),
        );
        expect(fake.callsFor("room_stops_mark")).toEqual([]);
      },
    );

    it("omits Reset - Clean - Close on a temporary room in Updates", async () => {
      const { entry } = await mount();
      await rightClick(entry(TEMP));
      expect(texts().some((t) => t.includes("Reset - Clean - Close"))).toBe(false);
    });
  });
});
