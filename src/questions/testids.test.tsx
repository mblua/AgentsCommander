// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";
import QuestionsApp from "./App";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  answer: vi.fn(),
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

function question(id: number, overrides: Partial<QuestionView> = {}): QuestionView {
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
    ...overrides,
  };
}

const openQuestions = () => [
  question(7),
  question(9, { multiple: true, options: ["A", "B", "C"] }),
];

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
let root: HTMLDivElement;
let dispose: () => void;

async function mount(questions = openQuestions()) {
  api.list.mockResolvedValueOnce({ questions });
  root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <QuestionsApp />, root);
  await flush();
}

async function emitChange(questions: QuestionView[]) {
  api.list.mockResolvedValueOnce({ questions });
  await refreshBoard();
}

async function refreshBoard() {
  const [refresh] = api.onChanged.mock.calls[0];
  refresh();
  await flush();
}

const filtersKey = "agentscommander.questions.filters.v1";
beforeEach(() => localStorage.removeItem(filtersKey));

afterEach(() => {
  dispose();
  root.remove();
  delete document.documentElement.dataset.window;
  vi.clearAllMocks();
  vi.restoreAllMocks();
  localStorage.clear();
});

function target(id: string) {
  const nodes = root.querySelectorAll<HTMLElement>(`[data-ac-testid="questions.${id}"]`);
  expect(nodes, id).toHaveLength(1);
  return nodes[0];
}

function input(element: HTMLElement, value: string) {
  if (!(element instanceof HTMLTextAreaElement || element instanceof HTMLInputElement)) {
    throw new Error("Expected a text control");
  }
  element.value = value;
  element.dispatchEvent(new Event("input", { bubbles: true }));
}

function cardOrder() {
  const cards = root.querySelectorAll('[data-ac-testid^="questions.card."]');
  return [...cards].flatMap((node) => {
    const match = /^questions\.card\.(\d+)$/.exec(node.getAttribute("data-ac-testid")!);
    return match ? [Number(match[1])] : [];
  });
}

