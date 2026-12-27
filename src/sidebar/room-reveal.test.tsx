// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  registerCompactHostForTests, installBrowserDomStubs, installDeterministicAnimationFrames,
  renderWithFakeTransport, resetUiStoresForTests, session, discovery,
} from "../shared/testing/ui-harness";
import { FakeTransport } from "../shared/testing/fake-transport";
import { setSidebarCompactMode, sidebarCompact } from "../shared/sidebar-compact";
import { toastStore } from "../shared/stores/toasts";
import type { AcWorkgroup, WorkgroupGroupsConfig } from "../shared/types";
import SidebarBody from "./components/SidebarBody";
import { revealRoom } from "./room-reveal";
import { projectCollapseStore } from "./stores/project-collapse";
import { projectStore } from "./stores/project";
import { declValue, scanRules } from "./styles/css-test-helpers";
import { roomStopsStore } from "./stores/room-stops";
import { sessionsStore } from "./stores/sessions";
import { sidebarFilter } from "./stores/sidebar-filter";
import { sidebarViewStore } from "./stores/sidebar-view";
import { tempRoomsStore } from "./stores/temp-rooms";
import {
  defaultGroupsConfig, defaultNonStop, workgroupGroupsStore,
} from "./stores/workgroup-groups";

const moduleUrl = import.meta.url;
const PROJECT = "C:/Project";
const TEMP = "C:/config/temp-room-tr01";
const agent = (room: string, name: string, isCoordinator: boolean) => ({
  name, path: `${room}/__agent_${name}`, repoPaths: [], isCoordinator,
});
const ROOMS: AcWorkgroup[] = ["room-1", "room-2"].map((name) => {
  const path = `${PROJECT}/.ac/${name}`;
  return {
    name, path, task: null, agents: [agent(path, "coord", true), agent(path, "dev", false)],
  };
});
const DEV = ROOMS[1].agents[1].path;

let fake: FakeTransport;
let frames: ReturnType<typeof installDeterministicAnimationFrames>;
let root: HTMLElement;
const scrolled = vi.fn();
const cleanups: (() => void)[] = [];

async function mount(options: { config?: Partial<WorkgroupGroupsConfig>; style?: string } = {}) {
  fake.resolve("get_project_groups", { ...defaultGroupsConfig(), ...options.config });
  const style = document.createElement("style");
  style.textContent = options.style ?? "";
  document.head.append(style);
  const view = renderWithFakeTransport(() => (
    <SidebarBody
      railProjects={[]} railSide="right" surface="embedded" scrollRef={() => {}} ready={true}
    />
  ), fake);
  root = view.root;
  cleanups.push(view.cleanup, () => style.remove());
  await projectStore.createAndLoad(PROJECT);
  await workgroupGroupsStore.ensureLoaded(PROJECT);
  await tempRoomsStore.refresh();
  sessionsStore.setSessions(ROOMS.map((room) => session({
    id: room.name, name: `${room.name}/dev`, workingDirectory: room.agents[1].path,
  })));
  sessionsStore.setVisibleActiveIdForTests("room-2");
  await vi.waitFor(() => expect(root.querySelector(".replica-item")).not.toBeNull());
  toastStore.clear();
}

/** Where the room was shown: the section, and the row that has the focus. */
const shown = () => {
  const row = document.activeElement?.parentElement;
  const section = row?.closest(".coord-quick-access-group, .ac-wg-group, .project-panel");
  return [section?.querySelector(".ac-wg-name, .project-title")?.textContent, row?.title];
};
const reveal = async (cwd = DEV) => {
  revealRoom(cwd);
  await frames.flush();
};
const header = (name: string) => [...root.querySelectorAll<HTMLElement>(".ac-wg-header")]
  .find((el) => el.querySelector(".ac-wg-name")?.textContent === name)!;
const folded = (name: string) =>
  header(name).querySelector(".ac-discovery-chevron")!.classList.contains("collapsed");

