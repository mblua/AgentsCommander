// @vitest-environment jsdom
// Opening the board focused on a room (#6158): saved filters, Focus control and reports.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import { __setTransportForTests } from "../shared/ipc";
import type { QuestionView } from "../shared/question-board";
import { FakeTransport } from "../shared/testing/fake-transport";
import QuestionsApp from "./App";
import { parsePageView } from "./view";

const FILTERS_KEY = "agentscommander.questions.filters.v1";
const FOCUSED = "/?window=questions&project=p&room=room-2";
const IN_APP = `${FOCUSED}&view=app`;

function question(id: number, room: string, project = "p"): QuestionView {
  return {
    id, project, room,
    ownerFqn: `${project}:${room}/agent`,
    agent: "agent",
    question: `Question ${id}?`,
    level1: "one",
    level2: "two",
    options: ["Yes", "No"],
    multiple: false,
    blocking: false,
    state: "open",
    turn: "user",
    createdAt: "2026-12-08T10:00:00Z",
    closedAt: null,
    messages: [],
  };
}

// Shown newest first: room-3 of "other", then room-2 and room-1 of "p".
const ROWS = [question(1, "room-1"), question(2, "room-2"), question(3, "room-3", "other")];

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
let fake: FakeTransport;
let restoreTransport: () => void;
let root: HTMLDivElement | undefined;
let dispose: (() => void) | undefined;

async function open(url: string, questions: QuestionView[] | Promise<QuestionView[]> = ROWS) {
  window.history.replaceState(null, "", url);
  fake.onInvoke("question_board_list", async () => ({ questions: await questions }));
  root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <QuestionsApp />, root);
  await flush();
}

function close() {
  dispose?.();
  dispose = undefined;
  root?.remove();
}

async function refresh(questions: QuestionView[]) {
  fake.resolve("question_board_list", { questions });
  fake.emitFromBackend("question_board_changed", { openCount: 0 });
  await flush();
}

const reports = () => fake.callsFor("question_board_view_changed").map(({ args }) => args);
const byTestId = <T extends HTMLElement>(id: string) =>
  root!.querySelector<T>(`[data-ac-testid="questions.${id}"]`)!;
const search = () => byTestId<HTMLInputElement>("search");
const focusBox = () => byTestId<HTMLInputElement>("focus");
const focusShown = () => focusBox().closest("label")!.style.display !== "none";
const controls = () => ({
  text: search().value,
  project: byTestId<HTMLSelectElement>("filter.project").value,
  room: byTestId<HTMLSelectElement>("filter.room").value,
  state: byTestId<HTMLSelectElement>("filter.state").value,
  focus: focusBox().checked,
});
const choose = (name: "project" | "room" | "state", value: string) => {
  const select = byTestId<HTMLSelectElement>(`filter.${name}`);
  select.value = value;
  select.dispatchEvent(new Event("change"));
};
const typeText = (value: string) => {
  search().value = value;
  search().dispatchEvent(new Event("input", { bubbles: true }));
};
/** Ids of the cards the user can see. */
const shown = () => [...root!.querySelectorAll<HTMLElement>("[data-question-id]")]
  .filter((card) => !card.closest("[hidden]"))
  .map((card) => Number(card.dataset.questionId));
const roomHeader = () => root!.querySelector<HTMLButtonElement>(".qb-room")!;
const save = (filters: Record<string, unknown>) =>
  localStorage.setItem(FILTERS_KEY, JSON.stringify(filters));

beforeEach(() => {
  localStorage.clear();
  fake = new FakeTransport();
  fake.resolve("get_settings", { mainZoom: 1 });
  fake.resolve("question_board_view_changed", { ok: true });
  restoreTransport = __setTransportForTests(fake);
});

