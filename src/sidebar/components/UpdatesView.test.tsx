// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __resetCentralViewStoreForTests, centralViewStore } from "../../main/stores/centralView";
import type { RoomStopEntry, RoomStopMark, RoomStopRecord } from "../../shared/room-stops";
import { TOAST_EXIT_MS, toastStore } from "../../shared/stores/toasts";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click, discovery, renderWithFakeTransport, resetUiStoresForTests, session,
} from "../../shared/testing/ui-harness";
import type { AcWorkgroup, Session } from "../../shared/types";
import { registerRoomOpener, type RoomKind } from "../room-opener";
import { clockStore } from "../stores/clock";
import { projectStore } from "../stores/project";
import { roomStopsStore } from "../stores/room-stops";
import { sessionsStore } from "../stores/sessions";
import { sidebarViewStore } from "../stores/sidebar-view";
import { tempRoomsStore } from "../stores/temp-rooms";
import { workgroupGroupsStore } from "../stores/workgroup-groups";
import UpdatesView from "./UpdatesView";

vi.mock("../../shared/platform", () => ({
  isTauri: true, isBrowser: false, isWindows: false, isQuestionsPage: false,
}));

const FOO = "/a/Foo";
const BAR = "/b/Bar";
const TEMP = "/config/temp-room-1";
const EMPTY = "No updates. Rooms appear here when all their agents stop working.";
// The key the backend gives to /a/Foo/.ac/room-1-x; `ReplicaBadges.test.tsx` uses the same one.
const ROOM_1_KEY = "439db738f9ae42e39c2a292e978450d0";

const roomOf = (project: string, name: string, taskTitle: string): AcWorkgroup => ({
  name, path: `${project}/.ac/${name}`, task: null, taskTitle,
  agents: [{
    name: "lead", path: `${project}/.ac/${name}/__agent_lead`, repoPaths: [], isCoordinator: true,
  }],
});
const ROOM_1 = roomOf(FOO, "room-1-x", "Ship the release");
const ROOM_2 = roomOf(FOO, "room-2-x", "Fix the cart");
const ROOM_3 = roomOf(BAR, "room-3-y", "Translate the emails");
const leadOf = (room: AcWorkgroup, overrides: Partial<Session> = {}): Session => session({
  id: room.name, name: `${room.name}/lead`, workingDirectory: room.agents[0].path,
  status: "idle", ...overrides,
});

let fake: FakeTransport;
let stops: Map<string, RoomStopRecord>;
let revision: number;
let cleanups: (() => void)[];

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const content = () => ({ revision, rooms: [...stops.values()] });

function stop(path: string, minutes: number, overrides: Partial<RoomStopEntry> = {}): void {
  const stoppedAt = clockStore.nowMs - minutes * 60_000;
  const entry = {
    stoppedAt, opened: false, dismissed: false, closedWhileWorking: false, ...overrides,
  };
  stops.set(path, { path, working: false, markedAt: 0, entry });
}
/** The backend changed the list and tells the interface. */
function emit(change: () => void): void {
  change();
  revision += 1;
  fake.emitFromBackend("room_stops_changed", content());
}
const marks = () => fake.callsFor("room_stops_mark").map(({ args }) => args);

