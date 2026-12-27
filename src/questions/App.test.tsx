// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";

type Deferred<T> = { resolve: (v: T) => void; reject: (e: unknown) => void };
type ListResult = { questions: QuestionView[] };

const h = vi.hoisted(() => ({
  settings: { get: vi.fn(), update: vi.fn() },
  lists: [] as { resolve: (v: unknown) => void; reject: (e: unknown) => void }[],
  changed: [] as ((s: { openCount: number }) => void)[],
  conn: [] as ((s: { state: string; generation: number }) => void)[],
  api: {} as Record<string, ReturnType<typeof vi.fn>>,
}));

vi.mock("../shared/question-board", () => ({ QuestionBoardAPI: h.api }));
vi.mock("../shared/ipc", () => ({
  SettingsAPI: h.settings,
  transport: { listen: vi.fn(async () => () => undefined) },
  onTransportConnectionState: (cb: (s: { state: string; generation: number }) => void) => {
    h.conn.push(cb);
    return Promise.resolve(() => undefined);
  },
}));

import QuestionsApp from "./App";

function question(id: number, over: Partial<QuestionView> = {}): QuestionView {
  return {
    id,
    ownerFqn: "p:room-1/agent",
    project: "p",
    room: "room-1",
    agent: "agent",
    question: `Question ${id}?`,
    level1: `Level one ${id}`,
    level2: `Level two ${id}`,
    options: ["Yes", "No"],
    multiple: false,
    blocking: false,
    state: "open",
    turn: "user",
    createdAt: "2026-12-08T10:00:00Z",
    closedAt: null,
    messages: [],
    ...over,
  };
}

const flush = () => new Promise((r) => setTimeout(r, 0));
const lastList = (): Deferred<ListResult> => h.lists[h.lists.length - 1] as Deferred<ListResult>;
const listCalls = () => h.api.list.mock.calls.length;
const card = (id: number) => document.querySelector(`[data-question-id="${id}"]`) as HTMLElement;
const ids = () =>
  [...document.querySelectorAll("[data-question-id]")].map((e) =>
    Number(e.getAttribute("data-question-id")),
  );
const focusToggle = () => root.querySelector<HTMLInputElement>(".qb-group input")!;
const headings = () => [...root.querySelectorAll<HTMLButtonElement>(".qb-project")];
const counts = () =>
  headings().map((button) => button.lastElementChild?.textContent);
const filter = (name: string, value: string) => {
  const control = root.querySelector<HTMLSelectElement>('select[aria-label="' + name + '"]')!;
  control.value = value;
  control.dispatchEvent(new Event("change"));
};
const head = (id: number) => card(id).querySelector(".qb-head") as HTMLElement;
const textarea = (id: number) => card(id).querySelector("textarea") as HTMLTextAreaElement;
const sendButton = (id: number) => card(id).querySelector(".qb-send") as HTMLButtonElement;
const actionLabel = (id: number, text: string) =>
  [...card(id).querySelectorAll<HTMLLabelElement>(".qb-action-label")].find((label) =>
    label.textContent?.includes(text),
  )!;
const buttonText = (id: number, text: string) => actionLabel(id, text).control as HTMLButtonElement;
const type = (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
};

const pressEnter = (el: HTMLTextAreaElement, init: KeyboardEventInit = {}) =>
  el.dispatchEvent(new KeyboardEvent("keydown", {
    key: "Enter",
    bubbles: true,
    cancelable: true,
    ...init,
  }));

const mousePointer = (el: Element, name: "pointerdown" | "pointermove", x: number) => {
  // jsdom 25 exposes MouseEvent, so add the pointer fields the page reads.
  const event = new MouseEvent(name, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    buttons: 1,
  });
  el.dispatchEvent(Object.assign(event, { pointerId: 1, pointerType: "mouse", isPrimary: true }));
};

const mouseClick = (el: Element, x: number, detail = 1) =>
  el.dispatchEvent(new MouseEvent("click", {
    bubbles: true,
    cancelable: true,
    clientX: x,
    detail,
  }));

const selectContents = (el: Element) => {
  const range = document.createRange();
  range.selectNodeContents(el);
  const selection = document.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  return selection;
};

async function emitChange(questions: QuestionView[]) {
  h.changed[0]({ openCount: 0 });
  lastList().resolve({ questions });
  await flush();
}

let root: HTMLDivElement;
let dispose: (() => void) | undefined;

const filtersKey = "agentscommander.questions.filters.v1";
const stored = () => JSON.parse(localStorage.getItem(filtersKey)!);
const searchBox = () => root.querySelector<HTMLInputElement>('input[type="search"]')!;
const controls = () => {
  const [project, room, state] = [...root.querySelectorAll("select")].map((el) => el.value);
  return { text: searchBox().value, project, room, state, focus: focusToggle().checked };
};

async function startBoard() {
  root = document.createElement("div");
  root.id = "root";
  document.body.appendChild(root);
  dispose = render(() => <QuestionsApp />, root);
  await flush();
}

async function mount(questions: QuestionView[]) {
  await startBoard();
  lastList().resolve({ questions });
  await flush();
}

