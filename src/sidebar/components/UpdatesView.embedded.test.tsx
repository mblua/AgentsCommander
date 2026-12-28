// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __resetCentralViewStoreForTests, centralViewStore } from "../../main/stores/centralView";
import { __resetHomeStoreForTests, homeStore } from "../../main/stores/home";
import {
  __resetQuestionBoardViewStoreForTests,
  questionBoardViewStore,
} from "../../main/stores/question-board-view";
import { __resetWebBrowserStoreForTests, webBrowserStore } from "../../main/stores/webBrowser";
import { __setTransportForTests, SessionAPI } from "../../shared/ipc";
import type { RoomStopEntry, RoomStopMark, RoomStopRecord } from "../../shared/room-stops";
import { TOAST_EXIT_MS, toastStore } from "../../shared/stores/toasts";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  discovery,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
} from "../../shared/testing/ui-harness";
import type { AcWorkgroup, Session } from "../../shared/types";
import { clockStore } from "../stores/clock";
import { projectStore } from "../stores/project";
import { roomStopsStore } from "../stores/room-stops";
import { sessionsStore } from "../stores/sessions";
import { sidebarViewStore } from "../stores/sidebar-view";
import { tempRoomsStore } from "../stores/temp-rooms";
import { updateText } from "../update-entry";
import UpdatesView, { type UpdatesViewProps } from "./UpdatesView";

vi.mock("../../shared/platform", () => ({
  isTauri: true,
  isBrowser: false,
  isWindows: false,
  isQuestionsPage: false,
}));

const FOO = "/a/Foo";
// Key that roomKey(`${FOO}/.ac/room-1-x/__agent_lead`) produces.
const ROOM_1_KEY = "439db738f9ae42e39c2a292e978450d0";

const roomOf = (name: string, taskTitle: string): AcWorkgroup => ({
  name,
  path: `${FOO}/.ac/${name}`,
  task: null,
  taskTitle,
  agents: ["dev", "lead"].map((agent) => ({
    name: agent,
    path: `${FOO}/.ac/${name}/__agent_${agent}`,
    repoPaths: [],
    isCoordinator: agent === "lead",
  })),
});

const ROOM_1 = roomOf("room-1-x", "Ship the release");
const ROOM_2 = roomOf("room-2-x", "Fix the cart");
const ROOM_3 = roomOf("room-3-x", "Approve menu");
const ROOM_4 = roomOf("room-4-x", "Closed cleanly");
const ROOM_5 = roomOf("room-5-x", "Crashed mid-run");
const ALL_ROOMS = [ROOM_1, ROOM_2, ROOM_3, ROOM_4, ROOM_5];

const leadOf = (room: AcWorkgroup, overrides: Partial<Session> = {}): Session =>
  session({
    id: room.name,
    name: `${room.name}/lead`,
    workingDirectory: `${room.path}/__agent_lead`,
    status: "idle",
    ...overrides,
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
    stoppedAt,
    opened: false,
    dismissed: false,
    closedWhileWorking: false,
    ...overrides,
  };
  stops.set(path, { path, working: false, markedAt: 0, entry });
}

beforeEach(() => {
  resetUiStoresForTests();
  __resetCentralViewStoreForTests();
  __resetHomeStoreForTests();
  __resetWebBrowserStoreForTests();
  __resetQuestionBoardViewStoreForTests();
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
        opened: { opened: true },
        dismissed: { dismissed: true },
        restored: { dismissed: false },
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
  fake.resolve("switch_session", undefined);
  fake.resolve("get_project_groups", { groups: [], showAll: true, showUngrouped: true });
  fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({ workgroupRoot, status: null }));
  fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
  fake.onInvoke("discover_project", () => discovery({ workgroups: ALL_ROOMS }));
  sessionsStore.setSessions([leadOf(ROOM_1), leadOf(ROOM_2)]);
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
  __resetHomeStoreForTests();
  __resetWebBrowserStoreForTests();
  __resetQuestionBoardViewStoreForTests();
  resetUiStoresForTests();
});