beforeEach(async () => {
  resetUiStoresForTests();
  vi.spyOn(console, "error").mockImplementation(() => {});
  cleanups = [];
  stops = new Map();
  revision = 1;
  fake = new FakeTransport();
  fake.onInvoke("room_stops_list", content);
  fake.onInvoke("room_stops_mark", ({ path, mark }) => {
    const record = stops.get(path as string);
    if (record?.entry) {
      const flags: Record<RoomStopMark, Partial<RoomStopEntry>> = {
        opened: { opened: true }, dismissed: { dismissed: true }, restored: { dismissed: false },
      };
      const entry = { ...record.entry, ...flags[mark as RoomStopMark] };
      stops.set(record.path, { ...record, entry });
      revision += 1;
    }
    return content();
  });
  fake.onInvoke("list_sessions", () => [...sessionsStore.sessions]);
  fake.resolve("get_project_color", null);
  fake.resolve("question_board_status", { openCount: 0, rooms: [] });
  fake.resolve("question_board_open", null);
  fake.resolve("get_project_groups", { groups: [], showAll: true, showUngrouped: true });
  fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({ workgroupRoot, status: null }));
  fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
  fake.onInvoke("discover_project", ({ path }) =>
    discovery({ workgroups: path === FOO ? [ROOM_1, ROOM_2] : [ROOM_3] }));
  sessionsStore.setSessions([ROOM_1, ROOM_2, ROOM_3].map((room) => leadOf(room)));
  sessionsStore.observeConnection({ state: "connected", generation: 0 });
});
afterEach(() => {
  cleanups.reverse().forEach((cleanup) => cleanup());
  vi.useRealTimers();
  vi.restoreAllMocks();
  roomStopsStore.resetForTests();
  sidebarViewStore.resetForTests();
  tempRoomsStore.resetForTests();
  __resetCentralViewStoreForTests();
  resetUiStoresForTests();
});

async function mount({ view = "updates" as "rooms" | "updates", ready = true } = {}) {
  const [loaded, setLoaded] = createSignal(ready);
  sidebarViewStore.show(view);
  const { root, cleanup } = renderWithFakeTransport(() => <UpdatesView ready={loaded()} />, fake);
  cleanups.push(cleanup, roomStopsStore.start());
  await projectStore.createAndLoad(FOO);
  await projectStore.createAndLoad(BAR);
  await settled();
  const entry = (room: AcWorkgroup) =>
    root.querySelector<HTMLElement>(`[data-ac-testid="updates.entry.${room.name}"]`);
  const text = (room: AcWorkgroup, part: string) =>
    entry(room)?.querySelector(`.update-${part}`)?.textContent ?? null;
  const button = (label: string, inside: Element | null = root) =>
    [...(inside ?? root).querySelectorAll("button")].find((b) => b.textContent?.includes(label));
  const press = async (label: string, room?: AcWorkgroup) => {
    const target = button(label, room ? entry(room) : root);
    if (!target) throw new Error(`no button ${label}`);
    click(target);
    await settled();
  };
  const pressEntry = async (room: AcWorkgroup) => {
    click(entry(room)!.querySelector(".update-entry-main")!);
    await settled();
  };
  const titles = () =>
    [...root.querySelectorAll(".update-entry-title")].map((title) => title.textContent);
  return { root, entry, text, button, press, pressEntry, titles, setLoaded };
}

