// @vitest-environment jsdom
// Opening the board focused on a room (#6158): saved filters, Focus control and reports.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";
import QuestionsApp from "./App";
import { parsePageView } from "./view";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  reportView: vi.fn(),
  onArchive: vi.fn(async () => () => undefined),
  onChanged: vi.fn((_refresh: () => void) => Promise.resolve(() => undefined)),
}));

vi.mock("../shared/question-board", () => ({ QuestionBoardAPI: api }));
vi.mock("../shared/ipc", () => ({
  transport: { listen: vi.fn(async () => () => undefined) },
  SettingsAPI: {
    get: vi.fn(async () => ({ mainZoom: 1 })),
    update: vi.fn(async () => undefined),
  },
  onTransportConnectionState: vi.fn(async () => () => undefined),
}));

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
let root: HTMLDivElement | undefined;
let dispose: (() => void) | undefined;

async function open(url: string, questions: QuestionView[] | Promise<QuestionView[]> = ROWS) {
  window.history.replaceState(null, "", url);
  api.list.mockImplementation(async () => ({ questions: await questions }));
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
  api.list.mockResolvedValue({ questions });
  api.onChanged.mock.calls[0][0]();
  await flush();
}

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
  api.reportView.mockResolvedValue({ ok: true });
});

afterEach(() => {
  close();
  window.history.replaceState(null, "", "/");
  delete document.documentElement.dataset.window;
  vi.clearAllMocks();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("parsePageView", () => {
  it("focuses only when both names come, decoded", () => {
    const view = { project: "Diseño & Añil", room: "room-1-x=y #ó+%26" };
    expect(parsePageView(`?${new URLSearchParams(view)}`)).toEqual({ focused: view, inApp: false });
    for (const query of ["", "?project=p", "?room=r", "?project=p&room=", "?project=&room=r"]) {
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
    expect(api.reportView.mock.calls).toEqual([["p", ""]]);
    close();
    api.reportView.mockClear();
    await open(IN_APP, []);
    expect(byTestId("empty")).not.toBeNull();
    expect(api.reportView.mock.calls).toEqual([["", ""]]);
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
    api.onChanged.mockClear();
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
    expect(api.reportView).not.toHaveBeenCalled();
    finish(ROWS);
    await flush();
    expect(api.reportView.mock.calls).toEqual([["p", "room-2"]]);
    typeText("Question");
    choose("state", "all");
    await refresh(ROWS);
    expect(api.reportView).toHaveBeenCalledTimes(1);
    choose("room", "room-1");
    choose("project", "other");
    choose("project", "");
    expect(api.reportView.mock.calls.slice(1)).toEqual([
      ["p", "room-1"], ["other", ""], ["", ""],
    ]);
  });

  it("reports the filters that a refresh repairs", async () => {
    await open(IN_APP);
    await refresh([ROWS[0], ROWS[2]]);
    expect(controls()).toMatchObject({ project: "p", room: "" });
    expect(api.reportView.mock.calls).toEqual([["p", "room-2"], ["p", ""]]);
  });

  it("logs a failed report and keeps the page quiet", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const failure = new Error("offline");
    api.reportView.mockRejectedValue(failure);
    await open(IN_APP);
    expect(log.mock.calls.some((args) => args.includes(failure))).toBe(true);
    expect(root!.querySelector('[role="alert"]')).toBeNull();
    expect(shown()).toEqual([2]);
  });

  it.each([FOCUSED, "/?window=questions"])("reports nothing from %s", async (url) => {
    await open(url);
    choose("room", "room-1");
    choose("room", "");
    await refresh([ROWS[2]]);
    expect(api.reportView).not.toHaveBeenCalled();
  });
});
