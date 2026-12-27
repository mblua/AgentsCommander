// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { settingsStore } from "../../shared/stores/settings";
import type { RoomStopEntry } from "../../shared/room-stops";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings, click, discovery, installBrowserDomStubs, renderWithFakeTransport,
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
  const CHOICE = { agentId: "codex", requestedProfile: null };

  beforeEach(() => {
    fake.resolve("get_settings", {
      ...baseSettings({ agents: [{
        id: "codex", label: "Codex", command: "codex", color: "#d97706", envs: [],
        isolatedHome: false,
      }] }),
      tempRoomAgent: CHOICE,
    });
    fake.resolve("discover_project", discovery({ workgroups: ROOMS.map((wg) => ({
      ...wg, agents: wg.agents.map((agent) => ({ ...agent, currentCodingAgentId: "codex" })),
    })) }));
    fake.onInvoke("room_stops_mark", () => contentOf({ opened: true }));
    fake.resolve("switch_session", null);
  });
  const pressEntry = async (root: HTMLElement, room: string) => {
    click(root.querySelector(`[data-ac-testid="updates.entry.${room}.main"]`)!);
    await settled();
    await settled();
  };

  it.each([
    ["project", ROOMS[0].path, "room-1", ROOMS[0].agents[0].path, "room-1/coord"],
    ["temporary", TEMP, "temp-room-1", TEMP, "temp-room-1"],
  ])("never starts a second session of a live %s room", async (_kind, path, room, cwd, name) => {
    const live = session({ id: "live", name, workingDirectory: cwd, status: "idle" });
    fake.resolve("list_temp_rooms", [{ name: "temp-room-1", path: TEMP, unleashed: false }]);
    fake.resolve("create_session", { ...live, id: "second" });
    const { entry } = contentOf({}).rooms[0];
    const list = {
      revision: ++revision, rooms: [{ path, working: false, markedAt: 0, entry }],
    };
    fake.resolve("room_stops_list", list);
    fake.resolve("room_stops_mark", list);
    const { root, updates, setReady } = await mount();
    await settingsStore.load();
    await tempRoomsStore.refresh();
    click(updates);
    await pressEntry(root, room);
    expect(fake.callsFor("create_session")).toEqual([]);

    sessionsStore.setSessions([live]);
    setReady(true);
    await pressEntry(root, room);
    expect(fake.callsFor("switch_session").map(({ args }) => args.id)).toEqual(["live"]);
    expect(fake.callsFor("create_session")).toEqual([]);
  });

  it("reopens a closed room once the sessions load", async () => {
    fake.resolve("room_stops_list", contentOf({}));
    fake.resolve("create_session", session({ id: "created" }));
    const { root, updates, setReady } = await mount();
    await settingsStore.load();
    click(updates);
    await pressEntry(root, "room-1");
    expect(fake.callsFor("create_session")).toEqual([]);
    setReady(true);
    await pressEntry(root, "room-1");
    expect(fake.callsFor("create_session").map(({ args }) => args.cwd))
      .toEqual([ROOMS[0].agents[0].path]);
  });
});