describe("what Updates shows", () => {
  it("says that it is loading, then that there is nothing", async () => {
    let answer = (): void => {};
    fake.onInvoke("room_stops_list", () => new Promise((resolve) => {
      answer = () => resolve(content());
    }));
    const { root } = await mount();
    expect(root.textContent).toBe("Loading updates...");
    answer();
    await settled();
    expect(root.textContent?.trim()).toBe(EMPTY);
  });

  it("says that it failed, and Retry asks for the list again", async () => {
    fake.reject("room_stops_list", "roomStopsUnavailable");
    const { root, press, titles } = await mount();
    expect(root.querySelector(".updates-empty p")?.textContent).toBe("Could not load updates.");
    stop(ROOM_1.path, 3);
    fake.onInvoke("room_stops_list", content);
    fake.clearCalls();
    await press("Retry");
    expect(fake.callsFor("room_stops_list")).toHaveLength(1);
    expect(titles()).toEqual(["Ship the release"]);
  });

  it("shows every project, whichever group the rail filters by", async () => {
    stop(ROOM_1.path, 3);
    stop(ROOM_3.path, 90);
    const { titles, entry } = await mount();
    workgroupGroupsStore.select(FOO, { kind: "ungrouped" });
    expect(workgroupGroupsStore.activeProjectPath()).toBe(FOO);
    await settled();
    expect(titles()).toEqual(["Translate the emails", "Ship the release"]);
    const badge = (room: AcWorkgroup) => entry(room)?.querySelector(".ac-discovery-badge");
    expect(badge(ROOM_1)?.textContent).toBe("Foo");
    expect(badge(ROOM_3)?.textContent).toBe("Bar");
  });

  it("reverses the order of both lists", async () => {
    stop(ROOM_1.path, 3);
    stop(ROOM_2.path, 90);
    const { titles } = await mount();
    expect(titles()).toEqual(["Fix the cart", "Ship the release"]);
    sidebarViewStore.toggleOrder();
    expect(titles()).toEqual(["Ship the release", "Fix the cart"]);
  });

  it("takes an entry away while its room works and brings it back when it stops", async () => {
    stop(ROOM_1.path, 3);
    const { titles, root } = await mount();
    const working = { path: ROOM_1.path, working: true, markedAt: 1, entry: null };
    emit(() => stops.set(ROOM_1.path, working));
    expect(root.textContent?.trim()).toBe(EMPTY);
    emit(() => stop(ROOM_1.path, 0));
    expect(titles()).toEqual(["Ship the release"]);
  });

  it("reads each project color once, and again when it changes", async () => {
    fake.onInvoke("get_project_color", ({ path }) => (path === FOO ? "#eee123" : null));
    stop(ROOM_1.path, 3);
    stop(ROOM_2.path, 4);
    stop(ROOM_3.path, 5);
    const { entry } = await mount();
    const color = (room: AcWorkgroup) =>
      entry(room)?.querySelector<HTMLElement>(".ac-discovery-badge")?.style.background;
    const reads = () => fake.callsFor("get_project_color").map(({ args }) => args.path);
    expect(reads().sort()).toEqual([FOO, BAR]);
    expect([ROOM_1, ROOM_2, ROOM_3].map(color))
      .toEqual(["rgb(238, 225, 35)", "rgb(238, 225, 35)", ""]);
    fake.resolve("get_project_color", "#001abc");
    fake.emitFromBackend("project_color_updated", { projectPath: FOO, color: "#001abc" });
    await settled();
    expect(color(ROOM_2)).toBe("rgb(0, 26, 188)");
    expect(color(ROOM_3)).toBe("");
    expect(reads()).toHaveLength(3);
  });
});

