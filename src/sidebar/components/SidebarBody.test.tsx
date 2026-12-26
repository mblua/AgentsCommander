// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { settingsStore } from "../../shared/stores/settings";
import type { RoomStopEntry } from "../../shared/room-stops";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings, click, contextMenu, discovery, installBrowserDomStubs, renderWithFakeTransport,
  resetUiStoresForTests, session,
} from "../../shared/testing/ui-harness";
import type { AcWorkgroup } from "../../shared/types";
import { projectStore } from "../stores/project";
import { roomStopsStore } from "../stores/room-stops";
import { sessionsStore } from "../stores/sessions";
import { sidebarViewStore } from "../stores/sidebar-view";
import { tempRoomsStore } from "../stores/temp-rooms";
import { declValue, scanRules, soleRuleBody } from "../styles/css-test-helpers";
import SidebarBody from "./SidebarBody";

// Under jsdom only a variable base keeps the file: URL that `readFileSync` accepts.
const moduleUrl = import.meta.url;
const PROJECT = "C:/Project";
const pathOf = (name: string) => `${PROJECT}/.ac/${name}`;
const ROOMS: AcWorkgroup[] = ["room-1", "room-2"].map((name) => ({
  name, path: pathOf(name), task: null,
  agents: [
    { name: "coord", path: `${pathOf(name)}/__agent_coord`, repoPaths: [], isCoordinator: true },
  ],
}));

let fake: FakeTransport;
let revision = 0;
const cleanups: (() => void)[] = [];
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The list as the backend sends it, with these flags for each room. */
const contentOf = (...flags: Partial<RoomStopEntry>[]) => ({
  revision: ++revision,
  rooms: flags.map((flag, index) => ({
    path: ROOMS[index].path, working: false, markedAt: 0,
    entry: { stoppedAt: 1, opened: false, dismissed: false, closedWhileWorking: false, ...flag },
  })),
});
const push = (...flags: Partial<RoomStopEntry>[]) =>
  fake.emitFromBackend("room_stops_changed", contentOf(...flags));

beforeEach(() => {
  resetUiStoresForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
  cleanups.push(installBrowserDomStubs());
  fake = new FakeTransport();
  fake.resolve("new_project", { path: PROJECT, registered: true, created: false });
  fake.resolve("discover_project", discovery({ workgroups: ROOMS }));
  sessionsStore.observeConnection({ state: "connected", generation: 0 });
});
afterEach(() => {
  cleanups.splice(0).reverse().forEach((cleanup) => cleanup());
  roomStopsStore.resetForTests();
  sidebarViewStore.resetForTests();
  tempRoomsStore.resetForTests();
  resetUiStoresForTests();
  vi.restoreAllMocks();
});

async function mount() {
  const [ready, setReady] = createSignal(false);
  const { root, cleanup } = renderWithFakeTransport(() => (
    <SidebarBody
      railProjects={[]} railSide="right" surface="embedded" scrollRef={() => {}} ready={ready()}
    />
  ), fake);
  cleanups.push(cleanup);
  await projectStore.createAndLoad(PROJECT);
  await settled();
  const get = <T extends HTMLElement>(selector: string) => root.querySelector<T>(selector)!;
  return {
    root,
    setReady,
    rooms: get<HTMLButtonElement>("#sidebar-rooms-tab"),
    updates: get<HTMLButtonElement>("#sidebar-updates-tab"),
    roomsPanel: get("#sidebar-rooms-panel"),
    updatesPanel: get("#sidebar-updates-panel"),
    count: () => root.querySelector(".updates-count"),
    order: () => root.querySelector<HTMLButtonElement>(".updates-order"),
  };
}

