// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { QuestionView } from "../../shared/question-board";
import { __disposeSettingsSubscriptionsForTests } from "../../shared/stores/settings";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  createRoomStopsFixture,
  type RoomStopsFixture,
} from "../../shared/testing/room-stops-fixture";
import {
  baseSettings,
  click,
  discovery,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AcWorkgroup, Session } from "../../shared/types";
import { roomKey } from "../../sidebar/components/ReplicaBadges";
import { declValue, scanSheet, soleRuleBody } from "../../sidebar/styles/css-test-helpers";
import { clockStore } from "../../sidebar/stores/clock";
import { normalizeProjectPathForCompare } from "../../sidebar/stores/project-refresh";
import { roomStopsStore } from "../../sidebar/stores/room-stops";
import { sidebarViewStore } from "../../sidebar/stores/sidebar-view";
import { tempRoomsStore } from "../../sidebar/stores/temp-rooms";

// Keep desktop split children inert so BrowserApp's viewport/override router
// tests verify Desktop <-> Mobile transitions without desktop PTY/sidebar IPC.
vi.mock("../../sidebar/App", () => ({
  default: () => <div data-ac-testid="desktop.sidebarStub" />,
}));
vi.mock("../../terminal/App", () => ({
  default: () => <div data-ac-testid="desktop.terminalStub" />,
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class MockTerminal {
    cols = 80; rows = 24;
    buffer = { active: { type: "normal", baseY: 0, viewportY: 0, cursorY: 0, getLine: () => undefined } };
    open = vi.fn();
    resize = vi.fn((c: number, r: number) => { this.cols = c; this.rows = r; });
    reset = vi.fn();
    write = vi.fn((_d?: unknown, cb?: () => void) => { cb?.(); });
    scrollToBottom = vi.fn(); scrollLines = vi.fn(); dispose = vi.fn();
    onData = () => ({ dispose: () => {} });
  },
}));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

import BrowserApp from "../App";

const INITIAL_WIDTH = window.innerWidth;
const REMOTE_TOKEN = "12345678-1234-4123-8123-123456789abc";
const ALPHA_PATH = "/ws/Alpha";
const LIVE_ROOM_PATH = `${ALPHA_PATH}/.ac/room-1-ui`;
const LIVE_ORCH_PATH = `${LIVE_ROOM_PATH}/__agent_lead`;
const OFFLINE_ROOM_PATH = `${ALPHA_PATH}/.ac/room-2-api`;
const OFFLINE_ORCH_PATH = `${OFFLINE_ROOM_PATH}/__agent_lead`;

const LIVE_ROOM_KEY = roomKey(LIVE_ORCH_PATH)!;
const OFFLINE_ROOM_KEY = roomKey(OFFLINE_ORCH_PATH)!;

const LIVE_ROOM: AcWorkgroup = {
  name: "room-1-ui",
  path: LIVE_ROOM_PATH,
  task: "Mobile shell",
  taskTitle: "Mobile shell",
  agents: [
    {
      name: "lead",
      path: LIVE_ORCH_PATH,
      repoPaths: [],
      isCoordinator: true,
      currentCodingAgentId: "codex",
    },
  ],
};

const OFFLINE_ROOM: AcWorkgroup = {
  name: "room-2-api",
  path: OFFLINE_ROOM_PATH,
  task: "Wake API",
  taskTitle: "Wake API",
  agents: [
    {
      name: "lead",
      path: OFFLINE_ORCH_PATH,
      repoPaths: [],
      isCoordinator: true,
      currentCodingAgentId: "codex",
    },
  ],
};

// jsdom answers media queries from its fixed 1024px screen, so the width under test has to
// reach `matchMedia` too. `vi.restoreAllMocks()` in `afterEach` puts the real one back.
function setViewportWidth(width: number): void {
  Object.defineProperty(window, "innerWidth", {
    configurable: true,
    writable: true,
    value: width,
  });
  vi.spyOn(window, "matchMedia").mockImplementation((query) => {
    const maxWidth = /^\(max-width: (\d+)px\)$/.exec(query);
    if (!maxWidth) throw new Error(`unexpected media query: ${query}`);
    return {
      matches: width <= Number(maxWidth[1]),
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    } as unknown as MediaQueryList;
  });
}

