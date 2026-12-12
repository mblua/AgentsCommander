// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";

type Deferred<T> = { resolve: (v: T) => void; reject: (e: unknown) => void };
type ListResult = { questions: QuestionView[] };

const h = vi.hoisted(() => ({
  lists: [] as { resolve: (v: unknown) => void; reject: (e: unknown) => void }[],
  changed: [] as ((s: { openCount: number }) => void)[],
  conn: [] as ((s: { state: string; generation: number }) => void)[],
  api: {} as Record<string, ReturnType<typeof vi.fn>>,
}));

vi.mock("../shared/question-board", () => ({ QuestionBoardAPI: h.api }));
vi.mock("../shared/ipc", () => ({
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

async function mount(questions: QuestionView[]) {
  root = document.createElement("div");
  document.body.appendChild(root);
  dispose = render(() => <QuestionsApp />, root);
  await flush();
  lastList().resolve({ questions });
  await flush();
}

beforeEach(() => {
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

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.getSelection()?.removeAllRanges();
  delete document.documentElement.dataset.window;
  root.remove();
  vi.restoreAllMocks();
});

describe("QuestionsApp", () => {
  it("renders list() in the mock's order", async () => {
    await mount([question(1, { turn: "agent" }), question(2), question(3, { blocking: true })]);
    expect(ids()).toEqual([3, 2, 1]);
    expect(card(3).textContent).toContain("Question 3?");
    expect(card(3).textContent).toContain("Blocking");
    expect(card(1).textContent).toContain("Waiting for the agent");
    expect(card(2).textContent).toContain("Waiting for you");
  });

  it("header click toggles the card", async () => {
    await mount([question(1)]);
    head(1).click();
    expect(card(1).querySelector(".qb-body")).not.toBeNull();
    head(1).click();
    expect(card(1).querySelector(".qb-body")).toBeNull();
  });

  it("levels toggle and closing level 1 closes level 2", async () => {
    await mount([question(1)]);
    head(1).click();
    buttonText(1, "Explanation (5 lines)").click();
    buttonText(1, "More detail (10 more lines)").click();
    expect(card(1).textContent).toContain("Level two 1");
    buttonText(1, "Explanation (5 lines)").click();
    expect(card(1).textContent).not.toContain("Level one 1");
    expect(card(1).textContent).not.toContain("More detail");
    buttonText(1, "Explanation (5 lines)").click();
    expect(card(1).textContent).not.toContain("Level two 1");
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

  it("Shift+Enter sends the picks and trimmed draft and opens the next card", async () => {
    await mount([question(3), question(2)]);
    head(3).click();
    card(3).querySelector<HTMLInputElement>("input[type=radio]")!.click();
    type(textarea(3), "  because  ");
    textarea(3).focus();

    expect(pressEnter(textarea(3), { shiftKey: true })).toBe(false);
    await flush();

    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(3, ["Yes"], "because");
    expect(card(3).textContent).toContain("Waiting for the agent");
    expect(card(3).querySelector(".qb-body")).toBeNull();
    expect(textarea(2)).not.toBeNull();
    expect(document.activeElement).toBe(textarea(2));
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledExactlyOnceWith({ block: "nearest" });
  });

  it("preserves native Enter and ignores ineligible or modified Shift+Enter", async () => {
    await mount([question(1)]);
    head(1).click();
    const answer = textarea(1);

    expect(pressEnter(answer, { shiftKey: true })).toBe(true);
    type(answer, "  \n  ");
    expect(pressEnter(answer, { shiftKey: true })).toBe(true);
    type(answer, "draft");
    expect(pressEnter(answer)).toBe(true);
    for (const modifier of ["ctrlKey", "altKey", "metaKey", "isComposing"]) {
      expect(pressEnter(answer, { shiftKey: true, [modifier]: true })).toBe(true);
    }
    expect(h.api.answer).not.toHaveBeenCalled();

    type(answer, "");
    card(1).querySelector<HTMLInputElement>("input[type=radio]")!.click();
    expect(pressEnter(answer, { shiftKey: true })).toBe(false);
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

    expect(pressEnter(answer, { shiftKey: true })).toBe(false);
    expect(pressEnter(answer, { shiftKey: true })).toBe(false);
    sendButton(1).click();
    expect(h.api.answer).toHaveBeenCalledExactlyOnceWith(1, ["Yes"], "retry me");

    reject(new Error("Try again"));
    await flush();
    expect(card(1).querySelector('[role="alert"]')?.textContent).toBe("Try again");
    expect(textarea(1)).toBe(answer);
    expect(answer.value).toBe("  retry me  ");
    expect(radio.checked).toBe(true);
    expect(pressEnter(answer, { shiftKey: true, repeat: true })).toBe(false);
    expect(h.api.answer).toHaveBeenCalledTimes(1);
    expect(pressEnter(answer, { shiftKey: true })).toBe(false);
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
    const explanation = actionLabel(1, "Explanation (5 lines)");
    const send = actionLabel(1, "Send");
    for (const label of [explanation, send]) {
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
    mousePointer(explanation, "pointerdown", 10);
    mousePointer(explanation, "pointermove", 14);
    expect(mouseClick(explanation, 10)).toBe(false);
    expect(card(1).querySelector(".qb-level-text")).toBeNull();
    mousePointer(explanation, "pointerdown", 10);
    selectContents(explanation);
    expect(mouseClick(explanation, 12)).toBe(false);
    expect(selection.toString()).toContain("Explanation (5 lines)");
    expect(card(1).querySelector(".qb-level-text")).toBeNull();
    mousePointer(explanation, "pointerdown", 10);
    expect(mouseClick(explanation, 10)).toBe(true);
    expect(card(1).querySelector(".qb-level-text")?.textContent).toBe("Level one 1");
    const explanationButton = buttonText(1, "Explanation (5 lines)");
    explanationButton.focus();
    expect(document.activeElement).toBe(explanationButton);
    mousePointer(explanation, "pointerdown", 10);
    mousePointer(explanation, "pointermove", 14);
    expect(mouseClick(explanationButton, 14, 0)).toBe(true);
    expect(card(1).querySelector(".qb-level-text")).toBeNull();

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

  it("scopes selection to Questions and keeps the answer hint in the placeholder", async () => {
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
    expect(pressEnter(answer, { shiftKey: true })).toBe(false);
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
});