describe("tabs of the sidebar", () => {
  it("hides the rooms while Updates is chosen, without unmounting them", async () => {
    const { rooms, updates, roomsPanel, updatesPanel } = await mount();
    const project = roomsPanel.querySelector(".project-panel");
    expect(project).not.toBeNull();
    const looks = () => [
      rooms.getAttribute("aria-selected"), updates.getAttribute("aria-selected"),
      roomsPanel.hidden, updatesPanel.hidden,
    ];
    expect(looks()).toEqual(["true", "false", false, true]);
    click(updates);
    expect(looks()).toEqual(["false", "true", true, false]);
    expect(roomsPanel.querySelector(".project-panel")).toBe(project);
    click(rooms);
    expect(looks()).toEqual(["true", "false", false, true]);
    expect(roomsPanel.querySelector(".project-panel")).toBe(project);
  });

  it("draws the tabs above the list and out of the rail", async () => {
    const { root, roomsPanel } = await mount();
    const tablist = root.querySelector('[role="tablist"]')!;
    expect([...tablist.children].map((tab) => tab.getAttribute("role"))).toEqual(["tab", "tab"]);
    expect(tablist.closest(".workgroup-group-rail")).toBeNull();
    const bar = tablist.closest(".sidebar-view-bar")!;
    expect(bar.parentElement).toBe(roomsPanel.parentElement);
    expect(bar.nextElementSibling).toBe(roomsPanel);
  });

  it("counts the entries that were not dismissed, opened ones included", async () => {
    fake.onInvoke("room_stops_list", () => contentOf({}, {}));
    const { count, updates } = await mount();
    expect(count()?.textContent).toBe("2");
    expect(count()?.classList).not.toContain("zero");
    push({ opened: true }, {});
    expect(count()?.textContent).toBe("2");
    push({ opened: true }, { dismissed: true });
    expect(count()?.textContent).toBe("1");
    push({ dismissed: true }, { dismissed: true });
    expect(count()?.textContent).toBe("0");
    expect(count()?.classList).toContain("zero");
    expect(updates.title).toBe("Rooms that stopped working and you have not dismissed");
  });

  it("shows no number until the list is ready", async () => {
    let fail = (): void => {};
    fake.onInvoke("room_stops_list", () => new Promise((_resolve, reject) => {
      fail = () => reject(new Error("unavailable"));
    }));
    const { count } = await mount();
    expect(roomStopsStore.status()).toBe("loading");
    expect(count()).toBeNull();
    fail();
    await settled();
    expect(roomStopsStore.status()).toBe("error");
    expect(count()).toBeNull();
    push();
    expect(count()?.textContent).toBe("0");
  });

  it("offers the order only while Updates is chosen", async () => {
    const { updates, order } = await mount();
    expect(order()).toBeNull();
    click(updates);
    const looks = () => [order()?.textContent, order()?.title];
    expect(looks()).toEqual(["Oldest ⇅", "Show newest first"]);
    click(order()!);
    expect(sidebarViewStore.newestFirst()).toBe(true);
    expect(looks()).toEqual(["Newest ⇅", "Show oldest first"]);
    expect(order()?.tabIndex).toBe(0);
  });

  it.each([
    ["ArrowRight", "updates"], ["ArrowLeft", "updates"], ["End", "updates"], ["Home", "rooms"],
  ] as const)("moves from Rooms with %s to %s", async (key, expected) => {
    const tabs = await mount();
    tabs.rooms.focus();
    expect(document.activeElement).toBe(tabs.rooms);
    tabs.rooms.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    expect(sidebarViewStore.view()).toBe(expected);
    expect(document.activeElement).toBe(tabs[expected]);
    expect(tabs[expected].tabIndex).toBe(0);
  });

  it("leaves neither tabs nor lists in compact mode", () => {
    const css = readFileSync(new URL("../styles/updates.css", moduleUrl), "utf8");
    const rules = scanRules(css.replace(/\/\*[\s\S]*?\*\//g, ""));
    const body = soleRuleBody(rules, ".sidebar-compact .sidebar-segment");
    expect(declValue(body, "display")).toBe("none");
  });
});

describe("Updates while the interface starts", () => {
  const TEMP = "C:/config/temp-room-1";
  it.each([
    ["project", ROOMS[0].path, "room-1", ROOMS[0].agents[0].path, "room-1/coord"],
    ["temporary", TEMP, "temp-room-1", TEMP, "temp-room-1"],
  ])("never starts a second session of a live %s room", async (_kind, path, room, cwd, name) => {
    const live = session({ id: "live", name, workingDirectory: cwd, status: "idle" });
    const choice = { agentId: "codex", requestedProfile: null };
    fake.resolve("get_settings", {
      ...baseSettings({ agents: [{
        id: "codex", label: "Codex", command: "codex", color: "#d97706", envs: [],
        isolatedHome: false,
      }] }),
      tempRoomAgent: choice,
    });
    fake.resolve("discover_project", discovery({ workgroups: ROOMS.map((wg) => ({
      ...wg, agents: wg.agents.map((agent) => ({ ...agent, currentCodingAgentId: "codex" })),
    })) }));
    fake.resolve("list_temp_rooms", [{ name: "temp-room-1", path: TEMP, unleashed: false }]);
    fake.resolve("create_session", { ...live, id: "second" });
    const { entry } = contentOf({}).rooms[0];
    fake.resolve("room_stops_list", {
      revision: ++revision, rooms: [{ path, working: false, markedAt: 0, entry }],
    });
    const { root, updates, setReady } = await mount();
    await settingsStore.load();
    await tempRoomsStore.refresh();
    click(updates);
    const press = async () => {
      click(root.querySelector(`[data-ac-testid="updates.entry.${room}.main"]`)!);
      await settled();
      await settled();
    };
    await press();
    expect(fake.callsFor("create_session")).toEqual([]);

    sessionsStore.setSessions([live]);
    setReady(true);
    await press();
    expect(fake.callsFor("switch_session").map(({ args }) => args.id)).toEqual(["live"]);
    expect(fake.callsFor("create_session")).toEqual([]);
  });

  it("lets a click reopen a closed room once the sessions load", async () => {
    fake.resolve("room_stops_list", contentOf({}));
    const { root, updates, setReady } = await mount();
    click(updates);
    const main = root.querySelector('[data-ac-testid="updates.entry.room-1.main"]')!;
    expect(main.getAttribute("aria-disabled")).toBe("true");
    setReady(true);
    expect(main.getAttribute("aria-disabled")).toBe("false");
  });
});

describe("menu of an entry of Updates", () => {
  const OTHER = "C:/Other";
  const TEMP = "C:/config/temp-room-1";
  const otherRoom: AcWorkgroup = {
    name: "room-9", path: `${OTHER}/.ac/room-9`, task: null,
    agents: [{
      name: "coord", path: `${OTHER}/.ac/room-9/__agent_coord`, repoPaths: [], isCoordinator: true,
    }],
  };
  const openMenus = () => [...document.querySelectorAll<HTMLElement>(".session-context-menu")];
  const options = () => openMenus().map((menu) =>
    [...menu.querySelectorAll("button")].map((button) => button.textContent?.trim()));
  const option = (label: string) =>
    openMenus().flatMap((menu) => [...menu.querySelectorAll("button")])
      .find((button) => button.textContent?.includes(label))!;
  const rightClick = async (element: Element) => {
    contextMenu(element);
    await settled();
  };

  /** One stop in each kind of list: two projects and the temporary rooms. */
  async function mountMenus({ withSessions = true } = {}) {
    const cwds: [string, string, string][] = [
      ["room-1", "room-1/coord", ROOMS[0].agents[0].path],
      ["room-9", "room-9/coord", otherRoom.agents[0].path],
      ["temp-room-1", "temp-room-1", TEMP],
    ];
    if (withSessions) {
      sessionsStore.setSessions(cwds.map(([id, name, workingDirectory]) =>
        session({ id, name, workingDirectory, status: "idle" })));
    }
    fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
    fake.onInvoke("discover_project", ({ path }) =>
      discovery({ workgroups: path === OTHER ? [otherRoom] : ROOMS }));
    fake.resolve("list_temp_rooms", [{ name: "temp-room-1", path: TEMP, unleashed: false }]);
    fake.resolve("open_in_explorer", null);
    const { entry } = contentOf({}).rooms[0];
    fake.resolve("room_stops_list", {
      revision: ++revision,
      rooms: [ROOMS[0].path, otherRoom.path, TEMP].map((path) =>
        ({ path, working: false, markedAt: 0, entry })),
    });
    const mounted = await mount();
    await projectStore.createAndLoad(OTHER);
    mounted.setReady(true);
    await settled();
    const { root, rooms, updates } = mounted;
    return {
      ...mounted,
      tile: (room: string) => {
        click(rooms);
        return room === "temp-room-1"
          ? root.querySelector('[data-ac-testid="tempRoom.temp-room-1.row"]')!
          : [...root.querySelectorAll(".replica-item")].find((row) =>
            row.getAttribute("title")?.includes(`/${room}/`))!;
      },
      entry: (room: string) => {
        click(updates);
        return root.querySelector(`[data-ac-testid="updates.entry.${room}"]`)!;
      },
    };
  }

  it.each([
    ["project", "room-9", true, "Restart Session"],
    ["project", "room-9", false, "Coding Agent"],
    ["temporary", "temp-room-1", true, "Restart"],
    ["temporary", "temp-room-1", false, "Restart"],
  ])("is the one of the %s tile of %s (session: %s)", async (_k, room, withSessions, some) => {
    const { tile, entry } = await mountMenus({ withSessions });
    await rightClick(tile(room));
    const ofTile = options();
    expect(ofTile).toHaveLength(1);
    expect(ofTile[0].join()).toContain(some);
    click(document.body);
    expect(options()).toEqual([]);
    await rightClick(entry(room));
    expect(options()).toEqual(ofTile);
  });

  it.each([
    ["room-9", "Open Replica's Folder", otherRoom.agents[0].path],
    ["temp-room-1", "Folder", TEMP],
  ])("acts on %s, also while its list is collapsed", async (room, label, path) => {
    const { root, entry } = await mountMenus();
    for (const toggle of root.querySelectorAll(".project-header-main")) click(toggle);
    expect(root.querySelector(".replica-item")).toBeNull();
    await rightClick(entry(room));
    click(option(label));
    await settled();
    expect(fake.callsFor("open_in_explorer").map(({ args }) => args.path)).toEqual([path]);
    expect(options()).toEqual([]);
  });

  it("leaves only the last menu open, whichever list it belongs to", async () => {
    const { entry } = await mountMenus();
    // Found first: `entry` clicks the tab, and a click closes the menus.
    const targets = ["room-1", "room-9", "temp-room-1", "room-1"]
      .map((room) => ({ room, title: entry(room).querySelector(".update-entry-title")! }));
    for (const { room, title } of targets) {
      await rightClick(title);
      expect(openMenus()).toHaveLength(1);
      expect(openMenus()[0].innerHTML).toContain(room === "temp-room-1" ? "tempRoom." : room);
    }
  });

  it.each([
    ["Escape", () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }))],
    ["a click outside", () => click(document.body)],
    ["a right click on a button of the entry", () =>
      contextMenu(document.querySelector('[data-ac-testid="updates.entry.room-1.dismiss"]')!)],
  ])("closes with %s", async (_how, close) => {
    const { entry } = await mountMenus();
    await rightClick(entry("room-1"));
    expect(openMenus()).toHaveLength(1);
    close();
    await settled();
    expect(openMenus()).toEqual([]);
  });
});