beforeEach(() => {
  resetUiStoresForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.spyOn(console, "warn").mockImplementation(() => {});
  cleanups.push(installBrowserDomStubs());
  frames = installDeterministicAnimationFrames();
  cleanups.push(frames.restore);
  Element.prototype.scrollIntoView = function (this: Element, options) {
    scrolled(this, options);
  };
  fake = new FakeTransport();
  fake.resolve("new_project", { path: PROJECT, registered: true, created: false });
  fake.resolve("discover_project", discovery({ workgroups: ROOMS }));
  fake.resolve("list_temp_rooms", [{ name: "temp-room-tr01", path: TEMP, unleashed: false }]);
  sessionsStore.observeConnection({ state: "connected", generation: 0 });
});
afterEach(() => {
  cleanups.splice(0).reverse().forEach((cleanup) => cleanup());
  delete (Element.prototype as Partial<Element>).scrollIntoView;
  scrolled.mockReset();
  if (!sessionsStore.showCategories) sessionsStore.toggleShowCategories();
  roomStopsStore.resetForTests();
  sidebarViewStore.resetForTests();
  tempRoomsStore.resetForTests();
  resetUiStoresForTests();
  vi.restoreAllMocks();
});

const COORD = ROOMS[1].agents[0].path;
const NO_ORCHESTRATORS = ".coord-quick-access-group { display: none }";

