// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toastStore } from "../../shared/stores/toasts";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  contextMenu,
  discovery,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
} from "../../shared/testing/ui-harness";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import ProjectPanel from "./ProjectPanel";

const platform = vi.hoisted(() => ({ isTauri: true }));
vi.mock("../../shared/platform", () => ({
  get isTauri() {
    return platform.isTauri;
  },
  get isBrowser() {
    return !platform.isTauri;
  },
  isWindows: false,
  isQuestionsPage: false,
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: { getByLabel: vi.fn(async () => null) },
}));

const FOO = "/a/Foo";
const ROOM = `${FOO}/.ac/room-1-x`;
const LEAD = `${ROOM}/__agent_lead`;
// The keys the backend gives to those two paths.
const PROJECT_KEY = "0d74dab19e3c64bf6e0f2e2c753c362e";
const ROOM_KEY = "439db738f9ae42e39c2a292e978450d0";
const ONE = "1 question in this project needs your answer. Open the question board";
const TWO_BLOCKING =
  "2 questions in this project need your answer (blocking). Open the question board";

let fake: FakeTransport;
let cleanups: (() => void)[];

/** A timer turn: enough for the fake backend, and for a menu to start listening. */
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
const $ = (selector: string) => document.querySelector<HTMLElement>(selector);
const header = () => $(".project-header")!;
const projectBadge = () => $(".project-header .question-board-count");
const leadBadge = () => $(".replica-item .room-question-count");
const leadRow = () => leadBadge()!.closest(".replica-item")!;
const lastIndicators = () => [...document.querySelectorAll(".project-header-indicator--last")];
const opened = () => fake.callsFor("question_board_open").map(({ args }) => args);
const toasts = () => toastStore.items.map(({ kind, message }) => ({ kind, message }));

function pending(count: number, blocking = false): void {
  const counts = count > 0 ? { count, blocking } : undefined;
  fake.resolve("question_board_status", {
    openCount: count,
    hasBlocking: blocking,
    rooms: counts ? [{ roomKey: ROOM_KEY, ...counts }] : [],
    projects: counts ? [{ projectKey: PROJECT_KEY, ...counts }] : [],
  });
}

async function mount(files = 0): Promise<void> {
  fake.resolve("get_project_file_difference", { count: files });
  const rendered = renderWithFakeTransport(() => <ProjectPanel />, fake);
  cleanups.push(rendered.cleanup);
  await projectStore.createAndLoad(FOO);
  await settled();
  await settled();
}

beforeEach(() => {
  platform.isTauri = true;
  cleanups = [installBrowserDomStubs()];
  resetUiStoresForTests();
  fake = new FakeTransport();
  fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
  fake.resolve("list_unresolved_loop_targets", []);
  fake.resolve("get_project_color", null);
  fake.resolve("question_board_open", null);
  fake.resolve("switch_session", null);
  fake.resolve("focus_main_window", null);
  fake.onInvoke("task_get_snapshot_at", ({ workgroupRoot }) => ({
    workgroupRoot, taskTitle: "Ship it", status: null, description: "",
  }));
  fake.resolve("discover_project", discovery({
    workgroups: [{
      name: "room-1-x", path: ROOM, task: null, taskTitle: "Ship it",
      agents: [{ name: "lead", path: LEAD, repoPaths: [], isCoordinator: true }],
    }],
  }));
  sessionsStore.setSessions([session({
    id: "lead", name: "room-1-x/lead", workingDirectory: LEAD, status: "running",
  })]);
});

