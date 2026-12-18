// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";
import QuestionsApp from "./App";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  answer: vi.fn(),
  onChanged: vi.fn(),
  onArchive: vi.fn(),
  listen: vi.fn(),
  connection: vi.fn(),
}));

vi.mock("../shared/question-board", () => ({ QuestionBoardAPI: api }));
vi.mock("../shared/ipc", () => ({
  SettingsAPI: { get: async () => ({ mainZoom: 1 }) },
  transport: { listen: api.listen },
  onTransportConnectionState: api.connection,
}));

function question(id: number, project: string, over: Partial<QuestionView> = {}): QuestionView {
  return {
    id,
    project,
    projectKey: "/" + project,
    room: "same name",
    roomKey: "room-1",
    taskTitle: "Task " + project,
    ownerFqn: project + ":room-1/agent",
    agent: "agent",
    state: "open",
    turn: "user",
    blocking: false,
    question: "Question " + id,
    options: ["Yes", "No"],
    multiple: false,
    level1: "",
    level2: "",
    createdAt: "2026-12-08T10:00:00Z",
    closedAt: null,
    messages: [],
    ...over,
  };
}

let root: HTMLDivElement;
let dispose: () => void;
const buttons = (selector: string) => [...root.querySelectorAll<HTMLButtonElement>(selector)];
const projects = () => buttons(".qb-project");
const rooms = () => buttons(".qb-room");
const focus = () => root.querySelector<HTMLInputElement>(".qb-group input")!;
const expanded = (el: HTMLElement) => el.getAttribute("aria-expanded");
const card = (id: number) => root.querySelector<HTMLElement>(`[data-question-id="${id}"]`)!;
const field = (id: number) => card(id).querySelector("textarea")!;
const input = (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
};
const draft = (id: number, text: string) => {
  card(id).querySelector<HTMLElement>(".qb-head")!.click();
  input(field(id), text);
};
const tick = () => vi.advanceTimersByTimeAsync(0);
const filtersKey = "agentscommander.questions.filters.v1";
const archive = () => api.onArchive.mock.calls[0][0]();
const project = () => root.querySelector<HTMLSelectElement>('[aria-label="Project"]')!;
const room = () => root.querySelector<HTMLSelectElement>('[aria-label="Room"]')!;
const options = (select: HTMLSelectElement) => [...select.options].map((option) => option.value);
const select = (control: HTMLSelectElement, value: string) => {
  control.value = value;
  control.dispatchEvent(new Event("change"));
};
const saved = { text: "Question", state: "all", focus: true };
const selection = (project: string, room: string) => ({ ...saved, project, room });
const expectSelection = (p: string, r: string) => {
  expect(project().value).toBe(p);
  expect(room().value).toBe(r);
  expect(focus().checked).toBe(true);
  expect(JSON.parse(localStorage.getItem(filtersKey)!)).toEqual(selection(p, r));
};

function pendingList() {
  let finish!: (questions: QuestionView[]) => void;
  let fail!: (error: Error) => void;
  api.list.mockReturnValueOnce(new Promise((resolve, reject) => {
    finish = (questions) => resolve({ questions });
    fail = reject;
  }));
  return { finish, fail };
}

const changed = () => api.onChanged.mock.calls[0][0]({ openCount: 1 });
const colorChanged = () => api.listen.mock.calls[0][1]({ projectPath: "/A" });
const reconnect = () => api.connection.mock.calls[0][0]({ state: "connected" });
const visibility = () => document.dispatchEvent(new Event("visibilitychange"));

async function mount(...questions: QuestionView[]) {
  api.list.mockResolvedValue({ questions });
  dispose = render(() => <QuestionsApp />, root);
  await tick();
}

beforeEach(() => {
  localStorage.removeItem(filtersKey);
  vi.useFakeTimers();
  root = document.createElement("div");
  document.body.append(root);
  for (const listen of [api.listen, api.onChanged, api.onArchive, api.connection]) {
    listen.mockResolvedValue(vi.fn());
  }
  Element.prototype.scrollIntoView = vi.fn();
});

