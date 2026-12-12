// @vitest-environment jsdom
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
const buttonText = (id: number, text: string) =>
  [...card(id).querySelectorAll("button")].find((b) => b.textContent?.includes(text)) as
    HTMLButtonElement;
const type = (el: HTMLTextAreaElement, value: string) => {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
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
    buttonText(1, "⋯").click();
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
    sendButton(3).click();
    await flush();
    expect(listCalls()).toBe(1);
    expect(h.api.answer).toHaveBeenCalledWith(3, ["Yes"], "because");
    expect(card(3).textContent).toContain("Waiting for the agent");
    expect(card(3).querySelector(".qb-body")).toBeNull();
    expect(card(2).querySelector("textarea")).not.toBeNull();
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({ block: "nearest" });
  });

  it("(a) failed Send keeps the draft and shows the error; pending Send changes nothing",
    async () => {
      await mount([question(2), question(1)]);
      head(2).click();
      type(textarea(2), "draft");
      h.api.answer.mockRejectedValueOnce("nope");
      sendButton(2).click();
      await flush();
      expect(textarea(2).value).toBe("draft");
      expect(card(2).textContent).toContain("nope");
      expect(card(2).textContent).toContain("Waiting for you");
      h.api.answer.mockImplementationOnce(() => new Promise(() => undefined));
      sendButton(2).click();
      await flush();
      expect(textarea(2).value).toBe("draft");
      expect(card(2).textContent).toContain("Waiting for you");
      expect(card(1).querySelector(".qb-body")).toBeNull();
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