afterEach(() => {
  close();
  restoreTransport();
  window.history.replaceState(null, "", "/");
  delete document.documentElement.dataset.window;
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("parsePageView", () => {
  it("focuses on a project, with or without a room, decoded", () => {
    const view = { project: "Diseño & Añil", room: "room-1-x=y #ó+%26" };
    expect(parsePageView(`?${new URLSearchParams(view)}`)).toEqual({ focused: view, inApp: false });
    for (const query of ["?project=p", "?project=p&room="]) {
      expect(parsePageView(query).focused, query).toEqual({ project: "p", room: "" });
    }
    for (const query of ["", "?room=r", "?project=&room=r"]) {
      expect(parsePageView(query).focused, query).toBeNull();
    }
    expect(parsePageView("?view=app").inApp).toBe(true);
    expect(parsePageView("?view=other").inApp).toBe(false);
  });
});

describe("focused opening", () => {
  // Odd spacing and an unknown key: any rewrite would change these bytes.
  const RAW = '{ "text":"Question 1",  "project":"p","room":"room-1","state":"all",' +
    '"focus":true, "x":1 }';

  it("starts on the room, works in memory and leaves the saved filters untouched", async () => {
    localStorage.setItem(FILTERS_KEY, RAW);
    const read = vi.spyOn(Storage.prototype, "getItem");
    const write = vi.spyOn(Storage.prototype, "setItem");
    await open(FOCUSED);
    expect(controls()).toEqual({
      text: "", project: "p", room: "room-2", state: "open", focus: false,
    });
    expect(shown()).toEqual([2]);
    typeText("Question");
    choose("state", "all");
    choose("room", "");
    expect(shown()).toEqual([2, 1]);
    choose("project", "other");
    expect(shown()).toEqual([3]);
    focusBox().click();
    expect(focusBox().checked).toBe(true);
    await refresh([ROWS[0]]);
    expect(controls().project).toBe("");
    close();
    expect(read.mock.calls.filter(([key]) => key === FILTERS_KEY)).toEqual([]);
    expect(write.mock.calls.filter(([key]) => key === FILTERS_KEY)).toEqual([]);
    expect(localStorage.getItem(FILTERS_KEY)).toBe(RAW);
  });

  it("starts on a whole project and leaves the saved filters untouched", async () => {
    localStorage.setItem(FILTERS_KEY, RAW);
    await open("/?window=questions&project=p&view=app");
    expect(controls()).toEqual({ text: "", project: "p", room: "", state: "open", focus: false });
    expect(shown()).toEqual([2, 1]);
    expect(reports()).toEqual([{ project: "p", room: "" }]);
    choose("room", "room-1");
    expect(shown()).toEqual([1]);
    close();
    expect(localStorage.getItem(FILTERS_KEY)).toBe(RAW);
  });

  it("does not create saved filters where there were none", async () => {
    await open(FOCUSED);
    choose("room", "");
    close();
    expect(localStorage.getItem(FILTERS_KEY)).toBeNull();
  });

  it("the next normal opening uses the saved filters", async () => {
    localStorage.setItem(FILTERS_KEY, RAW);
    await open(FOCUSED);
    choose("room", "room-1");
    choose("room", "");
    close();
    await open("/?window=questions");
    expect(controls()).toEqual({
      text: "Question 1", project: "p", room: "room-1", state: "all", focus: true,
    });
    expect(shown()).toEqual([1]);
  });

  it("falls back to every question when the room has none", async () => {
    const questions = [ROWS[0], ROWS[2]];
    await open(IN_APP, questions);
    expect(controls()).toMatchObject({ project: "p", room: "" });
    expect(shown()).toEqual([1]);
    expect(reports()).toEqual([{ project: "p", room: "" }]);
    close();
    fake.clearCalls();
    await open(IN_APP, []);
    expect(byTestId("empty")).not.toBeNull();
    expect(reports()).toEqual([{ project: "", room: "" }]);
  });
});

describe("Focus control", () => {
  it("hides but stays mounted with a room chosen, which works as with it off", async () => {
    save({ focus: true });
    await open("/?window=questions");
    const box = focusBox();
    expect(focusShown()).toBe(true);
    expect(shown()).toEqual([3]);
    choose("room", "room-1");
    expect(focusShown()).toBe(false);
    expect(focusBox()).toBe(box);
    expect(shown()).toEqual([1]);
    roomHeader().click();
    expect(shown()).toEqual([]);
    roomHeader().click();
    expect(shown()).toEqual([1]);
  });

  it("comes back on, with its saved value, when the room filter goes away", async () => {
    save({ focus: true });
    await open("/?window=questions");
    choose("room", "room-1");
    expect(JSON.parse(localStorage.getItem(FILTERS_KEY)!).focus).toBe(true);
    choose("room", "");
    expect(focusShown()).toBe(true);
    expect(controls().focus).toBe(true);
    expect(JSON.parse(localStorage.getItem(FILTERS_KEY)!).focus).toBe(true);
    expect(shown()).toHaveLength(1);
  });

  it("opens one room when a saved room is cleared by the user or by a refresh", async () => {
    save({ focus: true, room: "room-1" });
    await open("/?window=questions");
    expect(focusShown()).toBe(false);
    choose("room", "");
    expect(shown()).toEqual([3]);
    close();
    save({ focus: true, room: "room-1" });
    await open("/?window=questions");
    await refresh([ROWS[1], ROWS[2]]);
    expect(focusShown()).toBe(true);
    expect(shown()).toEqual([3]);
  });

  it("stays off when it was saved off", async () => {
    await open("/?window=questions");
    choose("room", "room-1");
    expect(focusShown()).toBe(false);
    choose("room", "");
    expect(controls().focus).toBe(false);
    expect(shown()).toEqual([3, 2, 1]);
  });
});

describe("reports to the app", () => {
  it("reports after the first load and on each project or room change", async () => {
    let finish!: (questions: QuestionView[]) => void;
    await open(IN_APP, new Promise((resolve) => { finish = resolve; }));
    expect(reports()).toEqual([]);
    finish(ROWS);
    await flush();
    expect(reports()).toEqual([{ project: "p", room: "room-2" }]);
    typeText("Question");
    choose("state", "all");
    await refresh(ROWS);
    expect(reports()).toHaveLength(1);
    choose("room", "room-1");
    choose("project", "other");
    choose("project", "");
    expect(reports().slice(1)).toEqual([
      { project: "p", room: "room-1" }, { project: "other", room: "" }, { project: "", room: "" },
    ]);
  });

  it("reports the filters that a refresh repairs", async () => {
    await open(IN_APP);
    await refresh([ROWS[0], ROWS[2]]);
    expect(controls()).toMatchObject({ project: "p", room: "" });
    expect(reports()).toEqual([{ project: "p", room: "room-2" }, { project: "p", room: "" }]);
  });

  it("logs a failed report and keeps the page quiet", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    fake.reject("question_board_view_changed", "offline");
    await open(IN_APP);
    expect(log.mock.calls.some((args) => args.includes("offline"))).toBe(true);
    expect(root!.querySelector('[role="alert"]')).toBeNull();
    expect(shown()).toEqual([2]);
  });

  it("repeats the current view when the connection is back", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    await open(IN_APP);
    fake.setConnectionState({ state: "disconnected", generation: 1 });
    fake.reject("question_board_view_changed", "offline");
    choose("room", "room-1");
    await flush();
    fake.clearCalls();
    fake.resolve("question_board_view_changed", { ok: true });
    fake.setConnectionState({ state: "connected", generation: 2 });
    await flush();
    expect(reports()).toEqual([{ project: "p", room: "room-1" }]);
    expect(root!.querySelector('[role="alert"]')).toBeNull();
  });

  it("ends on the current view when older reports arrive late", async () => {
    await open(IN_APP);
    const arrived: unknown[] = [];
    const waiting: (() => void)[] = [];
    let online = false;
    // Like the web transport: a request made offline waits, and goes out in any order.
    fake.onInvoke("question_board_view_changed", async ({ room }) => {
      if (!online) await new Promise<void>((resolve) => { waiting.push(resolve); });
      arrived.push(room);
    });
    fake.setConnectionState({ state: "disconnected", generation: 1 });
    choose("room", "room-1");
    choose("room", "");
    online = true;
    fake.setConnectionState({ state: "connected", generation: 2 });
    await flush();
    waiting.reverse().forEach((send) => send());
    await flush();
    expect(arrived).toContain("room-1");
    expect(arrived.at(-1)).toBe("");
  });

  it("does not report a reconnection before the first load or after closing", async () => {
    const reconnect = () => fake.setConnectionState({ state: "connected", generation: 2 });
    await open(IN_APP, new Promise(() => {}));
    reconnect();
    expect(reports()).toEqual([]);
    close();
    await open(IN_APP);
    close();
    await flush();
    fake.clearCalls();
    reconnect();
    expect(reports()).toEqual([]);
  });

  it.each([FOCUSED, "/?window=questions"])("reports nothing from %s", async (url) => {
    await open(url);
    choose("room", "room-1");
    choose("room", "");
    await refresh([ROWS[2]]);
    fake.setConnectionState({ state: "connected", generation: 2 });
    await flush();
    expect(reports()).toEqual([]);
  });
});