beforeEach(() => {
  localStorage.removeItem(filtersKey);
  h.api.onArchive = vi.fn(async () => () => undefined);
  h.settings.get.mockReset().mockResolvedValue({ mainZoom: 1 });
  h.settings.update.mockReset().mockResolvedValue(undefined);
  h.lists.length = 0;
  h.changed.length = 0;
  h.conn.length = 0;
  h.api.list = vi.fn(() => new Promise((resolve, reject) => h.lists.push({ resolve, reject })));
  h.api.answer = vi.fn(async () => ({ ok: true }));
  h.api.close = vi.fn(async () => ({ ok: true }));
  h.api.reopen = vi.fn(async () => ({ ok: true }));
  h.api.onChanged = vi.fn((cb: (s: { openCount: number }) => void) => {
    h.changed.push(cb);
    return Promise.resolve(() => undefined);
  });
  Element.prototype.scrollIntoView = vi.fn();
  window.scrollBy = vi.fn() as typeof window.scrollBy;
});

function unmount() {
  dispose?.();
  dispose = undefined;
  document.getSelection()?.removeAllRanges();
  delete document.documentElement.dataset.window;
  root.remove();
}

afterEach(() => {
  unmount();
  vi.useRealTimers();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("QuestionsApp", () => {
  const saved = { text: "Question", project: "p", room: "room-1", state: "all", focus: true };

  it("restores five controls after options arrive and stores only explicit edits", async () => {
    const rows = [
      question(1, { blocking: true }), question(2), question(3, { project: "other" }),
      question(4, { room: "two" }), question(5, { state: "closed-by-user", turn: null }),
      question(6, { question: "unrelated" }),
    ];
    await mount(rows);
    expect(localStorage.getItem(filtersKey)).toBeNull();
    type(searchBox(), saved.text);
    filter("Project", saved.project);
    filter("Room", saved.room);
    filter("State", saved.state);
    focusToggle().click();
    expect(stored()).toEqual(saved);
    head(1).click();
    type(textarea(1), "private draft");
    unmount();
    expect(stored()).toEqual(saved);

    await startBoard();
    expect(focusToggle().checked).toBe(true);
    expect(searchBox().value).toBe(saved.text);
    const elsewhere = JSON.stringify({ text: "another tab" });
    localStorage.setItem(filtersKey, elsewhere);
    lastList().resolve({ questions: rows });
    await flush();
    expect(controls()).toEqual(saved);
    expect(ids()).toEqual([1, 2, 5]);
    expect(card(1).hidden).toBe(false);
    expect(card(1).querySelector("textarea")).toBeNull();
    h.api.onArchive.mock.calls[1][0]();
    lastList().resolve({ questions: rows });
    await flush();
    unmount();
    expect(localStorage.getItem(filtersKey)).toBe(elsewhere);
  });

  it("preserves selectors on failure and uses edits made during a retry", async () => {
    localStorage.setItem(filtersKey, JSON.stringify(saved));
    await startBoard();
    lastList().reject(new Error("offline"));
    await flush();
    expect(stored()).toEqual(saved);
    expect(root.textContent).toContain("offline");
    h.api.onArchive.mock.calls[0][0]();
    type(searchBox(), "Question 2");
    focusToggle().click();
    const edited = { ...saved, text: "Question 2", focus: false };
    expect(stored()).toEqual(edited);
    lastList().resolve({ questions: [question(1), question(2)] });
    await flush();
    expect(controls()).toEqual(edited);
    expect(ids()).toEqual([2]);
    expect(card(2).hidden).toBe(false);
    await emitChange([question(2, { room: "two" })]);
    expect(controls()).toEqual({ ...edited, room: "" });
    expect(stored()).toEqual(controls());
  });

  it("limits room choices and repairs incompatible selections on project change", async () => {
    await mount([question(1), question(2, { project: "other", room: "two" })]);
    filter("Room", "room-1");
    filter("Project", "other");
    const room = root.querySelector<HTMLSelectElement>('[aria-label="Room"]')!;
    const options = () => [...room.options].map((option) => option.value);
    expect(options()).toEqual(["", "two"]);
    expect(room.value).toBe("");
    expect(stored()).toEqual(controls());
    expect(ids()).toEqual([2]);
    filter("Room", "two");
    filter("Project", "");
    expect(options()).toEqual(["", "room-1", "two"]);
    expect(room.value).toBe("two");
  });

  it.each(["access", "quota"])("continues in memory after a storage %s error", async (failure) => {
    const deny = () => { throw new Error(failure); };
    if (failure === "access") vi.spyOn(window, "localStorage", "get").mockImplementation(deny);
    else vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
    await mount([question(1), question(2)]);
    type(searchBox(), "Question 1");
    focusToggle().click();
    expect(ids()).toEqual([1]);
    expect(focusToggle().checked).toBe(true);
  });

  it("renders list() in the mock's order", async () => {
    await mount([question(1, { turn: "agent" }), question(2), question(3, { blocking: true })]);
    expect(ids()).toEqual([3, 2, 1]);
    expect(card(3).textContent).toContain("Question 3?");
    expect(card(3).textContent).toContain("Blocking");
    expect(card(1).textContent).toContain("Waiting for the agent");
    expect(card(2).textContent).toContain("Waiting for you");
  });

  it("groups in first-seen order without losing the active answer on refresh", async () => {
    const base = [
      question(427, {
        project: "A",
        messages: [{ id: 999, author: "agent", text: "Context", picked: [], createdAt: "" }],
      }),
      question(91, { project: "B" }),
      question(12, { project: "A" }),
    ];
    await mount(base);
    expect(ids()).toEqual([427, 12, 91]);
    expect(headings()).toHaveLength(2);
    const toggle = focusToggle();
    expect(toggle.checked).toBe(false);
    expect(toggle.labels?.[0].textContent).toBe("Focus: one room at a time");
    for (const q of base) {
      expect(head(q.id).textContent).toContain("#" + q.id);
      expect(head(q.id).textContent).not.toContain("#999");
      expect(head(q.id).textContent).toContain(q.project);
      expect(card(q.id).querySelector(".qb-body")).toBeNull();
    }
    head(427).click();
    buttonText(427, "More detail").click();
    const answer = textarea(427);
    const radio = card(427).querySelector<HTMLInputElement>("input[type=radio]")!;
    radio.click();
    type(answer, "draft\nanswer");
    toggle.focus();
    toggle.click();
    expect(document.activeElement).toBe(toggle);
    expect(card(91).hidden).toBe(true);
    toggle.click();
    root.querySelectorAll<HTMLButtonElement>(".qb-room")[1].click();
    expect(counts()).toEqual([": A (2)", ": B (1)"]);
    expect(ids()).toEqual([427, 12, 91]);
    const [a, b] = headings();
    expect(a.getAttribute("aria-expanded")).toBe("true");
    expect(b.getAttribute("aria-expanded")).toBe("true");
    a.focus();
    a.click();
    expect(a.getAttribute("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(a);
    expect(card(427).hidden).toBe(true);
    expect(card(12).hidden).toBe(true);
    expect(card(91).hidden).toBe(false);
    b.click();
    a.click();
    expect(card(427).hidden).toBe(false);
    expect(card(91).hidden).toBe(true);
    b.click();
    const roomA = root.querySelector<HTMLButtonElement>(".qb-room")!;
    roomA.click();
    roomA.click();
    answer.focus();
    answer.setSelectionRange(2, 8, "backward");
    const checkAnswer = () => {
      expect(textarea(427)).toBe(answer);
      expect(document.activeElement).toBe(answer);
      expect([answer.selectionStart, answer.selectionEnd]).toEqual([2, 8]);
      expect(answer.selectionDirection).toBe("backward");
      expect(answer.value).toBe("draft\nanswer");
      expect(radio.checked).toBe(true);
      expect(card(427).textContent).toContain("Context");
      expect(card(427).textContent).toContain("Level two 427");
    };
    await emitChange([...base, question(500, { project: "B" })]);
    expect(counts()).toEqual([": B (2)", ": A (2)"]);
    expect(ids()).toEqual([500, 91, 427, 12]);
    checkAnswer();
    toggle.click();
    expect(headings()).toHaveLength(2);
    expect(ids()).toEqual([500, 91, 427, 12]);
    checkAnswer();
    toggle.click();
    expect(ids()).toEqual([500, 91, 427, 12]);
    checkAnswer();
  });

  it("combines all filters and clears them independently of grouping and drafts", async () => {
    await mount([
      question(4, { project: "A", room: "two" }),
      question(3, { project: "A", state: "closed-by-user", turn: null }),
      question(2, { project: "A" }),
      question(1, { project: "B" }),
    ]);
    head(2).click();
    type(textarea(2), "remember");
    focusToggle().click();
    filter("Project", "A");
    filter("Room", "room-1");
    filter("State", "all");
    expect(counts()).toEqual([": A (2)"]);
    const search = root.querySelector<HTMLInputElement>('input[type="search"]')!;
    search.focus();
    type(search, "Question 3");
    expect(counts()).toEqual([": A (1)"]);
    expect(ids()).toEqual([3]);
    expect(document.activeElement).toBe(search);
    type(search, "unknown");
    expect(ids()).toEqual([]);
    expect(headings()).toHaveLength(0);
    expect(root.textContent).toContain("No questions match these filters.");
    const clear = root.querySelector<HTMLButtonElement>(".qb-empty button")!;
    expect(clear.textContent).toBe("Clear filters");
    clear.click();
    expect(search.value).toBe("");
    expect([...root.querySelectorAll("select")].map((el) => el.value)).toEqual(["", "", "open"]);
    expect(focusToggle().checked).toBe(true);
    expect(counts()).toEqual([": A (2)", ": B (1)"]);
    expect(ids()).toEqual([4, 2, 1]);
    expect(textarea(2).value).toBe("remember");
  });

  it("header click toggles the card", async () => {
    await mount([question(1)]);
    head(1).click();
    expect(card(1).querySelector(".qb-body")).not.toBeNull();
    head(1).click();
    expect(card(1).querySelector(".qb-body")).toBeNull();
  });

  it("keeps the full explanation fixed and toggles detail per open or closed card", async () => {
    const level1 = "One\nTwo\nThree\nFour\nFive\nSix <em>plain</em>";
    await mount([
      question(1, { level1 }),
      question(2, { level1, state: "closed-by-agent", turn: null }),
    ]);
    filter("State", "all");
    for (const id of [1, 2]) {
      head(id).click();
      const first = card(id).querySelector(".qb-body")!.firstElementChild!;
      expect(first.firstElementChild?.textContent).toBe("Explanation (5 lines)");
      expect(first.querySelector("button")).toBeNull();
      const text = first.querySelector(".qb-level-text")!;
      expect(text.textContent).toBe(level1);
      expect(text.childElementCount).toBe(0);
      expect(selectContents(text).toString()).toBe(level1);
      expect(card(id).textContent).not.toContain("Level two");
    }
    expect(textarea(2)).toBeNull();
    buttonText(2, "More detail (10 more lines)").click();
    expect(card(1).textContent).not.toContain("Level two");
    buttonText(1, "More detail").click();
    expect(card(1).textContent).toContain("Level two 1");
    buttonText(1, "More detail").click();
    expect(card(1).textContent).not.toContain("Level two");
    expect(card(1).textContent).toContain(level1);
    expect(card(2).textContent).toContain("Level two 2");
  });

  it("a chosen radio is unchosen by clicking it again", async () => {
    await mount([question(1)]);
    head(1).click();
    const radio = card(1).querySelector("input[type=radio]") as HTMLInputElement;
    radio.click();
    expect(radio.checked).toBe(true);
    expect(sendButton(1).disabled).toBe(false);
    radio.click();
    expect(radio.checked).toBe(false);
    expect(sendButton(1).disabled).toBe(true);
  });

  it("menu close and reopen call the API", async () => {
    await mount([question(1), question(2, { state: "closed-by-user", turn: null })]);
    actionLabel(1, "⋯").click();
    expect(card(1).querySelector(".qb-body")).toBeNull();
    buttonText(1, "Mark as closed (closed-by-user)").click();
    await flush();
    expect(h.api.close).toHaveBeenCalledWith(1);
    expect(card(1).querySelector(".qb-menu")).toBeNull();
    const state = document.querySelector('select[aria-label="State"]') as HTMLSelectElement;
    state.value = "all";
    state.dispatchEvent(new Event("change"));
    buttonText(2, "⋯").click();
    expect(card(2).querySelector(".qb-menu")).not.toBeNull();
    document.body.click();
    expect(card(2).querySelector(".qb-menu")).toBeNull();
    buttonText(2, "⋯").click();
    buttonText(2, "Reopen question").click();
    await flush();
    expect(h.api.reopen).toHaveBeenCalledWith(2);
  });

  it("(a) Send success changes the card at once and opens the next waiting one", async () => {
    await mount([question(3), question(2), question(1, { turn: "agent" })]);
    head(3).click();
    (card(3).querySelector("input[type=radio]") as HTMLInputElement).click();
    type(textarea(3), "  because  ");
    sendButton(3).focus();
    sendButton(3).click();
    await flush();
    expect(listCalls()).toBe(1);
    expect(h.api.answer).toHaveBeenCalledWith(3, ["Yes"], "because");
    expect(card(3).textContent).toContain("Waiting for the agent");
    expect(card(3).querySelector(".qb-body")).toBeNull();
    expect(card(2).querySelector("textarea")).not.toBeNull();
    expect(document.activeElement).toBe(textarea(2));
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({ block: "nearest" });
  });

  it("Enter sends once and follows current filters and order into a folded project", async () => {
    const source = question(3, { project: "A" });
    const target = question(2, { project: "B" });
    await mount([source, target]);
    head(2).click();
    type(textarea(2), "keep");
    head(3).click();
    card(3).querySelector<HTMLInputElement>("input[type=radio]")!.click();
    type(textarea(3), "  because");
    textarea(3).focus();
    expect(pressEnter(textarea(3), { shiftKey: true })).toBe(true);
    expect(h.api.answer).not.toHaveBeenCalled();
    type(textarea(3), "  because\nsecond line  ");
    let resolve!: () => void;
    h.api.answer.mockImplementationOnce(() => new Promise<void>((done) => { resolve = done; }));
    expect(pressEnter(textarea(3))).toBe(false);
    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(3, ["Yes"], "because\nsecond line");
    await emitChange([question(4, { project: "C", room: "other" }), source, target]);
    filter("Room", "room-1");
    headings()[1].click();
    expect(card(2).hidden).toBe(true);
    resolve();
    await flush();

    expect(card(3).textContent).toContain("Waiting for the agent");
    expect(card(3).querySelector(".qb-body")).toBeNull();
    expect(card(2).hidden).toBe(false);
    expect(headings()[0].getAttribute("aria-expanded")).toBe("true");
    expect(textarea(2).value).toBe("keep");
    expect(document.activeElement).toBe(textarea(2));
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledExactlyOnceWith({ block: "nearest" });
    head(3).click();
    expect(textarea(3).value).toBe("");
    expect(sendButton(3).disabled).toBe(true);
  });

  it("leaves empty, modified and composing Enter native and accepts just picks", async () => {
    await mount([question(1)]);
    head(1).click();
    const answer = textarea(1);
    expect(pressEnter(answer)).toBe(true);
    type(answer, "  \n  ");
    expect(pressEnter(answer)).toBe(true);
    type(answer, "draft");
    for (const modifier of ["shiftKey", "ctrlKey", "altKey", "metaKey", "isComposing"]) {
      expect(pressEnter(answer, { [modifier]: true })).toBe(true);
    }
    expect(h.api.answer).not.toHaveBeenCalled();
    type(answer, "");
    card(1).querySelector<HTMLInputElement>("input[type=radio]")!.click();
    expect(pressEnter(answer)).toBe(false);
    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(1, ["Yes"], "");
    await flush();
  });

  it("shares a pending send across controls and retries only on a fresh press", async () => {
    await mount([question(1)]);
    head(1).click();
    const answer = textarea(1);
    const radio = card(1).querySelector<HTMLInputElement>("input[type=radio]")!;
    radio.click();
    type(answer, "  retry me  ");
    let reject!: Deferred<never>["reject"];
    h.api.answer.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));

    expect(pressEnter(answer)).toBe(false);
    expect(pressEnter(answer)).toBe(false);
    sendButton(1).click();
    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(1, ["Yes"], "retry me");

    reject(new Error("Try again"));
    await flush();
    expect(card(1).querySelector('[role="alert"]')?.textContent).toBe("Try again");
    expect(textarea(1)).toBe(answer);
    expect(answer.value).toBe("  retry me  ");
    expect(radio.checked).toBe(true);
    expect(pressEnter(answer, { repeat: true })).toBe(false);
    expect(h.api.answer).toHaveBeenCalledTimes(1);
    expect(pressEnter(answer)).toBe(false);
    expect(h.api.answer).toHaveBeenCalledTimes(2);
    expect(h.api.answer).toHaveBeenLastCalledWith(1, ["Yes"], "retry me");
    await flush();
  });

  it("preserves selected titles and option labels while ordinary clicks still work", async () => {
    await mount([question(1), question(2, { multiple: true })]);
    const title = card(1).querySelector(".qb-title")!;
    mousePointer(title, "pointerdown", 10);
    mousePointer(title, "pointermove", 12);
    const selection = selectContents(title);
    expect(mouseClick(title, 12)).toBe(false);
    expect(selection.toString()).toBe("Question 1?");
    expect(card(1).querySelector(".qb-body")).toBeNull();
    mousePointer(title, "pointerdown", 10);
    expect(mouseClick(title, 10)).toBe(true);
    expect(card(1).querySelector(".qb-body")).not.toBeNull();
    head(2).click();

    for (const [id, kind] of [[1, "radio"], [2, "checkbox"]] as const) {
      const input = card(id).querySelector<HTMLInputElement>(`input[type=${kind}]`)!;
      const label = input.closest("label")!;
      const text = label.querySelector("span")!;
      mousePointer(text, "pointerdown", 10);
      mousePointer(text, "pointermove", 12);
      selectContents(text);
      expect(mouseClick(text, 12)).toBe(false);
      expect(selection.toString()).toBe("Yes");
      expect(input.checked).toBe(false);
      mousePointer(text, "pointerdown", 10);
      expect(mouseClick(text, 10)).toBe(true);
      expect(input.checked).toBe(true);
    }
  });

  it("keeps action labels selectable and forwards stationary or keyboard clicks once", async () => {
    await mount([question(1)]);
    head(1).click();
    const detail = actionLabel(1, "More detail (10 more lines)");
    const send = actionLabel(1, "Send");
    for (const label of [detail, send]) {
      expect(label.control).toBeInstanceOf(HTMLButtonElement);
      expect(label.previousElementSibling).toBe(label.control);
      expect(label.control?.getAttribute("aria-labelledby")).toBe(label.id);
      expect(getComputedStyle(label).display).not.toBe("none");
      expect(label.tabIndex).toBe(-1);
    }
    expect(sendButton(1).disabled).toBe(true);
    mousePointer(send, "pointerdown", 10);
    const selection = selectContents(send);
    expect(mouseClick(send, 12)).toBe(false);
    expect(selection.toString()).toBe("Send");
    mousePointer(send, "pointerdown", 10);
    expect(mouseClick(send, 10)).toBe(true);
    sendButton(1).click();
    expect(h.api.answer).not.toHaveBeenCalled();

    selection.removeAllRanges();
    mousePointer(detail, "pointerdown", 10);
    mousePointer(detail, "pointermove", 14);
    expect(mouseClick(detail, 10)).toBe(false);
    expect(card(1).textContent).not.toContain("Level two");
    mousePointer(detail, "pointerdown", 10);
    selectContents(detail);
    expect(mouseClick(detail, 12)).toBe(false);
    expect(selection.toString()).toContain("More detail (10 more lines)");
    expect(card(1).textContent).not.toContain("Level two");
    mousePointer(detail, "pointerdown", 10);
    expect(mouseClick(detail, 10)).toBe(true);
    expect(card(1).textContent).toContain("Level two 1");
    const detailButton = buttonText(1, "More detail (10 more lines)");
    detailButton.focus();
    expect(document.activeElement).toBe(detailButton);
    mousePointer(detail, "pointerdown", 10);
    mousePointer(detail, "pointermove", 14);
    expect(mouseClick(detailButton, 14, 0)).toBe(true);
    expect(card(1).textContent).not.toContain("Level two");

    type(textarea(1), "draft");
    expect(sendButton(1).disabled).toBe(false);
    selection.removeAllRanges();
    mousePointer(send, "pointerdown", 10);
    expect(mouseClick(send, 14)).toBe(false);
    mousePointer(send, "pointerdown", 10);
    selectContents(send);
    expect(mouseClick(send, 12)).toBe(false);
    expect(selection.toString()).toBe("Send");
    expect(h.api.answer).not.toHaveBeenCalled();
    mousePointer(send, "pointerdown", 10);
    expect(mouseClick(send, 10)).toBe(true);
    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(1, [], "draft");
    await flush();
  });

  it("keeps menus open when selecting native answer and search text", async () => {
    await mount([question(1)]);
    head(1).click();
    const answer = textarea(1);
    const search = root.querySelector<HTMLInputElement>('input[type="search"]')!;
    type(answer, "draft answer");
    type(search, "Question");

    for (const control of [answer, search]) {
      buttonText(1, "⋯").click();
      expect(card(1).querySelector(".qb-menu")).not.toBeNull();
      control.focus();
      document.getSelection()?.removeAllRanges();
      mousePointer(control, "pointerdown", 10);
      mousePointer(control, "pointermove", 12);
      control.setSelectionRange(0, 5);
      expect(document.getSelection()?.isCollapsed).toBe(true);
      expect(mouseClick(control, 12)).toBe(false);
      expect([control.selectionStart, control.selectionEnd]).toEqual([0, 5]);
      expect(card(1).querySelector(".qb-menu")).not.toBeNull();
      mousePointer(control, "pointerdown", 10);
      expect(mouseClick(control, 10)).toBe(true);
      expect(card(1).querySelector(".qb-menu")).toBeNull();
    }
  });

  it("scopes selection to Questions and places the shortcut help below the answer", async () => {
    await mount([question(1)]);
    head(1).click();
    const moduleUrl = import.meta.url;
    const css = readFileSync(new URL("./styles/questions.css", moduleUrl), "utf8");
    const rules = [...css.matchAll(/([^{}]+)\{([^{}]+)\}/g)]
      .filter(([, , declarations]) => declarations.includes("user-select"));
    expect(rules).toHaveLength(1);
    const [, selector, declarations] = rules[0];
    const page = 'html[data-window="questions"] .qb-page';
    expect(selector.split(",").map((part) => part.trim())).toEqual([
      page,
      page + " .qb-options label",
      page + " .qb-action-label",
    ]);
    expect(declarations).toMatch(/-webkit-user-select:\s*text;/);
    expect(declarations).toMatch(/\suser-select:\s*text;/);
    expect(root.querySelectorAll(selector).length).toBeGreaterThan(1);
    document.documentElement.dataset.window = "sidebar";
    expect(root.querySelector(selector)).toBeNull();

    const hint = "Write an answer or a counter-question...";
    expect(textarea(1).placeholder).toBe(hint);
    expect(textarea(1).value).toBe("");
    expect(root.textContent).not.toContain(hint);
    const help = textarea(1).nextElementSibling!;
    expect(help.textContent).toBe("Enter to send · Shift+Enter for new line");
    expect(textarea(1).getAttribute("aria-describedby")).toBe(help.id);
  });

  it("(a) failed Send keeps the draft and shows the error; pending Send changes nothing",
    async () => {
      await mount([question(2), question(1)]);
      head(2).click();
      type(textarea(2), "draft");
      h.api.answer.mockRejectedValueOnce("nope");
      const send = sendButton(2);
      send.focus();
      send.click();
      await flush();
      expect(textarea(2).value).toBe("draft");
      expect(card(2).textContent).toContain("nope");
      expect(card(2).textContent).toContain("Waiting for you");
      expect(document.activeElement).toBe(send);
      expect(card(1).querySelector(".qb-body")).toBeNull();
      expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled();
      h.api.answer.mockImplementationOnce(() => new Promise(() => undefined));
      send.click();
      await flush();
      expect(textarea(2).value).toBe("draft");
      expect(card(2).textContent).toContain("Waiting for you");
      expect(document.activeElement).toBe(send);
      expect(card(1).querySelector(".qb-body")).toBeNull();
      expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled();
    });

  it("keeps focus on search when no other question is waiting for the user", async () => {
    await mount([question(2), question(1, { turn: "agent" })]);
    head(1).click();
    head(2).click();
    expect(textarea(1)).not.toBeNull();
    const answer = textarea(2);
    const search = root.querySelector<HTMLInputElement>('input[type="search"]')!;
    let resolve!: Deferred<{ ok: boolean }>["resolve"];
    h.api.answer.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));

    answer.focus();
    type(answer, "draft");
    expect(pressEnter(answer)).toBe(false);
    search.focus();
    resolve({ ok: true });
    await flush();

    expect(card(2).querySelector(".qb-body")).toBeNull();
    expect(document.activeElement).toBe(search);
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled();
  });

  it("(b) live updates keep focus, draft and card nodes", async () => {
    const base = [question(3), question(2), question(1)];
    await mount(base);
    head(2).click();
    const ta = textarea(2);
    ta.focus();
    type(ta, "my draft");
    const nodes = [card(3), card(2), card(1)];
    const msg = { id: 1, author: "agent" as const, text: "More info", picked: [], createdAt: "" };
    const withMsg = [question(3), question(2, { messages: [msg] }), question(1)];
    const withNew = [...withMsg, question(9, { blocking: true })];
    const withClosed = [
      question(3, { state: "closed-by-agent", turn: null }),
      ...withNew.slice(1),
    ];
    for (const next of [withMsg, withNew, withClosed]) {
      await emitChange(next);
      expect(document.activeElement).toBe(ta);
      expect(ta.value).toBe("my draft");
      expect([card(3), card(2), card(1)]).toEqual(nodes);
      nodes.forEach((n, i) => expect([card(3), card(2), card(1)][i]).toBe(n));
    }
    expect(card(2).textContent).toContain("More info");
  });

  it("(c) a refresh keeps shown ids in place and inserts new ones", async () => {
    await mount([question(3), question(2), question(1, { turn: "agent" })]);
    expect(ids()).toEqual([3, 2, 1]);
    await emitChange([
      question(3, { turn: "agent" }),
      question(2),
      question(1, { turn: "agent" }),
      question(4, { blocking: true }),
    ]);
    expect(ids()).toEqual([4, 3, 2, 1]);
  });

  it("(d) a question closed by a refresh keeps form and draft; Send shows the error",
    async () => {
      await mount([question(2), question(1)]);
      head(2).click();
      type(textarea(2), "late answer");
      await emitChange([question(2, { state: "closed-by-agent", turn: null }), question(1)]);
      expect(textarea(2).value).toBe("late answer");
      h.api.answer.mockRejectedValueOnce("question 2 is closed");
      sendButton(2).click();
      await flush();
      expect(card(2).textContent).toContain("question 2 is closed");
      expect(textarea(2).value).toBe("late answer");
    });

  it("(e) coalescing: three events while list() is pending give one follow-up", async () => {
    root = document.createElement("div");
    document.body.appendChild(root);
    dispose = render(() => <QuestionsApp />, root);
    await flush();
    expect(listCalls()).toBe(1);
    h.changed[0]({ openCount: 1 });
    h.changed[0]({ openCount: 2 });
    h.changed[0]({ openCount: 3 });
    lastList().resolve({ questions: [question(1)] });
    await flush();
    lastList().resolve({ questions: [question(1)] });
    await flush();
    expect(listCalls()).toBe(2);
  });

  it("(f) a failed list() keeps the cards and shows the error until the next success",
    async () => {
      await mount([question(1)]);
      h.changed[0]({ openCount: 0 });
      lastList().reject(new Error("boom"));
      await flush();
      expect(document.body.textContent).toContain("Could not refresh: boom");
      expect(card(1)).not.toBeNull();
      await emitChange([question(1)]);
      expect(document.body.textContent).not.toContain("Could not refresh");
    });

  it("(g) a connected state triggers one list()", async () => {
    await mount([question(1)]);
    h.conn[0]({ state: "disconnected", generation: 1 });
    expect(listCalls()).toBe(1);
    h.conn[0]({ state: "connected", generation: 2 });
    expect(listCalls()).toBe(2);
  });

  it("(h) keeps the reading position when a card is inserted above", async () => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (
      this: Element,
    ) {
      const index = ids().indexOf(Number(this.getAttribute("data-question-id")));
      const top = this.hasAttribute("data-question-id") ? 100 + index * 120 : 0;
      const bottom = this.hasAttribute("data-question-id") ? top + 100 : 50;
      return { top, bottom } as DOMRect;
    });
    await mount([question(3), question(2)]);
    await emitChange([question(3), question(2), question(4, { blocking: true })]);
    expect(ids()).toEqual([4, 3, 2]);
    expect(window.scrollBy).toHaveBeenCalledWith(0, 120);
  });

  it("keeps the same link elements when the board refreshes (#6180)", async () => {
    const url = "http://a.es/";
    const row = () => question(1, { question: url, level1: url, options: [url, "No"] });
    await mount([row()]);
    head(1).click();
    const links = [...card(1).querySelectorAll("a")];
    expect(links).toHaveLength(3);
    links[1].focus();
    await emitChange([{ ...row(), blocking: true }]);
    expect(card(1).querySelector(".qb-chip-blocking")).not.toBeNull();
    const after = [...card(1).querySelectorAll("a")];
    expect(after).toHaveLength(3);
    after.forEach((link, i) => expect(link).toBe(links[i]));
    expect(document.activeElement).toBe(links[1]);
  });
});