afterEach(() => {
  dispose();
  root.remove();
  delete document.documentElement.dataset.window;
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.resetAllMocks();
  localStorage.clear();
});

describe("room groups", () => {
  it("groups interleaved questions under each room even when names match", async () => {
    await mount(
      question(5, "A"),
      question(4, "A", { roomKey: "room-2" }),
      question(3, "A"),
      question(2, "B"),
    );
    const list = root.querySelector(".qb-list")!;
    const boxes = () => [...list.querySelectorAll(":scope > .qb-room-box")];
    const checkGroups = () => {
      const [a, b] = projects();
      const [first, second, third] = boxes();
      expect([...list.children]).toEqual([a, first, second, b, third]);
      expect(a.textContent).toContain("A (3)");
      expect(b.textContent).toContain("B (1)");
      expect(list.querySelector("button article, .qb-list > article")).toBeNull();
      expect(list.querySelectorAll("article")).toHaveLength(4);
      const cards = [[card(5), card(3)], [card(4)], [card(2)]];
      boxes().forEach((box, index) => {
        const body = box.querySelector(".qb-room-cards")!;
        expect([...box.children]).toEqual([rooms()[index], body]);
        expect([...body.children]).toEqual(cards[index]);
      });
    };
    checkGroups();
    const search = root.querySelector<HTMLInputElement>("input[type=search]")!;
    input(search, "Question 4");
    expect([...list.children]).toEqual([projects()[0], boxes()[0]]);
    expect(projects()[0].textContent).toContain("A (1)");
    expect([...boxes()[0].querySelectorAll("article")]).toEqual([card(4)]);
    input(search, "");
    checkGroups();
  });

  it("keeps a draft mounted when folding its room by test ID and its project", async () => {
    const q = question(2, "A");
    await mount(q, question(1, "B"));
    draft(2, "keep me");
    const article = card(2);
    const answer = field(2);
    const projectKey = JSON.stringify(["project", "key", q.projectKey]);
    const roomKey = JSON.stringify(["room", projectKey, "key", q.roomKey]);
    const testId = "questions.room." + encodeURIComponent(roomKey);
    const target = root.querySelector<HTMLButtonElement>(`[data-ac-testid="${testId}"]`)!;
    const box = article.closest<HTMLElement>(".qb-room-box")!;
    expect(box).not.toBeNull();
    expect(target).toBe(box.querySelector("button.qb-room"));
    const body = box.querySelector<HTMLElement>(".qb-room-cards")!;
    const [project] = projects();
    const checkFold = (roomFolded: boolean, projectFolded: boolean) => {
      expect(expanded(target)).toBe(String(!roomFolded));
      expect(expanded(project)).toBe(String(!projectFolded));
      expect(box.hidden).toBe(projectFolded);
      expect(target.hidden).toBe(projectFolded);
      expect(body.hidden).toBe(roomFolded);
      expect(article.hidden).toBe(roomFolded || projectFolded);
      expect(card(1).hidden).toBe(false);
      expect(expanded(rooms()[1])).toBe("true");
      expect(card(2)).toBe(article);
      expect(field(2)).toBe(answer);
      expect(answer.value).toBe("keep me");
    };
    target.click();
    checkFold(true, false);
    target.click();
    checkFold(false, false);
    project.click();
    checkFold(false, true);
    project.click();
    checkFold(false, false);
  });

  it("restores focus on the first filtered room and respects a later fold", async () => {
    localStorage.setItem(filtersKey, JSON.stringify({ focus: true, text: "Question" }));
    await mount(question(1, "B"), question(2, "A"), question(3, "C", { question: "skip" }));
    expect(rooms().map(expanded)).toEqual(["true", "false"]);
    expect(card(2).hidden).toBe(false);
    expect(card(1).hidden).toBe(true);
    rooms()[0].click();
    changed();
    await tick();
    expect(rooms().map(expanded)).toEqual(["false", "false"]);
  });

  it("skips a busy tick, repairs after 20s and restores from empty on archive alone", async () => {
    const a = question(1, "A");
    localStorage.setItem(filtersKey, JSON.stringify(selection("A", "same name")));
    await mount(a);
    expectSelection("A", "same name");
    expect(card(1).hidden).toBe(false);
    const poll = pendingList();
    await vi.advanceTimersByTimeAsync(15_000);
    expect(api.list).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(15_000);
    expect(api.list).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(5_000);
    poll.finish([]);
    await tick();
    expect(api.list).toHaveBeenCalledTimes(2);
    expect(projects()).toHaveLength(0);
    expect(card(1)).toBeNull();
    expect(options(project())).toEqual([""]);
    expect(options(room())).toEqual([""]);
    expectSelection("", "");
    await vi.advanceTimersByTimeAsync(15_000);
    expect(api.list).toHaveBeenCalledTimes(2);
    archive();
    await tick();
    expect(api.list).toHaveBeenCalledTimes(3);
    expect(options(project())).toEqual(["", "A"]);
    expect(options(room())).toEqual(["", "same name"]);
    expectSelection("", "");
    select(project(), "A");
    select(room(), "same name");
    expectSelection("A", "same name");
    expect(api.onArchive).toHaveBeenCalledOnce();
  });

  it.each(["A", "B"])("only reconciles %s against the latest archive snapshot", async (p) => {
    const a = question(1, "A");
    const b = question(2, "B");
    localStorage.setItem(filtersKey, JSON.stringify(selection(p, "same name")));
    await mount(a, b);
    const id = p === "A" ? 1 : 2;
    const original = card(id);
    const stale = pendingList();
    const fresh = pendingList();
    changed();
    archive();
    archive();
    expect(api.list).toHaveBeenCalledTimes(2);
    stale.finish([]);
    await tick();
    expect(api.list).toHaveBeenCalledTimes(3);
    expect(card(id)).toBe(original);
    expect(card(id).hidden).toBe(false);
    expect(options(project())).toEqual(["", "A", "B"]);
    expect(options(room())).toEqual(["", "same name"]);
    expectSelection(p, "same name");
    fresh.finish([a]);
    await tick();
    expect(api.list).toHaveBeenCalledTimes(3);
    expect(options(project())).toEqual(["", "A"]);
    expect(card(2)).toBeNull();
    expect(card(1)).not.toBeNull();
    if (p === "A") {
      expectSelection("A", "same name");
      select(room(), "");
      select(project(), "");
    }
    expectSelection("", "");
    select(project(), "A");
    select(room(), "same name");
    expectSelection("A", "same name");
  });

  it("ignores obsolete errors but applies ordinary reads before their follow-up", async () => {
    await mount(question(1, "A"));
    const stale = pendingList();
    const current = pendingList();
    const last = pendingList();
    changed();
    archive();
    stale.fail(new Error("obsolete"));
    await tick();
    expect(root.querySelector('[role="alert"]')).toBeNull();
    changed();
    current.finish([question(2, "B")]);
    await tick();
    expect(card(2)).not.toBeNull();
    last.finish([]);
    await tick();
    expect(card(2)).toBeNull();
  });

  it("counts only filtered open questions, independently of turn for blocking", async () => {
    await mount(
      question(5, "A", { taskTitle: null }),
      question(4, "A", { turn: "agent", blocking: true, taskTitle: null }),
      question(3, "A", { room: null, roomKey: null, taskTitle: "ignored" }),
      question(2, "A", { state: "closed-by-agent", blocking: true, turn: null }),
    );
    const [room, none] = rooms();
    expect(room.textContent).toContain("Untitled task");
    expect(none.textContent).toContain("No room");
    expect(none.textContent).toContain("Project agents");
    const noRoom = none.closest(".qb-room-box")!;
    expect(noRoom).not.toBeNull();
    expect([...noRoom.querySelectorAll("article")]).toEqual([card(3)]);
    room.click();
    expect(expanded(room)).toBe("false");
    expect(room.textContent).toContain("same name · 1 waiting for you · 1 blocking");
    const state = root.querySelector<HTMLSelectElement>('[aria-label="State"]')!;
    state.value = "all";
    state.dispatchEvent(new Event("change"));
    expect(projects()[0].textContent).toContain("A (4)");
    expect(room.textContent).toContain("1 waiting for you · 1 blocking");
    input(root.querySelector("input[type=search]")!, "Question 2");
    expect(projects()[0].textContent).toContain("A (1)");
    expect(room.textContent).toContain("0 waiting for you · 0 blocking");
    expect(card(2).hidden).toBe(true);
  });

  it("keeps one active room across projects, arrivals, parent folds and filters", async () => {
    const a = question(3, "A");
    const b = question(2, "B");
    await mount(a, b);
    const [ra, rb] = rooms();
    expect(rooms().map(expanded)).toEqual(["true", "true"]);
    rb.click();
    rb.click();
    focus().click();
    expect(rooms().map(expanded)).toEqual(["false", "true"]);
    projects()[1].click();
    expect(rb.hidden).toBe(true);
    ra.click();
    projects()[1].click();
    expect(rb.hidden).toBe(false);
    expect(rooms().map(expanded)).toEqual(["true", "false"]);
    api.list.mockResolvedValue({ questions: [a, b, question(4, "C")] });
    changed();
    await tick();
    expect(rooms().map(expanded)).toEqual(["false", "true", "false"]);
    const search = root.querySelector<HTMLInputElement>("input[type=search]")!;
    input(search, "Question 2");
    expect(rooms().map(expanded)).toEqual(["false"]);
    focus().click();
    input(search, "");
    expect(rooms().map(expanded)).toEqual(["false", "true", "false"]);
    focus().click();
    rooms()[1].click();
    expect(rooms().map(expanded)).toEqual(["false", "false", "false"]);
    focus().click();
    focus().click();
    expect(rooms().map(expanded)).toEqual(["false", "false", "false"]);
  });

  it("keeps A on Enter failure and opens folded B with its own draft on retry", async () => {
    await mount(question(3, "A"), question(2, "B"), question(1, "A"));
    draft(2, "keep B");
    const b = field(2);
    focus().click();
    const [ra, rb] = rooms();
    const pb = projects()[1];
    pb.click();
    draft(3, "send A");
    const a = field(3);
    const pick = card(3).querySelector<HTMLInputElement>("input[type=radio]")!;
    pick.click();
    a.focus();
    const send = () => a.dispatchEvent(new KeyboardEvent("keydown", {
      key: "Enter", bubbles: true, cancelable: true,
    }));
    api.answer.mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({ ok: true });
    send();
    await tick();
    expect(card(3).textContent).toContain("offline");
    expect(document.activeElement).toBe(a);
    expect(a.value).toBe("send A");
    expect(pick.checked).toBe(true);
    expect([ra, rb, pb].map(expanded)).toEqual(["true", "false", "false"]);
    expect(card(2).hidden).toBe(true);
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled();
    send();
    await tick();
    expect(api.answer.mock.calls).toEqual([[3, ["Yes"], "send A"], [3, ["Yes"], "send A"]]);
    expect([ra, rb, pb].map(expanded)).toEqual(["false", "true", "true"]);
    expect(card(3).hidden).toBe(true);
    expect(card(2).hidden).toBe(false);
    expect(field(2)).toBe(b);
    expect(b.value).toBe("keep B");
    expect(document.activeElement).toBe(b);
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledExactlyOnceWith({ block: "nearest" });
    expect(vi.mocked(Element.prototype.scrollIntoView).mock.contexts[0]).toBe(card(2));
    ra.click();
    card(3).querySelector<HTMLElement>(".qb-head")!.click();
    expect(field(3).value).toBe("");
    expect(card(3).querySelector("input:checked")).toBeNull();
    expect(card(3).textContent).not.toContain("offline");
  });

  it("refreshes visible titles and live colors without remounting cards", async () => {
    await mount(question(1, "A"));
    draft(1, "keep");
    const answer = field(1);
    answer.focus();
    const [room] = rooms();
    const [project] = projects();
    const label = project.querySelector<HTMLElement>(".qb-project-label")!;
    const update = (color: string | null) => api.list.mockResolvedValue({
      questions: [question(1, "A", { taskTitle: "Updated", projectColor: color })],
    });
    update(null);
    await vi.advanceTimersByTimeAsync(14_999);
    expect(api.list).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(room.textContent).toContain("Updated");
    expect(api.listen.mock.calls[0][0]).toBe("project_color_updated");
    update("amber");
    colorChanged();
    await tick();
    expect(project.style.getPropertyValue("--qb-project-color")).toBe("#fbbf24");
    expect(label.style.color).toBe("rgb(0, 0, 0)");
    update("#0A1B2C");
    colorChanged();
    await tick();
    expect(project.style.getPropertyValue("--qb-project-color")).toBe("#0a1b2c");
    expect(label.style.color).toBe("rgb(255, 255, 255)");
    update("#fffabc");
    colorChanged();
    await tick();
    expect(project.style.getPropertyValue("--qb-project-color")).toBe("#fffabc");
    expect(label.style.color).toBe("rgb(0, 0, 0)");
    update("url(unsafe)");
    colorChanged();
    await tick();
    expect(label.style.background).toBe("");
    update(null);
    colorChanged();
    await tick();
    expect(project.style.getPropertyValue("--qb-project-color")).toBe("");
    expect(label.style.background).toBe("");
    expect(label.style.color).toBe("");
    expect(field(1)).toBe(answer);
    expect(document.activeElement).toBe(answer);
    expect(answer.value).toBe("keep");
  });

  it("skips hidden and empty polls, retries on reconnect and coalesces updates", async () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    await mount(question(1, "A"));
    visibility();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(api.list).toHaveBeenCalledTimes(1);
    api.list.mockRejectedValueOnce(new Error("offline"));
    hidden.mockReturnValue(false);
    visibility();
    await tick();
    expect(root.textContent).toContain("Could not refresh: offline");
    expect(rooms()[0].textContent).toContain("Task A");
    let finish!: () => void;
    api.list.mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ questions: [question(1, "A")] });
    })).mockResolvedValue({ questions: [] });
    reconnect();
    colorChanged();
    changed();
    await vi.advanceTimersByTimeAsync(15_000);
    expect(api.list).toHaveBeenCalledTimes(3);
    finish();
    await tick();
    expect(root.textContent).not.toContain("offline");
    expect(rooms()).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(api.list).toHaveBeenCalledTimes(4);
  });

  it("refreshes on archiving the last row and on restoring it", async () => {
    const a = question(1, "A");
    await mount(a);
    api.list.mockResolvedValueOnce({ questions: [] });
    archive();
    await tick();
    expect(card(1)).toBeNull();
    expect(options(project())).toEqual([""]);
    archive();
    await tick();
    expect(card(1)).not.toBeNull();
    expect(options(project())).toEqual(["", "A"]);
    expect(api.onArchive).toHaveBeenCalledOnce();
  });

  it.each(["listen", "onArchive"] as const)("removes late %s after disposal", async (listener) => {
    let finish!: () => void;
    const off = vi.fn();
    api[listener].mockReturnValueOnce(new Promise((resolve) => {
      finish = () => resolve(off);
    }));
    await mount(question(1, "A"));
    colorChanged();
    changed();
    dispose();
    finish();
    await tick();
    expect(off).toHaveBeenCalledOnce();
    archive();
    colorChanged();
    visibility();
    reconnect();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(api.list).toHaveBeenCalledTimes(2);
  });
});