describe("Questions automation targets", () => {
  it("exposes the exact set of unique targets across expansions and menu changes", async () => {
    await mount();
    const seen = new Set<string>();
    const collect = () => {
      const nodes = root.querySelectorAll("[data-ac-testid]");
      const ids = [...nodes].map((node) => node.getAttribute("data-ac-testid")!);
      expect(new Set(ids).size).toBe(ids.length);
      ids.forEach((id) => seen.add(id));
    };
    const click = (id: string) => {
      target(id).click();
      collect();
    };

    collect();
    click("card.7.header");
    click("card.9.header");
    for (const id of [7, 9]) {
      click(`card.${id}.level2`);
    }
    click("card.7.actions");
    expect(target("card.7.menu").contains(target("card.7.menu.state"))).toBe(true);
    click("card.9.actions");
    expect(target("card.9.menu").contains(target("card.9.menu.state"))).toBe(true);
    expect(root.querySelector('[data-ac-testid="questions.card.7.menu"]')).toBeNull();

    const suffixes = [
      "", ".header", ".actions", ".menu", ".menu.state", ".level1.text",
      ".level2", ".level2.text", ".option.0", ".option.1", ".answer", ".send",
    ];
    const project = JSON.stringify(["project", "name", "p"]);
    const room = JSON.stringify(["room", project, "name", "room-1"]);
    expect(seen.size).toBe(34);
    expect(seen).toEqual(new Set([
      "questions.focus",
      `questions.project.${encodeURIComponent(project)}`,
      `questions.room.${encodeURIComponent(room)}`,
      "questions.root", "questions.search", "questions.filter.project",
      "questions.filter.room", "questions.filter.state", "questions.list",
      ...[7, 9].flatMap((id) => suffixes.map((suffix) => `questions.card.${id}${suffix}`)),
      "questions.card.9.option.2",
    ]));
  });

  it("selects a radio and multiple checkboxes through their option labels", async () => {
    await mount();
    target("card.7.header").click();
    target("card.9.header").click();
    const yes = target("card.7.option.0");
    expect(yes).toBeInstanceOf(HTMLLabelElement);
    expect(yes.textContent).toBe("Yes");
    const radio = yes.querySelector<HTMLInputElement>('input[type="radio"]');
    expect(radio?.checked).toBe(false);
    expect(target("card.7.send").dataset.acState).toBe("disabled");
    yes.click();
    expect(radio?.checked).toBe(true);
    expect(target("card.7.send").hasAttribute("data-ac-state")).toBe(false);

    const labels = [target("card.9.option.0"), target("card.9.option.2")];
    for (const label of labels) {
      expect(label).toBeInstanceOf(HTMLLabelElement);
      label.click();
    }
    for (const label of labels) {
      expect(label.querySelector<HTMLInputElement>('input[type="checkbox"]')?.checked).toBe(true);
    }
  });

  it("updates Send with the draft and toggles detail below the static explanation", async () => {
    await mount();
    target("card.7.header").click();
    const send = target("card.7.send");
    expect(send).toBeInstanceOf(HTMLLabelElement);
    expect(send.dataset.acState).toBe("disabled");
    const answer = target("card.7.answer");
    expect(answer).toBeInstanceOf(HTMLTextAreaElement);
    expect(answer.getAttribute("aria-describedby")).toBe("qb-hint-7");
    expect(root.querySelector("#qb-hint-7")?.textContent).toContain("Enter to send");
    input(answer, "My answer");
    expect(send.hasAttribute("data-ac-state")).toBe(false);
    expect(target("card.7.level1.text").textContent).toBe("Level one 7");
    expect(root.querySelector('[data-ac-testid="questions.card.7.level1"]')).toBeNull();
    const detail = () => root.querySelector('[data-ac-testid="questions.card.7.level2.text"]');
    expect(detail()).toBeNull();
    const level = target("card.7.level2");
    expect(level).toBeInstanceOf(HTMLLabelElement);
    level.click();
    expect(target("card.7.level2.text").textContent).toBe("Level two 7");
    expect(target("card.7.level1.text").textContent).toBe("Level one 7");
    level.click();
    expect(detail()).toBeNull();
    expect(target("card.7.level1.text").textContent).toBe("Level one 7");
    target("card.7.header").click();
    expect(root.querySelector('[data-ac-testid="questions.card.7.level1.text"]')).toBeNull();
    expect(detail()).toBeNull();
  });

  it("keeps one target per card while its project is folded and reopened", async () => {
    await mount();
    const project = root.querySelector<HTMLButtonElement>(".qb-project")!;
    const cards = [target("card.9"), target("card.7")];
    expect(cardOrder()).toEqual([9, 7]);
    for (const hidden of [true, false]) {
      project.click();
      expect(cardOrder()).toEqual([9, 7]);
      expect(target("card.9")).toBe(cards[0]);
      expect(target("card.7")).toBe(cards[1]);
      for (const card of cards) expect(card.hidden).toBe(hidden);
    }
  });

  it("keeps the same card node when a refresh moves it and removes stale ids", async () => {
    await mount();
    target("card.7.header").click();
    const card = target("card.7");
    expect(cardOrder()).toEqual([9, 7]);
    expect(target("card.7.option.1").textContent).toBe("No");

    await emitChange([...openQuestions(), question(11)]);
    expect(cardOrder()).toEqual([11, 9, 7]);
    expect(target("card.7")).toBe(card);
    expect(target("card.7.option.1").textContent).toBe("No");
    expect(target("card.11")).toBeInstanceOf(HTMLElement);

    await emitChange([question(7), question(11)]);
    expect(cardOrder()).toEqual([11, 7]);
    expect(root.querySelector('[data-ac-testid^="questions.card.9"]')).toBeNull();
  });

  it("marks a failed refresh", async () => {
    await mount();
    api.list.mockRejectedValueOnce(new Error("offline"));
    await refreshBoard();
    expect(target("refreshError").textContent).toContain("offline");
  });

  it("marks a failed answer on its card", async () => {
    await mount();
    api.answer.mockRejectedValueOnce(new Error("answer failed"));
    target("card.7.header").click();
    target("card.7.option.0").click();
    target("card.7.send").click();
    await flush();
    expect(target("card.7.error").textContent).toContain("answer failed");
  });

  it("marks the closing information after filtering and expanding a closed card", async () => {
    await mount([question(7, { state: "closed-by-user", turn: null })]);
    const state = target("filter.state") as HTMLSelectElement;
    state.value = "closed";
    state.dispatchEvent(new Event("change", { bubbles: true }));
    target("card.7.header").click();
    expect(target("card.7.closedLine").textContent).toContain("Closed by you");
  });

  it("marks the empty board when search has no matches", async () => {
    await mount();
    input(target("search"), "unmatched search");
    const empty = target("empty");
    expect(empty.textContent).toContain("No questions match");
    const clear = empty.querySelector("button")!;
    expect(clear.textContent).toBe("Clear filters");
    clear.click();
    expect(cardOrder()).toEqual([9, 7]);
    expect(root.querySelector('[data-ac-testid="questions.empty"]')).toBeNull();
  });
});