function makeQuestion(
  id: number,
  room: string,
  key: string | undefined,
  text: string,
  project = "Alpha",
): QuestionView {
  return {
    id,
    ownerFqn: `${project}:${room}/lead`,
    project,
    projectKey: `proj-${project.toLowerCase()}`,
    room,
    roomKey: key,
    taskTitle: text,
    agent: "lead",
    question: text,
    level1: "Summary",
    level2: "Details",
    options: ["Approve", "Reject"],
    multiple: false,
    blocking: true,
    state: "open",
    turn: "user",
    createdAt: "2026-12-28T14:00:00Z",
    closedAt: null,
    messages: [],
  };
}

interface MobileHarness {
  fake: FakeTransport;
  stops: RoomStopsFixture;
  sessions: Session[];
}

function createMobileHarness(): MobileHarness {
  const fake = new FakeTransport();
  const stops = createRoomStopsFixture(() => clockStore.nowMs);
  stops.stop(LIVE_ROOM_PATH, 4, { opened: false });
  stops.stop(OFFLINE_ROOM_PATH, 12, { opened: false });
  stops.attach(fake);

  const liveSession = session({
    id: "sess-live-1",
    name: "room-1-ui/lead",
    workingDirectory: LIVE_ORCH_PATH,
    status: "running",
    agentId: "codex",
    agentLabel: "Codex",
    isCoordinator: true,
  });
  const exitedSession = session({
    id: "sess-exited-2",
    name: "room-2-api/lead",
    workingDirectory: OFFLINE_ORCH_PATH,
    status: { exited: 0 },
    agentId: "codex",
    agentLabel: "Codex",
    isCoordinator: true,
  });
  const sessions: Session[] = [liveSession, exitedSession];

  const questions: QuestionView[] = [
    makeQuestion(101, "room-1-ui", LIVE_ROOM_KEY, "Ship mobile header?"),
    makeQuestion(102, "room-2-api", OFFLINE_ROOM_KEY, "Wake offline room?"),
    makeQuestion(103, "room-9-unloaded", "unloaded-room-key", "Unloaded room question?", "Ghost"),
  ];

  fake.resolve(
    "get_settings",
    baseSettings({
      projectPaths: [ALPHA_PATH],
      projectPath: ALPHA_PATH,
      themeLight: false,
      mainSidebarSide: "right",
    }),
  );
  fake.resolve("open_project", { path: ALPHA_PATH, registered: true, created: false });
  fake.resolve("discover_project", discovery({ workgroups: [LIVE_ROOM, OFFLINE_ROOM] }));
  fake.resolve("list_temp_rooms", []);
  fake.onInvoke("list_sessions", () => [...sessions]);
  fake.resolve("get_session_context", 48);
  fake.resolve("telegram_list_bridges", []);
  fake.resolve("get_project_color", "indigo");
  fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({
    workgroupRoot,
    task: null,
    taskTitle: null,
    description: "",
    status: null,
    revision: "1",
    statusRecord: null,
    tailIncomplete: false,
  }));
  fake.resolve("question_board_status", {
    openCount: 3,
    hasBlocking: true,
    rooms: [
      { roomKey: LIVE_ROOM_KEY, count: 1, blocking: true, question: "Ship mobile header?" },
      { roomKey: OFFLINE_ROOM_KEY, count: 1, blocking: true, question: "Wake offline room?" },
    ],
  });
  fake.resolve("question_board_list", { questions, hiddenRoomKeys: [] });
  fake.onInvoke("get_replay_snapshot", (args) => ({
    sessionId: String(args.sessionId),
    data: [79, 75],
    cols: 120,
    rows: 30,
    sequence: 1,
  }));
  fake.onInvoke("restart_session", (args) => {
    const woken = session({
      id: "sess-woken-2",
      name: "room-2-api/lead",
      workingDirectory: OFFLINE_ORCH_PATH,
      status: "running",
      agentId: "codex",
      agentLabel: "Codex",
      isCoordinator: true,
    });
    const idx = sessions.findIndex((item) => item.id === args.id);
    if (idx >= 0) sessions[idx] = woken;
    else sessions.push(woken);
    return woken;
  });
  fake.resolve("pty_write", undefined);
  fake.resolve("set_last_prompt", undefined);
  fake.resolve("update_settings", undefined);

  return { fake, stops, sessions };
}