async function mountEmbedded(props: Partial<UpdatesViewProps> = {}) {
  const [ready, setReady] = createSignal(props.ready ?? true);
  const [active, setActive] = createSignal(props.active ?? true);
  // Desktop sidebar is deliberately on "rooms" to prove `active` overrides it.
  sidebarViewStore.show("rooms");
  const { root, cleanup } = renderWithFakeTransport(
    () => (
      <UpdatesView
        ready={ready()}
        active={active()}
        showHeaderBar={props.showHeaderBar ?? true}
        embedded={props.embedded ?? true}
        onOpenRoom={props.onOpenRoom}
        onOpenBoard={props.onOpenBoard}
      />
    ),
    fake,
  );
  cleanups.push(cleanup, roomStopsStore.start());
  await projectStore.createAndLoad(FOO);
  await settled();
  const entry = (room: AcWorkgroup) =>
    root.querySelector<HTMLElement>(`[data-ac-testid="updates.entry.${room.name}"]`);
  const titles = () =>
    [...root.querySelectorAll(".update-entry-title")].map((el) => el.textContent);
  return { root, entry, titles, setReady, setActive };
}

describe("UpdatesView embedded mode", () => {
  it("renders summary bar and toggles order via sidebarViewStore.toggleOrder()", async () => {
    stop(ROOM_1.path, 5, { opened: true });
    stop(ROOM_2.path, 45, { opened: false });
    const { root, titles, setActive } = await mountEmbedded();

    expect(root.querySelector(".updates-mobile-header")).not.toBeNull();
    expect(root.querySelector(".updates-mobile-summary")?.textContent).toBe(
      "2 updates · 1 unopened",
    );
    const sortBtn = root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="updates.mobileOrder"]',
    )!;
    expect(sortBtn.textContent?.trim()).toBe("Oldest first ⇅");
    expect(titles()).toEqual(["Fix the cart", "Ship the release"]);

    click(sortBtn);
    expect(sidebarViewStore.newestFirst()).toBe(true);
    expect(sortBtn.textContent?.trim()).toBe("Newest first ⇅");
    expect(titles()).toEqual(["Ship the release", "Fix the cart"]);

    click(sortBtn);
    expect(sidebarViewStore.newestFirst()).toBe(false);
    expect(sortBtn.textContent?.trim()).toBe("Oldest first ⇅");
    expect(titles()).toEqual(["Fix the cart", "Ship the release"]);

    // `active={false}` hides the view even if desktop sidebarViewStore switches to "updates".
    sidebarViewStore.show("updates");
    setActive(false);
    expect(root.querySelector(".updates-mobile-header")).toBeNull();
  });

  it("renders all 5 update states in embedded mode", async () => {
    fake.resolve("question_board_status", {
      openCount: 1,
      rooms: [{ roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Approve deploy?" }],
    });
    sessionsStore.setSessions([
      leadOf(ROOM_1),
      leadOf(ROOM_2),
      leadOf(ROOM_3, {
        communication: { kind: "blockedMenu", visible: true, updatedAt: "2026-12-28T11:00:00Z" },
      }),
    ]);
    stop(ROOM_1.path, 2); // question
    stop(ROOM_2.path, 10); // stopped
    stop(ROOM_3.path, 20); // menu
    stop(ROOM_4.path, 30); // closed
    stop(ROOM_5.path, 40, { closedWhileWorking: true }); // closed-working

    const { entry } = await mountEmbedded();
    expect(entry(ROOM_1)!.querySelector(".update-state.question")?.textContent).toBe(
      "Needs your answer",
    );
    expect(entry(ROOM_2)!.querySelector(".update-state.stopped")?.textContent).toBe(
      "Stopped 10m ago",
    );
    expect(entry(ROOM_3)!.querySelector(".update-state.menu")?.textContent).toBe("Menu waiting");
    expect(entry(ROOM_4)!.querySelector(".update-state.closed")?.textContent).toBe("Closed");
    expect(entry(ROOM_5)!.querySelector(".update-state.closed-working")?.textContent).toBe(
      "Closed while working",
    );
  });

  it(
    "ignores desktop activeId and questionBoardViewStore when embedded (with desktop control)",
    async () => {
      const waiting = { roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Merge now?" };
      fake.resolve("question_board_status", { openCount: 1, rooms: [waiting] });
      stop(ROOM_1.path, 3);

      // Prime desktop stores as if ROOM_1's orchestrator is in front and browser shows its QB.
    sessionsStore.setVisibleActiveIdForTests(ROOM_1.name);
    homeStore.hide();
    centralViewStore.showTerminal();
    webBrowserStore.apply({
      url: "http://127.0.0.1:4100/?window=questions",
      title: "",
      loading: false,
      visible: true,
    });
    questionBoardViewStore.receive({ project: "Foo", room: ROOM_1.name });

    // Non-vacuous desktop proof via updateText (embedded omitted vs true).
    const desktopFront = updateText({
      projectName: "Foo",
      room: ROOM_1,
      entry: stops.get(ROOM_1.path)!.entry!,
      sessions: sessionsStore.sessions,
      sessionsLoaded: true,
      questions: waiting,
      nowMs: clockStore.nowMs,
    });
    expect(desktopFront.front).toBe(true);
    centralViewStore.showBrowser();
    const desktopBoard = updateText({
      projectName: "Foo",
      room: ROOM_1,
      entry: stops.get(ROOM_1.path)!.entry!,
      sessions: sessionsStore.sessions,
      sessionsLoaded: true,
      questions: waiting,
      nowMs: clockStore.nowMs,
    });
    expect(desktopBoard.boardButton).toEqual({ text: "Showing QB Focused", showing: true });

    // Embedded view ignores both desktop stores.
    centralViewStore.showTerminal();
    const onOpenRoom = vi.fn();
    const onOpenBoard = vi.fn();
    const { entry } = await mountEmbedded({ onOpenRoom, onOpenBoard });

    expect(entry(ROOM_1)!.classList.contains("front")).toBe(false);

    // Clicking entry STILL invokes onOpenRoom even though desktop orchestratorInFront is true.
    click(entry(ROOM_1)!.querySelector(".update-entry-main")!);
    await settled();
    expect(onOpenRoom).toHaveBeenCalledTimes(1);
    expect(onOpenRoom).toHaveBeenCalledWith({
      projectPath: FOO,
      projectName: "Foo",
      room: ROOM_1,
    });
    expect(fake.callsFor("switch_session")).toEqual([]);

    // Keep desktop browser active while embedded view is mounted so questionBoardViewStore
    // truly reports showing=true; embedded button must stay active and invoke onOpenBoard.
    centralViewStore.showBrowser();
    expect(questionBoardViewStore.shows("Foo", ROOM_1.name)).toBe(true);
    const boardBtn = entry(ROOM_1)!.querySelector<HTMLButtonElement>(
      `[data-ac-testid="updates.entry.${ROOM_1.name}.board"]`,
    )!;
    expect(boardBtn.textContent?.trim()).toBe("Open QB Focused");
    expect(boardBtn.classList.contains("showing")).toBe(false);
    expect(boardBtn.getAttribute("aria-disabled")).toBe("false");
    click(boardBtn);
    await settled();
    expect(onOpenBoard).toHaveBeenCalledTimes(1);
    expect(onOpenBoard).toHaveBeenCalledWith({ project: "Foo", room: ROOM_1.name });
    expect(fake.callsFor("question_board_open")).toEqual([]);
  });

  it(
    "gates onOpenRoom on ready, avoids switch_session, and gates onOpenBoard vs IPC open",
    async () => {
    const waiting = { roomKey: ROOM_1_KEY, count: 1, blocking: false, question: "Proceed?" };
    fake.resolve("question_board_status", { openCount: 1, rooms: [waiting] });
    stop(ROOM_1.path, 3);

    const onOpenRoom = vi.fn();
    const onOpenBoard = vi.fn();
    const { entry, setReady } = await mountEmbedded({ ready: false, onOpenRoom, onOpenBoard });

    // Negative control: ready=false marks opened but NEVER fires onOpenRoom or switch_session.
    click(entry(ROOM_1)!.querySelector(".update-entry-main")!);
    await settled();
    expect(onOpenRoom).not.toHaveBeenCalled();
    expect(fake.callsFor("switch_session")).toEqual([]);
    expect(fake.callsFor("room_stops_mark")).toHaveLength(1);
    expect(fake.callsFor("room_stops_mark")[0].args).toEqual({ path: ROOM_1.path, mark: "opened" });

    // Positive control: ready=true fires onOpenRoom with zero switch_session.
    setReady(true);
    click(entry(ROOM_1)!.querySelector(".update-entry-main")!);
    await settled();
    expect(onOpenRoom).toHaveBeenCalledTimes(1);
    expect(onOpenRoom).toHaveBeenCalledWith({
      projectPath: FOO,
      projectName: "Foo",
      room: ROOM_1,
    });
    expect(fake.callsFor("switch_session")).toEqual([]);

    // Positive control: onOpenBoard fires with zero question_board_open IPC calls.
    click(entry(ROOM_1)!.querySelector(`[data-ac-testid="updates.entry.${ROOM_1.name}.board"]`)!);
    await settled();
    expect(onOpenBoard).toHaveBeenCalledTimes(1);
    expect(onOpenBoard).toHaveBeenCalledWith({ project: "Foo", room: ROOM_1.name });
    expect(fake.callsFor("question_board_open")).toEqual([]);

    // Non-vacuous negative control: omitting onOpenBoard DOES call question_board_open.
    cleanups.pop()?.();
    cleanups.pop()?.();
    const fallback = await mountEmbedded({ ready: true });
    const fallbackBoardBtn = fallback
      .entry(ROOM_1)!
      .querySelector(`[data-ac-testid="updates.entry.${ROOM_1.name}.board"]`)!;
    click(fallbackBoardBtn);
    await settled();
    expect(fake.callsFor("question_board_open").map(({ args }) => args)).toEqual([
      { project: "Foo", room: ROOM_1.name },
    ]);
  });

  it("supports Dismiss, 8s Undo toast, Dismissed fold, and Restore", async () => {
    stop(ROOM_1.path, 5);
    const { root, entry } = await mountEmbedded();
    vi.useFakeTimers();

    click(entry(ROOM_1)!.querySelector(`[data-ac-testid="updates.entry.${ROOM_1.name}.dismiss"]`)!);
    await vi.advanceTimersByTimeAsync(0);

    expect(entry(ROOM_1)).toBeNull();
    const dismissedToggle = root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="updates.dismissed"]',
    )!;
    expect(dismissedToggle.textContent?.trim()).toBe("▸ Dismissed (1)");
    expect(toastStore.items).toHaveLength(1);
    expect(toastStore.items[0].message).toBe("Room dismissed.");
    expect(toastStore.items[0].action?.label).toBe("Undo");

    // Toast stays active until 8000ms.
    await vi.advanceTimersByTimeAsync(7_999);
    expect(toastStore.items[0]?.exiting).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(toastStore.items[0]?.exiting).toBe(true);

    // Undo still restores when clicked during exit or expand Dismissed (1) and Restore.
    await vi.advanceTimersByTimeAsync(TOAST_EXIT_MS);
    click(dismissedToggle);
    expect(dismissedToggle.textContent?.trim()).toBe("▾ Dismissed (1)");
    const restoreBtn = entry(ROOM_1)!.querySelector<HTMLButtonElement>(
      `[data-ac-testid="updates.entry.${ROOM_1.name}.dismiss"]`,
    )!;
    expect(restoreBtn.textContent?.trim()).toBe("Restore");
    click(restoreBtn);
    await vi.advanceTimersByTimeAsync(0);
    expect(root.querySelector('[data-ac-testid="updates.dismissed"]')).toBeNull();
    expect(entry(ROOM_1)).not.toBeNull();

    // Verify Undo toast action restores immediately too.
    click(entry(ROOM_1)!.querySelector(`[data-ac-testid="updates.entry.${ROOM_1.name}.dismiss"]`)!);
    await vi.advanceTimersByTimeAsync(0);
    expect(toastStore.items[0]?.message).toBe("Room dismissed.");
    toastStore.items[0].action?.onClick();
    await vi.advanceTimersByTimeAsync(0);
    expect(entry(ROOM_1)).not.toBeNull();
  });
});