describe("Questions zoom", () => {
  const zoomIn = () => root.querySelector<HTMLButtonElement>('[aria-label="Zoom in"]')!;
  const zoomOut = () => root.querySelector<HTMLButtonElement>('[aria-label="Zoom out"]')!;
  const reset = () => root.querySelector<HTMLButtonElement>('[title="Reset zoom to 100%"]')!;
  const checkZoom = (percent: number) => {
    expect(reset().textContent).toBe(String(percent) + "%");
    expect(root.style.zoom).toBe(String(percent / 100));
  };
  const key = (value: string, init: KeyboardEventInit) =>
    document.dispatchEvent(new KeyboardEvent("keydown", { key: value, cancelable: true, ...init }));
  const wheel = (ctrlKey: boolean, deltaY: number) =>
    document.dispatchEvent(new WheelEvent("wheel", { ctrlKey, deltaY, cancelable: true }));

  it("restores main zoom, clamps buttons, saves after 500ms and reopens", async () => {
    let saved = { mainZoom: 1.2, terminalZoom: 1.5 };
    h.settings.get.mockImplementation(async () => saved);
    h.settings.update.mockImplementation(async (next: typeof saved) => { saved = next; });
    await mount([]);
    expect(h.settings.get).toHaveBeenCalledTimes(1);
    checkZoom(120);
    vi.useFakeTimers();
    zoomOut().click();
    checkZoom(110);
    reset().click();
    checkZoom(100);
    for (let i = 0; i < 6; i++) zoomOut().click();
    checkZoom(50);
    expect(zoomOut().disabled).toBe(true);
    for (let i = 0; i < 26; i++) zoomIn().click();
    checkZoom(300);
    expect(zoomIn().disabled).toBe(true);
    reset().click();
    zoomIn().click();
    checkZoom(110);
    await vi.advanceTimersByTimeAsync(499);
    expect(h.settings.update).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(h.settings.update).toHaveBeenCalledExactlyOnceWith({
      mainZoom: 1.1, terminalZoom: 1.5,
    });
    zoomIn().click();
    await vi.advanceTimersByTimeAsync(1);
    unmount();
    await vi.advanceTimersByTimeAsync(500);
    expect(h.settings.update).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
    await mount([]);
    checkZoom(110);
  });

  it("handles Ctrl+wheel and each Ctrl or Meta shortcut exactly once", async () => {
    await mount([]);
    expect(wheel(false, -1)).toBe(true);
    checkZoom(100);
    expect(wheel(true, -1)).toBe(false);
    checkZoom(110);
    expect(wheel(true, 1)).toBe(false);
    checkZoom(100);
    for (const modifier of [{ ctrlKey: true }, { metaKey: true }]) {
      expect(key("=", modifier)).toBe(false);
      checkZoom(110);
      expect(key("+", modifier)).toBe(false);
      checkZoom(120);
      expect(key("+", { ...modifier, shiftKey: true })).toBe(false);
      checkZoom(130);
      expect(key("-", modifier)).toBe(false);
      checkZoom(120);
      expect(key("0", modifier)).toBe(false);
      checkZoom(100);
      expect(key("+", { ...modifier, altKey: true })).toBe(true);
      expect(key("+", { ...modifier, altKey: true, shiftKey: true })).toBe(true);
      expect(key("+", { ...modifier, isComposing: true, shiftKey: true })).toBe(true);
    }
    expect(key("+", { shiftKey: true })).toBe(true);
    const prevented = new KeyboardEvent("keydown", {
      key: "+", shiftKey: true, ctrlKey: true, cancelable: true,
    });
    prevented.preventDefault();
    document.dispatchEvent(prevented);
    checkZoom(100);
    await flush();
  });

  it("removes late zoom listeners and mounts again without duplicate shortcuts", async () => {
    let resolve!: Deferred<{ mainZoom: number }>["resolve"];
    h.settings.get.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
    await mount([question(1)]);
    expect(zoomIn().disabled).toBe(true);
    expect(reset().disabled).toBe(true);
    expect(zoomOut().disabled).toBe(true);
    head(1).click();
    expect(textarea(1)).not.toBeNull();
    unmount();
    resolve({ mainZoom: 1.4 });
    await flush();
    const shifted = { ctrlKey: true, shiftKey: true };
    expect(key("+", shifted)).toBe(true);
    expect(key("=", { ctrlKey: true })).toBe(true);
    expect(wheel(true, -1)).toBe(true);
    await mount([]);
    checkZoom(100);
    expect(key("+", shifted)).toBe(false);
    checkZoom(110);
    expect(wheel(true, -1)).toBe(false);
    checkZoom(120);
    await flush();
    unmount();
    expect(key("+", shifted)).toBe(true);
    expect(wheel(true, -1)).toBe(true);
  });
});