describe("actions of an entry", () => {
  it("opens the room of the pressed entry and marks it once, keeping the focus", async () => {
    stop(ROOM_1.path, 3);
    centralViewStore.showBrowser();
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { pressEntry, entry, text } = await mount();
    const main = entry(ROOM_1)!.querySelector<HTMLElement>(".update-entry-main")!;
    main.focus();
    fake.clearCalls();
    await pressEntry(ROOM_1);
    await pressEntry(ROOM_1);
    expect(fake.calls).toEqual([
      { cmd: "room_stops_mark", args: { path: ROOM_1.path, mark: "opened" } },
    ]);
    expect(open.mock.calls).toEqual(
      [1, 2].map(() => [expect.objectContaining({ path: ROOM_1.path })]),
    );
    expect(text(ROOM_1, "opened-mark")).toBe("✓ Opened");
    expect(document.activeElement).toBe(main);
  });

  it("only marks the entry whose terminal is in front, also before the sessions load", async () => {
    stop(ROOM_1.path, 3);
    sessionsStore.setVisibleActiveIdForTests(ROOM_1.name);
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { pressEntry } = await mount({ ready: false });
    await pressEntry(ROOM_1);
    expect(marks()).toEqual([{ path: ROOM_1.path, mark: "opened" }]);
    expect(open).not.toHaveBeenCalled();
  });

  it("opens the orchestrator while another agent of the room is in front", async () => {
    const helper = {
      name: "dev", path: `${ROOM_1.path}/__agent_dev`, repoPaths: [], isCoordinator: false,
    };
    const room = { ...ROOM_1, agents: [...ROOM_1.agents, helper] };
    fake.onInvoke("discover_project", ({ path }) =>
      discovery({ workgroups: path === FOO ? [room] : [] }));
    sessionsStore.setSessions([leadOf(ROOM_1), session({
      id: "dev", name: `${ROOM_1.name}/dev`, workingDirectory: helper.path, status: "idle",
    })]);
    sessionsStore.setVisibleActiveIdForTests("dev");
    stop(ROOM_1.path, 3);
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { pressEntry, entry } = await mount();
    expect(entry(ROOM_1)?.classList).toContain("front");
    await pressEntry(ROOM_1);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("opens the room of a dismissed entry, which stays dismissed", async () => {
    stop(ROOM_1.path, 3, { dismissed: true });
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { press, pressEntry } = await mount();
    await press("Dismissed (1)");
    await pressEntry(ROOM_1);
    expect(open).toHaveBeenCalledTimes(1);
    expect(stops.get(ROOM_1.path)?.entry).toMatchObject({ opened: true, dismissed: true });
  });

  it("does not open the room with its buttons", async () => {
    const waiting = { roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Merge the PR?" };
    fake.resolve("question_board_status", { openCount: 1, rooms: [waiting] });
    stop(ROOM_1.path, 3);
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { press } = await mount();
    await press("Open QB Focused", ROOM_1);
    await press("Dismiss", ROOM_1);
    await press("Dismissed (1)");
    await press("Restore", ROOM_1);
    expect(open).not.toHaveBeenCalled();
  });

  it("keeps the time and the mark through Dismiss, Undo and Restore", async () => {
    stop(ROOM_1.path, 125, { opened: true });
    const { press, text, entry, button, root } = await mount();
    const looks = () => [text(ROOM_1, "state"), text(ROOM_1, "opened-mark")];
    const before = ["Stopped 2h ago", "✓ Opened"];
    expect(looks()).toEqual(before);

    await press("Dismiss", ROOM_1);
    expect(entry(ROOM_1)).toBeNull();
    expect(root.textContent).toContain(EMPTY);
    expect(toastStore.items.map(({ message }) => message)).toEqual(["Room dismissed."]);
    toastStore.items[0].action?.onClick();
    await settled();
    expect(looks()).toEqual(before);
    expect(button("Dismissed (")).toBeUndefined();

    await press("Dismiss", ROOM_1);
    await press("Dismissed (1)");
    expect(looks()).toEqual(before);
    await press("Restore", ROOM_1);
    expect(looks()).toEqual(before);
    expect(button("Dismiss", entry(ROOM_1))).toBeDefined();
    expect(marks().map(({ mark }) => mark))
      .toEqual(["dismissed", "restored", "dismissed", "restored"]);
  });

  it("keeps the dismissed section unfolded after a visit to Rooms", async () => {
    stop(ROOM_1.path, 3, { dismissed: true });
    const { press, titles } = await mount();
    expect(titles()).toEqual([]);
    await press("Dismissed (1)");
    sidebarViewStore.show("rooms");
    expect(titles()).toEqual([]);
    sidebarViewStore.show("updates");
    expect(titles()).toEqual(["Ship the release"]);
  });

  it("does not say that a room was dismissed when it failed", async () => {
    stop(ROOM_1.path, 3);
    const { press, titles } = await mount();
    fake.reject("room_stops_mark", "disk full");
    await press("Dismiss", ROOM_1);
    expect(toastStore.items.map(({ kind, message }) => [kind, message]))
      .toEqual([["error", "Could not update the entry: disk full"]]);
    expect(titles()).toEqual(["Ship the release"]);
  });

  it("has one notice, and the second dismissal lasts its own 8 s", async () => {
    stop(ROOM_1.path, 3);
    stop(ROOM_2.path, 4);
    const { entry, button } = await mount();
    vi.useFakeTimers();
    const dismiss = async (room: AcWorkgroup) => {
      click(button("Dismiss", entry(room))!);
      await vi.advanceTimersByTimeAsync(0);
    };
    await dismiss(ROOM_1);
    await vi.advanceTimersByTimeAsync(5_000);
    await dismiss(ROOM_2);
    await vi.advanceTimersByTimeAsync(TOAST_EXIT_MS);
    expect(toastStore.items).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(7_999 - TOAST_EXIT_MS);
    expect(toastStore.items.map(({ exiting }) => exiting)).toEqual([false]);
    await vi.advanceTimersByTimeAsync(1);
    expect(toastStore.items.map(({ exiting }) => exiting)).toEqual([true]);
    toastStore.items[0].action?.onClick();
    await vi.advanceTimersByTimeAsync(0);
    expect(marks().at(-1)).toEqual({ path: ROOM_2.path, mark: "restored" });
  });

  it("removes the notice when the room works again, also from Rooms", async () => {
    stop(ROOM_1.path, 3);
    const { press } = await mount();
    await press("Dismiss", ROOM_1);
    sidebarViewStore.show("rooms");
    expect(toastStore.items.map(({ exiting }) => exiting)).toEqual([false]);
    emit(() => stops.set(ROOM_1.path, { ...stops.get(ROOM_1.path)!, working: true }));
    expect(toastStore.items.map(({ exiting }) => exiting)).toEqual([true]);
  });

  it("reopens a closed room, marks it as opened and keeps its entry", async () => {
    stop(ROOM_1.path, 3);
    sessionsStore.setSessions([]);
    let finish = (): void => {};
    const open = vi.fn(() => new Promise<void>((resolve) => { finish = resolve; }));
    cleanups.push(registerRoomOpener("project", open));
    const { pressEntry, entry, text } = await mount();
    await pressEntry(ROOM_1);
    expect(open.mock.calls).toEqual([[expect.objectContaining({ path: ROOM_1.path })]]);
    expect(marks()).toEqual([{ path: ROOM_1.path, mark: "opened" }]);
    const blocked = () =>
      entry(ROOM_1)?.querySelector(".update-entry-main")?.getAttribute("aria-disabled");
    expect(blocked()).toBe("true");
    await pressEntry(ROOM_1);
    expect(open).toHaveBeenCalledTimes(1);

    finish();
    await settled();
    expect(blocked()).toBe("false");
    sessionsStore.setSessions([leadOf(ROOM_1)]);
    expect(text(ROOM_1, "opened-mark")).toBe("✓ Opened");
  });

  it("opens nothing until the sessions load", async () => {
    stop(ROOM_1.path, 3);
    stop(ROOM_2.path, 4, { closedWhileWorking: true });
    sessionsStore.setSessions([]);
    const open = vi.fn(async () => {});
    cleanups.push(registerRoomOpener("project", open));
    const { root, text, pressEntry, setLoaded } = await mount({ ready: false });
    expect([ROOM_1, ROOM_2].map((room) => text(room, "state")))
      .toEqual(["Stopped 3m ago", "Stopped 4m ago"]);
    expect(root.textContent).not.toMatch(/closed/i);
    await pressEntry(ROOM_1);
    // An event can announce a session before the list arrives.
    sessionsStore.addSession(leadOf(ROOM_2));
    await pressEntry(ROOM_2);
    expect(open).not.toHaveBeenCalled();
    expect(marks()).toEqual([]);

    sessionsStore.setSessions([leadOf(ROOM_1)]);
    setLoaded(true);
    expect(text(ROOM_2, "state")).toBe("Closed while working");
    await pressEntry(ROOM_1);
    await pressEntry(ROOM_2);
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("opens a temporary room with its own opener, on a plain chip", async () => {
    fake.resolve("list_temp_rooms", [{ name: "temp-room-1", path: TEMP, unleashed: false }]);
    stop(TEMP, 3);
    const opened: RoomKind[] = [];
    for (const kind of ["project", "temporary"] as const) {
      cleanups.push(registerRoomOpener(kind, async () => { opened.push(kind); }));
    }
    const { root } = await mount();
    await tempRoomsStore.refresh();
    const badge = root.querySelector<HTMLElement>(".ac-discovery-badge");
    expect(badge?.textContent).toBe("Temporary Rooms");
    expect(badge?.getAttribute("style")).toBeNull();
    expect(fake.callsFor("get_project_color")).toEqual([]);
    click(root.querySelector(".update-entry-main")!);
    expect(opened).toEqual(["temporary"]);
  });

  it("opens the question board on the project folder and the room, without marking", async () => {
    const waiting = { roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Merge the PR?" };
    fake.resolve("question_board_status", { openCount: 1, rooms: [waiting] });
    stop(ROOM_1.path, 3);
    stop(ROOM_2.path, 3);
    const { press, text, button, entry } = await mount();
    expect(text(ROOM_1, "entry-summary")).toBe("Merge the PR?");
    expect(button("Open QB Focused", entry(ROOM_2))).toBeUndefined();
    await press("Open QB Focused", ROOM_1);
    expect(fake.callsFor("question_board_open").map(({ args }) => args))
      .toEqual([{ project: "Foo", room: "room-1-x" }]);
    expect(marks()).toEqual([]);
    fake.reject("question_board_open", "The board is busy");
    await press("Open QB Focused", ROOM_1);
    expect(toastStore.items.map(({ message }) => message)).toEqual(["The board is busy"]);
  });
});

describe("last prompt of an entry", () => {
  const prompt = (text: string) =>
    fake.emitFromBackend("last_prompt", { sessionId: ROOM_1.name, text });
  const listed = (lastPrompt: string) =>
    fake.resolve("list_sessions", [leadOf(ROOM_1, { lastPrompt })]);

  beforeEach(() => {
    stop(ROOM_1.path, 3);
    sessionsStore.setSessions([leadOf(ROOM_1, { lastPrompt: "The first one" })]);
  });

  it("is the current one after a prompt sent while Rooms was chosen", async () => {
    const { text } = await mount({ view: "rooms" });
    fake.reject("list_sessions", "busy");
    prompt("Sent from Rooms");
    sidebarViewStore.show("updates");
    await settled();
    expect(text(ROOM_1, "entry-summary")).toBe("Last prompt: Sent from Rooms");
    prompt("Sent from Updates");
    expect(text(ROOM_1, "entry-summary")).toBe("Last prompt: Sent from Updates");
  });

  it("is the current one when no event announced it", async () => {
    const { text } = await mount({ view: "rooms" });
    listed("Sent before the listener");
    sidebarViewStore.show("updates");
    await settled();
    expect(text(ROOM_1, "entry-summary")).toBe("Last prompt: Sent before the listener");
  });

  it("is the current one after a prompt sent without a connection", async () => {
    const { text } = await mount();
    prompt("Before the cut");
    sessionsStore.observeConnection({ state: "disconnected", generation: 0 });
    listed("During the cut");
    sessionsStore.observeConnection({ state: "connected", generation: 1 });
    await settled();
    expect(text(ROOM_1, "entry-summary")).toBe("Last prompt: During the cut");
  });

  it("prefers a prompt that arrives while the list travels", async () => {
    let answer = (): void => {};
    fake.onInvoke("list_sessions", () => new Promise((resolve) => {
      answer = () => resolve([leadOf(ROOM_1, { lastPrompt: "Older" })]);
    }));
    const { text } = await mount();
    prompt("Newer");
    answer();
    await settled();
    expect(text(ROOM_1, "entry-summary")).toBe("Last prompt: Newer");
  });
});