afterEach(() => {
  cleanups.reverse().forEach((cleanup) => cleanup());
  resetUiStoresForTests();
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

describe("project questions badge", () => {
  it("shows without the file number, also collapsed, as the only last indicator", async () => {
    pending(2, true);
    await mount();
    const check = () => {
      const badge = projectBadge()!;
      expect(badge.textContent).toBe("2");
      expect(badge.title).toBe(TWO_BLOCKING);
      expect(badge.getAttribute("aria-label")).toBe(TWO_BLOCKING);
      expect(badge.classList.contains("blocking")).toBe(true);
      expect(badge.closest(".project-header-main")).toBeNull();
      expect(lastIndicators()).toEqual([badge]);
      expect(header().classList.contains("project-header--has-indicator")).toBe(true);
    };
    expect($(".project-file-difference")).toBeNull();
    check();
    const toggle = $(".project-header-main")!;
    click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    check();
  });

  it("sits right before the file number, which stays the last indicator", async () => {
    pending(1);
    await mount(7);
    const badge = projectBadge()!;
    const files = $(".project-file-difference")!;
    expect(files.textContent).toBe("7");
    expect(badge.nextElementSibling).toBe(files);
    expect(lastIndicators()).toEqual([files]);
    expect(badge.title).toBe(ONE);
    expect(badge.classList.contains("blocking")).toBe(false);
  });

  it("follows the board, and leaves with its reserve when nothing waits", async () => {
    pending(1);
    await mount();
    expect(projectBadge()?.textContent).toBe("1");

    pending(2, true);
    fake.emitFromBackend("question_board_changed", { openCount: 2 });
    await settled();
    expect(projectBadge()?.textContent).toBe("2");
    expect(projectBadge()?.classList.contains("blocking")).toBe(true);

    pending(0);
    fake.emitFromBackend("question_board_changed", { openCount: 0 });
    await settled();
    expect(projectBadge()).toBeNull();
    expect(header().classList.contains("project-header--has-indicator")).toBe(false);
  });

  it("opens the board on the project only, and does not collapse it", async () => {
    pending(1);
    await mount();
    fake.clearCalls();
    click(projectBadge()!);
    await settled();
    expect(opened()).toEqual([{ project: "Foo", room: undefined }]);
    expect(fake.calls).toHaveLength(1);
    expect($(".project-header-main")!.getAttribute("aria-expanded")).toBe("true");
  });

  it("opens a new tab on the project only in browser mode", async () => {
    platform.isTauri = false;
    const open = vi.spyOn(window, "open").mockImplementation(() => null);
    pending(1);
    await mount();
    click(projectBadge()!);
    await settled();
    expect(open).toHaveBeenCalledOnce();
    const { searchParams } = new URL(String(open.mock.calls[0][0]), "http://localhost");
    expect(searchParams.get("window")).toBe("questions");
    expect(searchParams.get("project")).toBe("Foo");
    expect(searchParams.has("room")).toBe(false);
    expect(opened()).toEqual([]);
  });

  it.each([
    ["the text of the backend", "The board is busy", "The board is busy"],
    ["a default text", new Error("x"), "The question board could not open. Try again."],
  ])("shows %s when the board does not open", async (_case, reason, message) => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    pending(1);
    await mount();
    fake.onInvoke("question_board_open", () => {
      throw reason;
    });
    click(projectBadge()!);
    await settled();
    expect(toasts()).toEqual([{ kind: "error", message }]);
  });
});

describe("orchestrator questions badge", () => {
  it("takes the focus and opens the board, never the session of its row", async () => {
    pending(1);
    await mount();
    const badge = leadBadge()!;
    fake.clearCalls();
    badge.focus();
    expect(document.activeElement).toBe(badge);
    for (const key of ["Enter", " "]) {
      badge.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    }
    await settled();
    expect(fake.calls).toEqual([]);

    click(badge);
    await settled();
    expect(fake.calls).toEqual([
      { cmd: "question_board_open", args: { project: "Foo", room: "room-1-x" } },
    ]);

    // Positive control: the same row, outside the badge, does open its session.
    click(leadRow());
    await settled();
    expect(fake.callsFor("switch_session")).toHaveLength(1);
    expect(opened()).toHaveLength(1);
  });
});

describe("a badge click with a right-click menu open", () => {
  const menus = { header, row: leadRow };
  const badges = {
    project: { badge: projectBadge, target: { project: "Foo", room: undefined } },
    orchestrator: { badge: leadBadge, target: { project: "Foo", room: "room-1-x" } },
  };

  it.each([
    ["header", "project"],
    ["header", "orchestrator"],
    ["row", "project"],
    ["row", "orchestrator"],
  ] as const)("closes the %s menu and opens the board from the %s badge", async (menu, name) => {
    pending(1);
    await mount();
    contextMenu(menus[menu]());
    await settled();
    expect($(".session-context-menu")).not.toBeNull();
    click(badges[name].badge()!);
    await settled();
    expect($(".session-context-menu")).toBeNull();
    expect(opened()).toEqual([badges[name].target]);
  });
});