describe("revealRoom", () => {
  it("leaves Updates and compact mode, and points at the room without selecting it", async () => {
    await mount();
    cleanups.push(registerCompactHostForTests());
    setSidebarCompactMode(true);
    sidebarViewStore.show("updates");
    fake.clearCalls();
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    await reveal(ROOMS[0].agents[1].path);
    expect(focus.mock.calls).toEqual([[{ preventScroll: true }]]);
    expect(sidebarCompact()).toBe(false);
    expect(sidebarViewStore.view()).toBe("rooms");
    expect(shown()).toEqual(["Orchestrators", ROOMS[0].agents[0].path]);
    const row = document.activeElement!;
    expect(scrolled.mock.calls).toEqual([[row, { block: "center" }]]);
    expect(row.classList).toContain("room-revealed");
    row.dispatchEvent(new Event("animationend"));
    expect(row.classList).not.toContain("room-revealed");
    expect(sessionsStore.activeId).toBe("room-2");
    expect(fake.calls.filter(({ cmd }) => /switch|create|restart|pty/.test(cmd))).toEqual([]);
  });

  it("blinks again from the start on a second click", async () => {
    await mount();
    await reveal();
    const row = document.activeElement as HTMLElement;
    const blinking: boolean[] = [];
    Object.defineProperty(row, "offsetWidth", {
      get: () => blinking.push(row.classList.contains("room-revealed")),
    });
    await reveal();
    expect(blinking).toEqual([false]);
    expect(row.classList).toContain("room-revealed");
  });

  it("draws the blink, and one steady outline with reduced motion", () => {
    const css = readFileSync(new URL("./styles/sidebar.css", moduleUrl), "utf8");
    const animations = scanRules(css.replace(/\/\*[\s\S]*?\*\//g, ""))
      .filter(({ selectors }) => selectors.includes(".ac-row-key-proxy.room-revealed"))
      .map(({ body }) => declValue(body, "animation"));
    expect(animations).toEqual([
      "room-revealed 500ms ease-out 3", "room-revealed 3s step-start",
    ]);
    expect(css).toMatch(/@keyframes room-revealed \{[^}]*\}\s*50% \{ outline: 2px solid var/);
  });

  it("answers another window while the sidebar is mounted", async () => {
    await mount();
    const ask = async () => {
      fake.emitFromBackend("show_room_requested", { workingDirectory: DEV });
      await frames.flush();
    };
    await ask();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(scrolled).toHaveBeenCalledTimes(1);
    cleanups.splice(0).reverse().forEach((cleanup) => cleanup());
    await Promise.resolve();
    await ask();
    expect(toastStore.items).toHaveLength(0);
    expect(scrolled).toHaveBeenCalledTimes(1);
  });

  it("waits for the end of the compact animation before scrolling", async () => {
    await mount();
    root.classList.add("ac-sidebar-animating");
    revealRoom(DEV);
    await frames.flushFrame();
    await frames.flushFrame();
    expect(scrolled).not.toHaveBeenCalled();
    root.classList.remove("ac-sidebar-animating");
    await frames.flush();
    expect(scrolled).toHaveBeenCalledTimes(1);
  });

  it("opens the project and only the section that shows the room", async () => {
    await mount();
    for (const name of ["Orchestrators", "Selected Room", "Rooms"]) header(name).click();
    projectCollapseStore.setProjectCollapsed(PROJECT, true);
    await reveal();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(["Orchestrators", "Selected Room", "Rooms"].map(folded)).toEqual([false, true, true]);
  });

  it.each([
    ["the selected room", 1, "Selected Room"],
    ["another room", 0, "Rooms"],
  ])("without Orchestrators shows %s in its own section", async (_name, index, section) => {
    await mount({ style: NO_ORCHESTRATORS });
    const room = ROOMS[index];
    header("Selected Room").click();
    header("Rooms").click();
    await reveal(room.agents[1].path);
    expect(shown()).toEqual([section, room.path]);
    expect(folded("Selected Room")).toBe(section !== "Selected Room");
  });

  it("shows the categories only when nothing else can show the room", async () => {
    await mount({ style: NO_ORCHESTRATORS });
    sessionsStore.toggleShowCategories();
    await reveal();
    expect(shown()).toEqual(["Selected Room", ROOMS[1].path]);
    expect(sessionsStore.showCategories).toBe(false);
    await reveal(ROOMS[0].path);
    expect(shown()).toEqual(["Rooms", ROOMS[0].path]);
    expect(sessionsStore.showCategories).toBe(true);
  });

  const GROUPS = [
    { id: "one", name: "One", regex: "room-1", order: 0 },
    { id: "two", name: "Two", regex: "room-2", order: 1 },
  ];
  it.each([
    ["the group", { kind: "group", id: "one" } as const, ""],
    ["the text filter", { kind: "all" } as const, "room-1"],
  ])("chooses All and clears the filter when %s hides the room", async (_n, selection, text) => {
    await mount({ config: { groups: GROUPS } });
    workgroupGroupsStore.select(PROJECT, selection);
    sidebarFilter.setPattern(text);
    expect(root.querySelector(`[title="${COORD}"]`)).toBeNull();
    await reveal();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(workgroupGroupsStore.selection(PROJECT)).toEqual({ kind: "all" });
    expect(sidebarFilter.pattern()).toBe("");
  });

  it("keeps the group and the filter when the room is already in the list", async () => {
    await mount({ config: { groups: GROUPS } });
    workgroupGroupsStore.select(PROJECT, { kind: "group", id: "two" });
    sidebarFilter.setPattern("room-2");
    await reveal();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(workgroupGroupsStore.selection(PROJECT)).toEqual({ kind: "group", id: "two" });
    expect(sidebarFilter.pattern()).toBe("room-2");
  });

  it("chooses the room's own group in a project that hides All", async () => {
    await mount({ config: { groups: GROUPS, showAll: false } });
    workgroupGroupsStore.select(PROJECT, { kind: "group", id: "one" });
    await reveal();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(workgroupGroupsStore.selection(PROJECT)).toEqual({ kind: "group", id: "two" });
  });

  it("chooses the Non-Stop group when only that one shows the room", async () => {
    await mount({ config: {
      groups: [GROUPS[0]], showAll: false,
      nonStop: { ...defaultNonStop(), show: true, regex: "room-2" },
    } });
    workgroupGroupsStore.select(PROJECT, { kind: "group", id: "one" });
    await reveal();
    expect(shown()).toEqual(["Orchestrators", COORD]);
    expect(workgroupGroupsStore.selection(PROJECT)).toEqual({ kind: "nonstop" });
  });

  it("says so when no visible group has the room", async () => {
    await mount({ config: {
      groups: [GROUPS[0]], showAll: false,
      nonStop: { ...defaultNonStop(), regex: "room-2" },
    } });
    workgroupGroupsStore.select(PROJECT, { kind: "group", id: "one" });
    sessionsStore.toggleShowCategories();
    await reveal();
    expect(sessionsStore.showCategories).toBe(false);
    expect(toastStore.items.map(({ message }) => message)).toEqual([
      "This room is in no visible group. Show the All group of its project.",
    ]);
    expect(workgroupGroupsStore.selection(PROJECT)).toEqual({ kind: "group", id: "one" });
    expect(scrolled).not.toHaveBeenCalled();
  });

  it("shows a Temporary Room", async () => {
    await mount();
    await reveal(TEMP);
    expect(shown()).toEqual(["Temporary Rooms", TEMP]);
    expect(document.activeElement?.parentElement?.className).toContain("replica-item");
  });

  it("only explains when the room is not loaded", async () => {
    await mount();
    sidebarViewStore.show("updates");
    await reveal(`${PROJECT}/.ac/room-20/__agent_dev`);
    expect(toastStore.items.map(({ message }) => message)).toEqual([
      "This session's room is not in the sidebar. Its project may be archived or not loaded.",
    ]);
    expect(sidebarViewStore.view()).toBe("updates");
  });
});