describe("SessionAPI activateAfter conditional spread", () => {
  it("omits activateAfter when undefined and forwards explicit boolean values", async () => {
    const transport = new FakeTransport();
    const s = session({ id: "s1" });
    transport.resolve("create_session", s);
    transport.resolve("restart_session", s);
    transport.resolve("create_root_agent_session", s);
    const restore = __setTransportForTests(transport);
    try {
      await SessionAPI.create({ sessionName: "desktop-create" });
      await SessionAPI.restart("s1", { skipAutoResume: false });
      await SessionAPI.createRootAgent({ agentId: "codex" });

      expect("activateAfter" in transport.lastCall("create_session")!.args).toBe(false);
      expect("activateAfter" in transport.lastCall("restart_session")!.args).toBe(false);
      expect("activateAfter" in transport.lastCall("create_root_agent_session")!.args).toBe(false);

      await SessionAPI.create({ sessionName: "mobile-wake", activateAfter: false });
      await SessionAPI.restart("s1", { skipAutoResume: false, activateAfter: false });
      await SessionAPI.createRootAgent({ agentId: "codex", activateAfter: true });

      expect(transport.lastCall("create_session")!.args.activateAfter).toBe(false);
      expect(transport.lastCall("restart_session")!.args.activateAfter).toBe(false);
      expect(transport.lastCall("create_root_agent_session")!.args.activateAfter).toBe(true);
    } finally {
      restore();
    }
  });
});
