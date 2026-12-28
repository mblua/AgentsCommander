// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __setTransportForTests } from "../shared/ipc";
import type { QuestionView } from "../shared/question-board";
import { FakeTransport } from "../shared/testing/fake-transport";
import QuestionsApp, { type QuestionsAppProps } from "./App";

const FILTERS_KEY = "agentscommander.questions.filters.v1";

function question(id: number, overrides: Partial<QuestionView> = {}): QuestionView {
  return {
    id,
    ownerFqn: "Foo:room-1/agent",
    project: "Foo",
    projectKey: "proj-foo-key",
    room: "room-1",
    roomKey: "room-1-key",
    taskTitle: "Ship release",
    agent: "agent",
    question: `Question ${id}?`,
    level1: `Explanation ${id}`,
    level2: `Detail ${id}`,
    options: ["Yes", "No"],
    multiple: false,
    blocking: false,
    state: "open",
    turn: "user",
    createdAt: "2026-12-28T10:00:00Z",
    closedAt: null,
    messages: [],
    ...overrides,
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

let fake: FakeTransport;
let restoreTransport: () => void;
let root: HTMLDivElement | undefined;
let dispose: (() => void) | undefined;

function mountApp(
  renderProps: () => QuestionsAppProps,
  questions: QuestionView[] | Promise<{ questions: QuestionView[]; hiddenRoomKeys?: string[] }>,
) {
  fake.onInvoke("question_board_list", async () => {
    const resolved = await questions;
    return Array.isArray(resolved) ? { questions: resolved, hiddenRoomKeys: [] } : resolved;
  });
  root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <QuestionsApp {...renderProps()} />, root);
}

function unmountApp() {
  dispose?.();
  dispose = undefined;
  root?.remove();
  root = undefined;
}

const byTestId = <T extends HTMLElement>(id: string) =>
  root!.querySelector<T>(`[data-ac-testid="questions.${id}"]`);
const pills = () =>
  [...root!.querySelectorAll<HTMLElement>(".qb-filter-pill")].map((el) => el.textContent);
const visibleIds = () =>
  [...root!.querySelectorAll<HTMLElement>("[data-question-id]")]
    .filter((card) => !card.closest("[hidden]"))
    .map((card) => Number(card.dataset.questionId));
const choose = (name: "project" | "room" | "state", value: string) => {
  const select = byTestId<HTMLSelectElement>(`filter.${name}`)!;
  select.value = value;
  select.dispatchEvent(new Event("change"));
};
const typeSearch = (value: string) => {
  const input = byTestId<HTMLInputElement>("search")!;
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
};

beforeEach(() => {
  localStorage.clear();
  fake = new FakeTransport();
  fake.resolve("get_settings", { mainZoom: 1 });
  fake.resolve("question_board_view_changed", { ok: true });
  restoreTransport = __setTransportForTests(fake);
  window.scrollBy = vi.fn() as typeof window.scrollBy;
});

afterEach(() => {
  unmountApp();
  restoreTransport();
  window.history.replaceState(null, "", "/");
  delete document.documentElement.dataset.window;
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("QuestionsApp embedded mode", () => {
  it(
    "starts collapsed without select ref crash, shows pills, syncs selects, and clears filters",
    async () => {
    const rows = [
      question(1, { project: "Foo", room: "room-1", roomKey: "rk-1" }),
      question(2, { project: "Bar", projectKey: "proj-bar-key", room: "room-2", roomKey: "rk-2" }),
      question(3, {
        project: "Foo",
        room: "room-1",
        roomKey: "rk-1",
        state: "closed-by-user",
        turn: null,
      }),
    ];
    mountApp(() => ({ embedded: true }), rows);
    await flush();

    expect(root!.querySelector(".qb-page")?.classList.contains("qb-embedded")).toBe(true);
    expect(root!.querySelector(".qb-bar-collapsed")).not.toBeNull();
    expect(root!.querySelector(".qb-zoom")).toBeNull();
    expect(byTestId("filter.project")).toBeNull();
    expect(byTestId("filter.room")).toBeNull();
    expect(byTestId("clearFilters")).toBeNull();
    expect(pills()).toEqual(["State: Open"]);

    const toggle = byTestId<HTMLButtonElement>("filtersToggle")!;
    expect(toggle.textContent?.trim()).toBe("Expand");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    toggle.click();

    expect(byTestId<HTMLButtonElement>("filtersToggle")!.textContent?.trim()).toBe("Collapse");
    expect(byTestId("clearFilters")).not.toBeNull();
    expect(root!.querySelector(".qb-zoom")).toBeNull();
    expect(byTestId<HTMLSelectElement>("filter.state")!.value).toBe("open");
    expect(byTestId<HTMLSelectElement>("filter.project")!.value).toBe("");
    expect(byTestId<HTMLSelectElement>("filter.room")!.value).toBe("");

    choose("state", "all");
    choose("project", "Foo");
    choose("room", "room-1");
    typeSearch("Question");
    byTestId<HTMLButtonElement>("filtersToggle")!.click();

    expect(pills()).toEqual(["State: All", "Project: Foo", "Room: room-1", "Search: Question"]);

    // Re-expand and verify selects re-sync immediately after remounting.
    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    expect(byTestId<HTMLSelectElement>("filter.state")!.value).toBe("all");
    expect(byTestId<HTMLSelectElement>("filter.project")!.value).toBe("Foo");
    expect(byTestId<HTMLSelectElement>("filter.room")!.value).toBe("room-1");

    // Clear room so Focus checkbox becomes visible and shows Focus pill when collapsed.
    choose("room", "");
    byTestId<HTMLInputElement>("focus")!.click();
    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    expect(pills()).toEqual(["State: All", "Project: Foo", "Search: Question", "Focus"]);

    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    byTestId<HTMLButtonElement>("clearFilters")!.click();
    expect(byTestId<HTMLSelectElement>("filter.state")!.value).toBe("open");
    expect(byTestId<HTMLSelectElement>("filter.project")!.value).toBe("");
    expect(byTestId<HTMLSelectElement>("filter.room")!.value).toBe("");
    expect(byTestId<HTMLInputElement>("search")!.value).toBe("");
  });

  it(
    "never touches saved filters, window dataset, zoom, or scrollBy; standalone control does",
    async () => {
      const rawSaved =
        '{ "text":"Question 1", "project":"Foo", "room":"room-1", "state":"all", "focus":true }';
    localStorage.setItem(FILTERS_KEY, rawSaved);
    window.history.replaceState(null, "", "/?window=questions&project=Bar&room=room-9&view=app");
    const getItemSpy = vi.spyOn(Storage.prototype, "getItem");
    const setItemSpy = vi.spyOn(Storage.prototype, "setItem");

    const rows = [
      question(1, { project: "Foo", room: "room-1", roomKey: "rk-1" }),
      question(2, { project: "Bar", projectKey: "proj-bar-key", room: "room-9", roomKey: "rk-9" }),
    ];
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (
      this: Element,
    ) {
      const cards = [...root!.querySelectorAll("[data-question-id]")].map((el) =>
        Number(el.getAttribute("data-question-id")),
      );
      const index = cards.indexOf(Number(this.getAttribute("data-question-id")));
      const top = this.hasAttribute("data-question-id") ? 100 + index * 120 : 0;
      const bottom = this.hasAttribute("data-question-id") ? top + 100 : 50;
      return { top, bottom } as DOMRect;
    });
    mountApp(() => ({ embedded: true }), rows);
    await flush();

    expect(document.documentElement.dataset.window).toBeUndefined();
    expect(fake.callsFor("get_settings")).toEqual([]);
    expect(fake.callsFor("question_board_view_changed")).toEqual([]);
    expect(visibleIds()).toEqual([2, 1]);

    // Trigger an anchor-shifting refresh inserting a blocking card above card 2 (+120px shift);
    // embedded mode must skip window.scrollBy.
    fake.resolve("question_board_list", {
      questions: [
        ...rows,
        question(99, {
          project: "Bar",
          projectKey: "proj-bar-key",
          room: "room-9",
          roomKey: "rk-9",
          blocking: true,
        }),
      ],
      hiddenRoomKeys: [],
    });
    fake.emitFromBackend("question_board_changed", { openCount: 3 });
    await flush();
    expect(visibleIds()).toEqual([99, 2, 1]);
    expect(window.scrollBy).not.toHaveBeenCalled();

    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    choose("project", "Foo");
    choose("state", "all");
    byTestId<HTMLButtonElement>("clearFilters")!.click();

    expect(getItemSpy.mock.calls.filter(([key]) => key === FILTERS_KEY)).toEqual([]);
    expect(setItemSpy.mock.calls).toEqual([]);
    expect(localStorage.getItem(FILTERS_KEY)).toBe(rawSaved);
    expect(window.scrollBy).not.toHaveBeenCalled();

    // Non-vacuous standalone control: DOES set data-window, mount zoom, touch localStorage,
    // scrollBy(0, 120) on anchor shift, and keep .qb-room-hide as a direct child of .qb-room-row.
    unmountApp();
    getItemSpy.mockClear();
    setItemSpy.mockClear();
    vi.mocked(window.scrollBy).mockClear();
    window.history.replaceState(null, "", "/?window=questions");
    mountApp(() => ({}), rows);
    await flush();

    expect(document.documentElement.dataset.window).toBe("questions");
    expect(root!.querySelector(".qb-zoom")).not.toBeNull();
    expect(fake.callsFor("get_settings")).toHaveLength(1);
    expect(getItemSpy.mock.calls.some(([key]) => key === FILTERS_KEY)).toBe(true);
    choose("state", "open");
    expect(setItemSpy.mock.calls.some(([key]) => key === FILTERS_KEY)).toBe(true);

    // Matching anchor-shifting refresh in standalone mode (card 1 in Foo/room-1 shifts +120px).
    fake.resolve("question_board_list", {
      questions: [
        ...rows,
        question(98, {
          project: "Foo",
          room: "room-1",
          roomKey: "rk-1",
          blocking: true,
          question: "Question 1 urgent?",
        }),
      ],
      hiddenRoomKeys: [],
    });
    fake.emitFromBackend("question_board_changed", { openCount: 3 });
    await flush();
    expect(visibleIds()).toEqual([98, 1]);
    expect(window.scrollBy).toHaveBeenCalledWith(0, 120);

    const hideButton = root!.querySelector<HTMLButtonElement>(".qb-room-hide")!;
    const roomButton = root!.querySelector<HTMLButtonElement>(".qb-room")!;
    expect(hideButton.parentElement).toBe(roomButton.parentElement);
    expect(root!.querySelector(".qb-room-actions")).toBeNull();
  });

  it(
    "applies focusedRoom arriving before initial list resolves for open, closed-only, and empty",
    async () => {
      const rows = [
        question(1, { project: "Foo", room: "room-open", roomKey: "rk-open" }),
        question(2, {
          project: "Foo",
          room: "room-closed",
          roomKey: "rk-closed",
          state: "closed-by-agent",
          turn: null,
        }),
        question(3, {
          project: "Bar",
          projectKey: "proj-bar-key",
          room: "room-other",
          roomKey: "rk-other",
        }),
      ];

      // Case 1: room with open questions before list resolves.
      let resolveList!: (value: { questions: QuestionView[] }) => void;
      type FocusedTarget = { project: string; room: string; nonce: number } | null;
      const [focused, setFocused] = createSignal<FocusedTarget>({
        project: "Foo",
        room: "room-open",
        nonce: 1,
      });
    mountApp(
      () => ({ embedded: true, focusedRoom: focused() }),
      new Promise((resolve) => { resolveList = resolve; }),
    );
    await flush();
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-open"]);
    resolveList({ questions: rows });
    await flush();
    expect(visibleIds()).toEqual([1]);
    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    expect(byTestId<HTMLSelectElement>("filter.project")!.value).toBe("Foo");
    expect(byTestId<HTMLSelectElement>("filter.room")!.value).toBe("room-open");
    unmountApp();

    // Case 2: room with only closed questions before list resolves -> .qb-empty + Clear filters.
    mountApp(
      () => ({
        embedded: true,
        focusedRoom: { project: "Foo", room: "room-closed", nonce: 2 },
      }),
      new Promise((resolve) => { resolveList = resolve; }),
    );
    await flush();
    resolveList({ questions: rows });
    await flush();
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-closed"]);
    expect(byTestId("empty")).not.toBeNull();
    expect(byTestId("empty")!.querySelector("button")?.textContent).toBe("Clear filters");
    // Switching State to Closed reveals the closed question in that room.
    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    choose("state", "closed");
    expect(visibleIds()).toEqual([2]);
    unmountApp();

    // Case 3: room with 0 questions of any state before list resolves -> preserved across refresh.
    mountApp(
      () => ({
        embedded: true,
        focusedRoom: { project: "Foo", room: "room-empty", nonce: 3 },
      }),
      new Promise((resolve) => { resolveList = resolve; }),
    );
    await flush();
    resolveList({ questions: rows });
    await flush();
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-empty"]);
    expect(byTestId("empty")).not.toBeNull();
    expect(visibleIds()).toEqual([]);

    // Background refresh while pinned keeps the empty-room filter instead of clearing room to "".
    fake.resolve("question_board_list", { questions: rows, hiddenRoomKeys: [] });
    fake.emitFromBackend("question_board_changed", { openCount: 2 });
    await flush();
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-empty"]);
    expect(byTestId("empty")).not.toBeNull();

    // Clicking Clear filters unpins and reveals all open questions.
    byTestId("empty")!.querySelector("button")!.click();
    expect(pills()).toEqual(["State: Open"]);
    expect(visibleIds()).toEqual([3, 1]);
    setFocused(null);
  });

  it(
    "applies focusedRoom after load, expanding collapsed groups and re-focusing on new nonce",
    async () => {
      const rows = [
        question(1, { project: "Foo", room: "room-1", roomKey: "rk-1" }),
        question(2, {
          project: "Bar",
          projectKey: "proj-bar-key",
          room: "room-2",
          roomKey: "rk-2",
        }),
      ];
      type FocusedTarget = { project: string; room: string; nonce: number } | null;
      const [focused, setFocused] = createSignal<FocusedTarget>(null);
    mountApp(() => ({ embedded: true, focusedRoom: focused() }), rows);
    await flush();
    expect(visibleIds()).toEqual([2, 1]);

    // Collapse Foo project and room-1 before focusedRoom arrives.
    const projectButtons = [...root!.querySelectorAll<HTMLButtonElement>(".qb-project")];
    const fooProject = projectButtons.find((btn) => btn.textContent?.includes("Foo"))!;
    const roomButtons = [...root!.querySelectorAll<HTMLButtonElement>(".qb-room")];
    const roomOne = roomButtons.find((btn) => btn.textContent?.includes("room-1"))!;
    roomOne.click();
    fooProject.click();
    expect(visibleIds()).toEqual([2]);

    // Post-load focusedRoom filters immediately and expands both project and room.
    setFocused({ project: "Foo", room: "room-1", nonce: 10 });
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-1"]);
    expect(visibleIds()).toEqual([1]);

    // Post-load empty room renders .qb-empty + Clear filters; bumped nonce re-focuses same room.
    setFocused({ project: "Foo", room: "room-none", nonce: 11 });
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-none"]);
    expect(byTestId("empty")).not.toBeNull();
    byTestId("empty")!.querySelector("button")!.click();
    expect(visibleIds()).toEqual([2, 1]);

    setFocused({ project: "Foo", room: "room-none", nonce: 12 });
    expect(pills()).toEqual(["State: Open", "Project: Foo", "Room: room-none"]);
    expect(byTestId("empty")).not.toBeNull();
  });

  it(
    "renders >_ Terminal under Open and Closed with project/room/roomKey and omits null room",
    async () => {
    const onOpenRoomTerminal = vi.fn();
    const rows = [
      question(1, {
        project: "Alpha Project",
        projectKey: "key-alpha-internal",
        room: "room-1-ui",
        roomKey: "rk-open-1",
        state: "open",
        turn: "user",
      }),
      question(2, {
        project: "Beta Project",
        projectKey: "key-beta-internal",
        room: "room-2-closed",
        roomKey: "rk-closed-2",
        state: "closed-by-user",
        turn: null,
      }),
      question(3, {
        project: "Alpha Project",
        projectKey: "key-alpha-internal",
        room: null,
        roomKey: undefined,
        state: "open",
        turn: "user",
      }),
    ];
    mountApp(() => ({ embedded: true, onOpenRoomTerminal }), rows);
    await flush();

    // Open state: room-1-ui gets >_ Terminal and compact "Hide room"; null room gets ZERO buttons.
    const openTerminalButtons = [
      ...root!.querySelectorAll<HTMLButtonElement>(".qb-room-terminal"),
    ];
    expect(openTerminalButtons).toHaveLength(1);
    expect(openTerminalButtons[0].textContent).toBe(">_ Terminal");
    expect(openTerminalButtons[0].closest(".qb-room-actions")).not.toBeNull();
    const hideBtn = root!.querySelector<HTMLButtonElement>(".qb-room-hide")!;
    expect(hideBtn.textContent).toBe("Hide room");
    expect(hideBtn.closest(".qb-room-actions")).toBe(
      openTerminalButtons[0].closest(".qb-room-actions"),
    );

    openTerminalButtons[0].click();
    expect(onOpenRoomTerminal).toHaveBeenLastCalledWith({
      project: "Alpha Project",
      room: "room-1-ui",
      roomKey: "rk-open-1",
    });

    // Closed state: actionKey is undefined, yet >_ Terminal still passes roomKey via firstQ.
    byTestId<HTMLButtonElement>("filtersToggle")!.click();
    choose("state", "closed");
    const closedTerminalButtons = [
      ...root!.querySelectorAll<HTMLButtonElement>(".qb-room-terminal"),
    ];
    expect(closedTerminalButtons).toHaveLength(1);
    closedTerminalButtons[0].click();
    expect(onOpenRoomTerminal).toHaveBeenLastCalledWith({
      project: "Beta Project",
      room: "room-2-closed",
      roomKey: "rk-closed-2",
    });

    // Non-vacuous check: null room never renders a >_ Terminal button even under All.
    choose("state", "all");
    expect(root!.querySelectorAll(".qb-room-terminal")).toHaveLength(2);
  });
});