describe("MobileApp & BrowserApp viewport integration (P07)", () => {
  let restoreDom: (() => void) | null = null;
  let activeCleanup: (() => void) | null = null;

  beforeEach(() => {
    restoreDom = installBrowserDomStubs();
    resetUiStoresForTests();
    roomStopsStore.resetForTests();
    sidebarViewStore.resetForTests();
    tempRoomsStore.resetForTests();
    __disposeSettingsSubscriptionsForTests();
    document.documentElement.classList.remove("light-theme");
    localStorage.clear();
    window.history.replaceState(null, "", "/");
    setViewportWidth(1024);
  });

  afterEach(() => {
    activeCleanup?.();
    activeCleanup = null;
    restoreDom?.();
    restoreDom = null;
    roomStopsStore.resetForTests();
    sidebarViewStore.resetForTests();
    tempRoomsStore.resetForTests();
    __disposeSettingsSubscriptionsForTests();
    resetUiStoresForTests();
    document.documentElement.classList.remove("light-theme");
    window.history.replaceState(null, "", "/");
    setViewportWidth(INITIAL_WIDTH);
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it(
    "auto-selects mobile/desktop by width, honors URL overrides, and preserves token on toggle",
    async () => {
    const { fake } = createMobileHarness();

    // 1) Narrow viewport (375px <= 768px) loads mobile shell automatically.
    setViewportWidth(375);
    window.history.replaceState(null, "", `/?remoteToken=${REMOTE_TOKEN}`);
    let rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).not.toBeNull();
      expect(rendered.root.querySelector(".browser-layout")).toBeNull();
    });

    // Toggle Mobile -> Desktop preserves remoteToken and writes ?view=desktop.
    click(rendered.root.querySelector('[data-ac-testid="mobile.viewToggle"]')!);
    await waitFor(() => {
      expect(rendered.root.querySelector(".browser-layout")).not.toBeNull();
      expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).toBeNull();
    });
    let params = new URLSearchParams(window.location.search);
    expect(params.get("view")).toBe("desktop");
    expect(params.get("remoteToken")).toBe(REMOTE_TOKEN);

    // Toggle Desktop -> Mobile preserves remoteToken and writes ?view=mobile.
    click(rendered.root.querySelector('[data-ac-testid="browser.viewToggle"]')!);
    await waitFor(() => {
      expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).not.toBeNull();
      expect(rendered.root.querySelector(".browser-layout")).toBeNull();
    });
    params = new URLSearchParams(window.location.search);
    expect(params.get("view")).toBe("mobile");
    expect(params.get("remoteToken")).toBe(REMOTE_TOKEN);
    rendered.cleanup();
    activeCleanup = null;

    // 2) Wide viewport (1024px > 768px) loads desktop split automatically.
    setViewportWidth(1024);
    window.history.replaceState(null, "", "/");
    rendered = renderWithFakeTransport(() => <BrowserApp />, createMobileHarness().fake);
    activeCleanup = rendered.cleanup;
    expect(rendered.root.querySelector(".browser-layout")).not.toBeNull();
    expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).toBeNull();
    rendered.cleanup();
    activeCleanup = null;

    // 3) Explicit ?view=mobile wins at 1440px, and ?view=desktop wins at 375px.
    setViewportWidth(1440);
    window.history.replaceState(null, "", "/?view=mobile");
    rendered = renderWithFakeTransport(() => <BrowserApp />, createMobileHarness().fake);
    activeCleanup = rendered.cleanup;
    expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).not.toBeNull();
    rendered.cleanup();
    activeCleanup = null;

    setViewportWidth(375);
    window.history.replaceState(null, "", "/?view=desktop");
    rendered = renderWithFakeTransport(() => <BrowserApp />, createMobileHarness().fake);
    activeCleanup = rendered.cleanup;
    expect(rendered.root.querySelector(".browser-layout")).not.toBeNull();
    expect(rendered.root.querySelector('[data-ac-testid="mobile.shell"]')).toBeNull();
  });

  it(
    "runs 3-tab mobile workflow, keeps Updates DOM/scroll, syncs theme, zero switch/resize",
    async () => {
      setViewportWidth(375);
      const { fake } = createMobileHarness();
      const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
      activeCleanup = rendered.cleanup;

      const root = rendered.root;
      const byTestId = <T extends HTMLElement>(id: string) =>
        root.querySelector<T>(`[data-ac-testid="${id}"]`);

      // Default tab is "rooms", running pill shows 1 live session, and all 3 badges hydrate.
      await waitFor(() => {
        expect(byTestId("mobile.tab.rooms")?.getAttribute("aria-selected")).toBe("true");
        expect(byTestId("mobile.runningPill")?.textContent).toBe("1 running");
        expect(byTestId("mobile.tab.questions.badge")?.textContent).toBe("3");
        expect(byTestId("mobile.tab.rooms.badge")?.textContent).toBe("1");
        expect(byTestId("mobile.tab.updates.badge")?.textContent).toBe("2");
      });
      expect(byTestId("mobile.panel.rooms")?.hidden).toBe(false);
      expect(byTestId("mobile.panel.questions")?.hidden).toBe(true);
      expect(byTestId("mobile.panel.updates")?.hidden).toBe(true);

      // Rooms badge reflects filteredRows().length reactively when hideExited toggles.
      click(byTestId("mobile.rooms.filtersToggle")!);
      const hideExited = byTestId<HTMLInputElement>("mobile.rooms.hideExitedToggle")!;
      hideExited.checked = false;
      hideExited.dispatchEvent(new Event("change", { bubbles: true }));
      expect(byTestId("mobile.tab.rooms.badge")?.textContent).toBe("3");
      hideExited.checked = true;
      hideExited.dispatchEvent(new Event("change", { bubbles: true }));
      expect(byTestId("mobile.tab.rooms.badge")?.textContent).toBe("1");

      // Theme sync via backend theme_changed event.
      fake.emitFromBackend("theme_changed", { light: true });
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(true),
      );
      fake.emitFromBackend("theme_changed", { light: false });
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(false),
      );

      // Flow A: Tab 2 (Rooms) tap -> Mobile Terminal -> QB (1) -> Tab 1 focused on room-1-ui.
      const liveRoomKey = normalizeProjectPathForCompare(LIVE_ROOM_PATH);
      click(root.querySelector(`[data-room-key="${liveRoomKey}"]`)!);
      await waitFor(() => {
        expect(byTestId("mobile.main")?.hidden).toBe(true);
        expect(byTestId("mobile.terminal.title")?.textContent).toBe("Mobile shell");
        expect(byTestId("mobile.terminal.qb")?.textContent).toBe("QB (1)");
      });
      click(byTestId("mobile.terminal.qb")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.root")).toBeNull();
        expect(byTestId("mobile.main")?.hidden).toBe(false);
        expect(byTestId("mobile.tab.questions")?.getAttribute("aria-selected")).toBe("true");
        const pills = [...root.querySelectorAll(".qb-filter-pill")].map((el) => el.textContent);
        expect(pills).toContain("Project: Alpha");
        expect(pills).toContain("Room: room-1-ui");
      });

      // Flow B: Tab 1 (Question Board) clear filters, preserve search filter across >_ Terminal
      // -> offline Wake (activateAfter: false) -> <- Back restores Tab 1 & filters.
      click(byTestId("questions.filtersToggle")!);
      click(byTestId("questions.clearFilters")!);
      const qbSearch = byTestId<HTMLInputElement>("questions.search")!;
      qbSearch.value = "Wake";
      qbSearch.dispatchEvent(new Event("input", { bubbles: true }));
      await waitFor(() => {
        expect(root.querySelectorAll(".qb-room-terminal")).toHaveLength(1);
      });
      click(root.querySelector(".qb-room-terminal")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.offline")).not.toBeNull();
        expect(byTestId("mobile.terminal.title")?.textContent).toBe("Wake API");
      });
      click(byTestId("mobile.terminal.wake")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.offline")).toBeNull();
        expect(fake.callsFor("get_replay_snapshot")).toContainEqual({
          cmd: "get_replay_snapshot",
          args: { sessionId: "sess-woken-2" },
        });
      });
      expect(fake.lastCall("restart_session")?.args).toMatchObject({
        id: "sess-exited-2",
        activateAfter: false,
      });

      click(byTestId("mobile.terminal.back")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.root")).toBeNull();
        expect(byTestId("mobile.tab.questions")?.getAttribute("aria-selected")).toBe("true");
        expect(byTestId<HTMLInputElement>("questions.search")?.value).toBe("Wake");
        expect(byTestId("mobile.runningPill")?.textContent).toBe("2 running");
        expect(byTestId("mobile.tab.rooms.badge")?.textContent).toBe("2");
      });

      // Unloaded room >_ Terminal shows info toast via ToastHost without crashing.
      qbSearch.value = "Unloaded";
      qbSearch.dispatchEvent(new Event("input", { bubbles: true }));
      await waitFor(() => {
        expect(root.querySelectorAll(".qb-room-terminal")).toHaveLength(1);
      });
      click(root.querySelector(".qb-room-terminal")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.root")).toBeNull();
        const toast = document.body.querySelector('[data-ac-testid="toast.item"]');
        expect(toast?.textContent).toContain("room-9-unloaded");
      });

      // Flow C: Tab 3 (Updates) tap -> marks Opened, decrements badge -> Terminal -> <- Back
      // preserves exact mounted UpdatesView DOM node & scrollTop without re-calling list_sessions.
      click(byTestId("mobile.tab.updates")!);
      await waitFor(() => {
        expect(byTestId("mobile.tab.updates")?.getAttribute("aria-selected")).toBe("true");
        expect(byTestId("updates.entry.room-1-ui")).not.toBeNull();
      });
      const updatesBefore = root.querySelector<HTMLElement>(".updates-view")!;
      updatesBefore.scrollTop = 180;
      const listSessionsBefore = fake.callsFor("list_sessions").length;

      click(byTestId("updates.entry.room-1-ui")!.querySelector(".update-entry-main")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.root")).not.toBeNull();
        expect(byTestId("mobile.main")?.hidden).toBe(true);
        expect(byTestId("mobile.tab.updates.badge")?.textContent).toBe("1");
      });
      click(byTestId("mobile.terminal.back")!);
      await waitFor(() => {
        expect(byTestId("mobile.terminal.root")).toBeNull();
        expect(byTestId("mobile.main")?.hidden).toBe(false);
        expect(byTestId("mobile.tab.updates")?.getAttribute("aria-selected")).toBe("true");
      });
      expect(root.querySelector(".updates-view")).toBe(updatesBefore);
      expect(updatesBefore.scrollTop).toBe(180);
      expect(fake.callsFor("list_sessions")).toHaveLength(listSessionsBefore);
      expect(byTestId("updates.entry.room-1-ui")?.textContent).toContain("Opened");

      // Flow D: Tab 3 Open QB Focused -> switches to Tab 1 focused on room-2-api.
      click(byTestId("updates.entry.room-2-api.board")!);
      await waitFor(() => {
        expect(byTestId("mobile.tab.questions")?.getAttribute("aria-selected")).toBe("true");
        expect(byTestId<HTMLSelectElement>("questions.filter.room")?.value).toBe("room-2-api");
      });

      // Flow E: Tab 3 Dismiss -> ToastHost renders "Room dismissed." + "Undo" -> Restore works.
      click(byTestId("mobile.tab.updates")!);
      await waitFor(() => expect(byTestId("updates.entry.room-1-ui")).not.toBeNull());
      click(byTestId("updates.entry.room-1-ui.dismiss")!);
      await waitFor(() => {
        expect(byTestId("updates.entry.room-1-ui")).toBeNull();
        const toast = [...document.body.querySelectorAll('[data-ac-testid="toast.item"]')].find(
          (el) => el.textContent?.includes("Room dismissed."),
        );
        expect(toast).not.toBeUndefined();
        expect(toast?.querySelector('[data-ac-testid="toast.item.action"]')?.textContent).toBe(
          "Undo",
        );
      });
      click(byTestId("updates.dismissed")!);
      await waitFor(() => expect(byTestId("updates.entry.room-1-ui")).not.toBeNull());
      click(byTestId("updates.entry.room-1-ui.dismiss")!);
      await waitFor(() => {
        expect(byTestId("updates.dismissed")).toBeNull();
        expect(byTestId("updates.entry.room-1-ui")).not.toBeNull();
      });

      // Global negative controls (P2): zero switch_session and zero pty_resize across entire flow.
      expect(fake.callsFor("switch_session")).toEqual([]);
      expect(fake.callsFor("pty_resize")).toEqual([]);

      // Paired non-vacuous positive assertions proving real IPC calls occurred.
      expect(fake.callsFor("list_sessions").length).toBeGreaterThan(0);
      expect(fake.callsFor("question_board_list").length).toBeGreaterThan(0);
      expect(fake.callsFor("room_stops_list").length).toBeGreaterThan(0);
      expect(fake.callsFor("room_stops_mark").length).toBeGreaterThan(0);
      expect(fake.callsFor("get_replay_snapshot").length).toBeGreaterThan(0);
      expect(fake.callsFor("restart_session")).toHaveLength(1);
    },
  );

  describe("mobile theme choice (#6244)", () => {
    const THEME_KEY = "agentscommander.mobile.theme";
    const pageIsLight = () => document.documentElement.classList.contains("light-theme");

    /** Loads the page fresh, with `appLight` as the saved app theme once `settings` resolves. */
    function openPage(appLight: boolean, settings?: Promise<void>) {
      activeCleanup?.();
      document.documentElement.classList.remove("light-theme");
      setViewportWidth(375);
      const { fake } = createMobileHarness();
      const saved = baseSettings({ projectPaths: [], projectPath: null, themeLight: appLight });
      fake.onInvoke("get_settings", async () => {
        await settings;
        return saved;
      });
      const { root, cleanup } = renderWithFakeTransport(() => <BrowserApp />, fake);
      activeCleanup = cleanup;
      const button = (id: string) =>
        root.querySelector<HTMLButtonElement>(`[data-ac-testid="${id}"]`)!;
      const settingsApplied = async () => {
        await waitFor(() => expect(fake.callsFor("get_settings")).not.toEqual([]));
        await new Promise((resolve) => setTimeout(resolve, 0));
      };
      return { fake, button, settingsApplied, toggle: () => button("mobile.themeToggle") };
    }

    it("follows the app theme until the first tap, then keeps the choice on reload", async () => {
      let page = openPage(true);
      await waitFor(() => expect(pageIsLight()).toBe(true));
      expect(page.toggle().getAttribute("aria-label")).toBe("Switch to dark theme");

      click(page.toggle());
      expect(pageIsLight()).toBe(false);
      expect(page.toggle().getAttribute("aria-label")).toBe("Switch to light theme");
      expect(localStorage.getItem(THEME_KEY)).toBe("dark");
      page.fake.emitFromBackend("theme_changed", { light: true });
      expect(pageIsLight()).toBe(false);
      // Let pending work settle first: a delayed app-wide call must be caught too.
      await page.settingsApplied();
      expect(page.fake.callsFor("set_theme_light")).toEqual([]);
      expect(page.fake.callsFor("update_settings")).toEqual([]);
      expect(page.fake.callsFor("broadcast_event")).toEqual([]);

      page = openPage(true);
      expect(page.toggle().getAttribute("aria-label")).toBe("Switch to light theme");
      await page.settingsApplied();
      expect(pageIsLight()).toBe(false);
      click(page.toggle());
      expect(pageIsLight()).toBe(true);
      expect(localStorage.getItem(THEME_KEY)).toBe("light");
    });

    it("keeps a tap made before the settings load", async () => {
      let release = () => {};
      const page = openPage(true, new Promise((resolve) => { release = resolve; }));
      await page.settingsApplied();
      expect(pageIsLight()).toBe(false);
      click(page.toggle());
      click(page.toggle());
      expect(pageIsLight()).toBe(false);
      release();
      await page.settingsApplied();
      expect(pageIsLight()).toBe(false);
      click(page.button("mobile.viewToggle"));
      expect(pageIsLight()).toBe(true);
    });

    it("applies the app theme in the desktop layout and the choice in the mobile one", async () => {
      localStorage.setItem(THEME_KEY, "light");
      const { fake, button, settingsApplied } = openPage(false);
      expect(pageIsLight()).toBe(true);
      await settingsApplied();

      click(button("mobile.viewToggle"));
      expect(pageIsLight()).toBe(false);
      fake.emitFromBackend("theme_changed", { light: true });
      expect(pageIsLight()).toBe(true);
      // ThemeButton writes the class itself; a repeated app theme must still win.
      document.documentElement.classList.remove("light-theme");
      fake.emitFromBackend("theme_changed", { light: true });
      expect(pageIsLight()).toBe(true);
      fake.emitFromBackend("theme_changed", { light: false });
      expect(pageIsLight()).toBe(false);

      click(button("browser.viewToggle"));
      expect(pageIsLight()).toBe(true);
    });

    it("applies the choice again on an app theme event after an outside class change", async () => {
      localStorage.setItem(THEME_KEY, "light");
      const { fake, settingsApplied, toggle } = openPage(false);
      await settingsApplied();
      expect(pageIsLight()).toBe(true);

      // A ThemeButton save that fails after the layout switch removes the class directly.
      document.documentElement.classList.remove("light-theme");
      fake.emitFromBackend("theme_changed", { light: false });
      expect(pageIsLight()).toBe(true);
      expect(toggle().getAttribute("aria-label")).toBe("Switch to dark theme");
      click(toggle());
      expect(pageIsLight()).toBe(false);
      expect(localStorage.getItem(THEME_KEY)).toBe("dark");
    });

    it.each(["access", "quota", "invalid"])(
      "falls back to the app theme and still switches with %s storage",
      async (failure) => {
        const deny = () => { throw new Error(failure); };
        if (failure === "access") vi.spyOn(window, "localStorage", "get").mockImplementation(deny);
        if (failure === "quota") vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
        if (failure === "invalid") localStorage.setItem(THEME_KEY, "LIGHT");
        const { button, toggle } = openPage(true);
        await waitFor(() => expect(pageIsLight()).toBe(true));
        click(toggle());
        expect(pageIsLight()).toBe(false);
        click(button("mobile.viewToggle"));
        expect(pageIsLight()).toBe(true);
        click(button("browser.viewToggle"));
        expect(pageIsLight()).toBe(false);
      },
    );
  });

  it("pins mobile-shell.css cascade for Updates borders and Question Board selection", async () => {
    const moduleUrl = import.meta.url;
    const shellRules = scanSheet(new URL("./styles/mobile-shell.css", moduleUrl));

    // B1: --updates-line is defined on .mob-shell so UpdatesView action borders render.
    const shellBody = soleRuleBody(shellRules, ".mob-shell");
    expect(declValue(shellBody, "--updates-line")).toBe(
      "color-mix(in srgb, var(--sidebar-fg) 16%, transparent)",
    );

    // B2: embedded Question Board restores text selection under sidebar.css user-select: none.
    const selectRules = shellRules.filter((rule) => rule.body.includes("user-select"));
    expect(selectRules).toHaveLength(1);
    const selectRule = selectRules[0]!;
    expect(selectRule.selectors).toEqual([
      ".mob-panel > .qb-page",
      ".mob-panel > .qb-page .qb-options label",
      ".mob-panel > .qb-page .qb-action-label",
    ]);
    expect(declValue(selectRule.body, "-webkit-user-select")).toBe("text");
    expect(declValue(selectRule.body, "user-select")).toBe("text");

    // Non-vacuous DOM binding: every pinned selector matches rendered mobile nodes.
    setViewportWidth(375);
    const { fake } = createMobileHarness();
    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    activeCleanup = rendered.cleanup;
    const root = rendered.root;

    click(root.querySelector('[data-ac-testid="mobile.tab.updates"]')!);
    await waitFor(() => {
      expect(
        root.querySelector(".mob-shell .mob-panel .updates-view .update-action"),
      ).not.toBeNull();
    });

    click(root.querySelector('[data-ac-testid="mobile.tab.questions"]')!);
    await waitFor(() => {
      expect(root.querySelector('[data-ac-testid="questions.card.101.header"]')).not.toBeNull();
    });
    click(root.querySelector('[data-ac-testid="questions.card.101.header"]')!);
    await waitFor(() => {
      for (const selector of selectRule.selectors) {
        expect(root.querySelectorAll(selector).length, selector).toBeGreaterThan(0);
      }
    });
  });
});
