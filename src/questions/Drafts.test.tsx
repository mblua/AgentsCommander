// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionView } from "../shared/question-board";
import QuestionsApp from "./App";

const api = vi.hoisted(() => ({
  list: vi.fn(),
  answer: vi.fn(),
  onChanged: vi.fn(async (_refresh: () => void) => () => undefined),
  onArchive: vi.fn(async (_refresh: () => void) => () => undefined),
}));

vi.mock("../shared/question-board", () => ({ QuestionBoardAPI: api }));
vi.mock("../shared/ipc", () => ({
  transport: { listen: vi.fn(async () => () => undefined) },
  SettingsAPI: { get: vi.fn(async () => ({ mainZoom: 1 })), update: vi.fn() },
  onTransportConnectionState: vi.fn(async () => () => undefined),
}));

function question(id: number, overrides: Partial<QuestionView> = {}): QuestionView {
  return {
    id, project: "p", room: "room-1", agent: "agent", ownerFqn: "p:room-1/agent",
    question: `Question ${id}?`, level1: "One", level2: "Two", messages: [],
    options: ["Yes", "No"], multiple: false, blocking: false, state: "open", turn: "user",
    createdAt: "2026-12-08T10:00:00Z", closedAt: null, ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const one = question(1);
const two = question(2, { multiple: true });
const key = (q: QuestionView) =>
  "agentscommander.questions.drafts.v1:" + JSON.stringify([q.id, q.createdAt, q.ownerFqn]);
const raw = (draft: string, ...picks: string[]) => JSON.stringify({ picks, draft });
const stored = (q = one) => localStorage.getItem(key(q));
// Solid reconciles rows in place. Each list gets fresh objects, as it does over IPC.
const rows = (...questions: QuestionView[]) => ({ questions: structuredClone(questions) });
const tick = () => new Promise((done) => setTimeout(done, 0));
const change = () => api.onChanged.mock.calls.at(-1)![0]();
const blur = () => window.dispatchEvent(new Event("blur"));
const deny = () => { throw new Error("storage unavailable"); };

let root: HTMLDivElement;
let dispose: (() => void) | undefined;

function unmount() {
  dispose?.();
  dispose = undefined;
  root?.remove();
  delete document.documentElement.dataset.window;
}

function start() {
  unmount();
  root = document.createElement("div");
  document.body.append(root);
  dispose = render(() => <QuestionsApp />, root);
}

async function mount(...questions: QuestionView[]) {
  api.list.mockResolvedValueOnce(rows(...questions));
  start();
  await tick();
}

async function refresh(...questions: QuestionView[]) {
  api.list.mockResolvedValueOnce(rows(...questions));
  change();
  await tick();
}

const card = (q: QuestionView) =>
  root.querySelector<HTMLElement>(`[data-question-id="${q.id}"]`)!;
const open = (q = one) => card(q).querySelector<HTMLElement>(".qb-head")!.click();
const field = (q = one) => card(q).querySelector("textarea")!;
const option = (q: QuestionView, n: number) => card(q).querySelectorAll("input")[n];
const send = () => card(one).querySelector<HTMLButtonElement>(".qb-send")!.click();
function input(value: string, el: HTMLTextAreaElement | HTMLInputElement = field()) {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

beforeEach(() => {
  api.list.mockReset();
  api.answer.mockReset().mockResolvedValue({ ok: true });
  Element.prototype.scrollIntoView = vi.fn();
});

afterEach(() => {
  unmount();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.clearAllMocks();
  localStorage.clear();
});

describe("question drafts", () => {
  it("saves each edit and restores by identity after a delayed list", async () => {
    await mount(one, two);
    open();
    open(two);
    const text = "  ñ\n 🪁  ";
    option(one, 0).click();
    expect(stored()).toBe(raw("", "Yes"));
    option(one, 0).click();
    expect(stored()).toBeNull();
    input("  ");
    expect(stored()).toBe(raw("  "));
    option(one, 1).click();
    expect(stored()).toBe(raw("  ", "No"));
    input(text);
    expect(stored()).toBe(raw(text, "No"));
    option(one, 1).click();
    expect(stored()).toBe(raw(text));
    option(one, 0).click();
    expect(stored()).toBe(raw(text, "Yes"));
    option(two, 1).click();
    expect(stored(two)).toBe(raw("", "No"));
    input("second", field(two));
    expect(stored(two)).toBe(raw("second", "No"));
    option(two, 0).click();
    expect(stored(two)).toBe(raw("second", "No", "Yes"));
    option(two, 0).click();
    expect(stored(two)).toBe(raw("second", "No"));
    option(two, 0).click();
    expect(stored(two)).toBe(raw("second", "No", "Yes"));

    const list = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(list.promise);
    start();
    blur();
    expect(stored()).toBe(raw(text, "Yes"));
    list.resolve(rows(two, one));
    await tick();
    expect(root.querySelector("textarea")).toBeNull();
    open(two);
    open();
    expect(field().value).toBe(text);
    expect(field(two).value).toBe("second");
    expect(option(one, 0).checked).toBe(true);
    expect(option(one, 1).checked).toBe(false);
    expect(option(two, 0).checked).toBe(true);
    expect(option(two, 1).checked).toBe(true);
  });

  it("flushes even filtered drafts on each lifecycle event and removes all listeners", async () => {
    await mount(one, two);
    open();
    open(two);
    input("X");
    option(two, 1).click();
    input("Question 1", root.querySelector<HTMLInputElement>('input[type="search"]')!);
    expect(card(two)).toBeNull();
    const set = vi.spyOn(Storage.prototype, "setItem");
    vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const events = [
      blur,
      () => window.dispatchEvent(new Event("pagehide")),
      () => document.dispatchEvent(new Event("visibilitychange")),
    ];
    for (const event of events) {
      set.mockClear();
      event();
      expect(set).toHaveBeenCalledTimes(2);
      expect(set).toHaveBeenCalledWith(key(one), raw("X"));
      expect(set).toHaveBeenCalledWith(key(two), raw("", "No"));
    }
    unmount();
    for (const event of events) {
      set.mockClear();
      event();
      expect(set).not.toHaveBeenCalled();
    }
  });

  it("refreshes on the timer without rehydrating or writing an active draft", async () => {
    vi.useFakeTimers();
    api.list.mockResolvedValue(rows(one, two));
    start();
    await vi.advanceTimersByTimeAsync(0);
    open();
    open(two);
    input("intact", field(two));
    input("local");
    localStorage.setItem(key(one), raw("other"));
    const set = vi.spyOn(Storage.prototype, "setItem");
    await vi.advanceTimersByTimeAsync(15_000);
    expect(api.list).toHaveBeenCalledTimes(2);
    expect(field().value).toBe("local");
    expect(set).not.toHaveBeenCalled();
    blur();
    expect(set).toHaveBeenCalledExactlyOnceWith(key(two), raw("intact"));
    expect(stored()).toBe(raw("other"));
    localStorage.setItem(key(one), raw("local"));
    set.mockClear();
    blur();
    expect(set).toHaveBeenCalledExactlyOnceWith(key(two), raw("intact"));
    input("new edit");
    expect(stored()).toBe(raw("new edit"));
  });

  for (const edit of ["Y", ""]) {
    it.each(["intact", "changed", "deleted"])(
      `guards failed ${edit ? "save" : "deletion"} on blur when X is %s`,
      async (external) => {
        await mount(one);
        open();
        input("X");
        const remove = vi.spyOn(Storage.prototype, "removeItem").mockImplementation(deny);
        const set = vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
        input(edit);
        expect(stored()).toBe(raw("X"));
        expect(field().value).toBe(edit);
        if (!edit) expect(remove).toHaveBeenCalledWith(key(one));
        expect(set).toHaveBeenCalledWith(key(one), raw(edit));
        remove.mockRestore();
        set.mockRestore();
        if (external === "changed") localStorage.setItem(key(one), raw("Z"));
        if (external === "deleted") localStorage.removeItem(key(one));
        const expected = external === "intact" ? edit : external === "changed" ? "Z" : "";
        blur();
        expect(stored()).toBe(expected ? raw(expected) : null);
        blur();
        expect(stored()).toBe(expected ? raw(expected) : null);
        await mount(one);
        open();
        expect(field().value).toBe(expected);
      },
    );
  }

  it("retains rejected answers and clears just the retried question after success", async () => {
    await mount(one, two);
    open();
    open(two);
    input("  message  ");
    option(one, 1).click();
    input("untouched", field(two));
    api.answer.mockRejectedValueOnce(new Error("try again"));
    send();
    await tick();
    expect(card(one).querySelector(".qb-card-error")?.textContent).toBe("try again");
    expect(stored()).toBe(raw("  message  ", "No"));
    expect(field().value).toBe("  message  ");
    send();
    await tick();
    expect(api.answer).toHaveBeenCalledTimes(2);
    expect(api.answer).toHaveBeenLastCalledWith(1, ["No"], "message");
    blur();
    expect(stored()).toBeNull();
    expect(stored(two)).toBe(raw("untouched"));
    open();
    expect(field().value).toBe("");
    expect(option(one, 1).checked).toBe(false);
  });

  it("keeps a later edit and its pending write even when the text matches again", async () => {
    await mount(one);
    open();
    input("first");
    const answer = deferred<void>();
    api.answer.mockReturnValueOnce(answer.promise);
    send();
    input("next");
    const set = vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
    input("first");
    answer.resolve();
    await tick();
    expect(field().value).toBe("first");
    expect(stored()).toBe(raw("next"));
    set.mockRestore();
    blur();
    expect(stored()).toBe(raw("first"));
  });

  it.each([
    ["unchanged", ""],
    ["revalidated", ""],
    ["edited", "Y"],
    ["same text", "X"],
    ["external", "Z"],
    ["before restore", "Z"],
  ])("handles a pending send across archive and restore (%s)", async (scenario, expected) => {
    await mount(one);
    const archive = api.onArchive.mock.calls.at(-1)![0];
    const hidden = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(hidden.promise);
    archive();
    open();
    const revalidated = scenario === "revalidated";
    if (revalidated) option(one, 0).click();
    input("X");
    const answer = deferred<void>();
    api.answer.mockReturnValueOnce(answer.promise);
    send();
    const picks = revalidated ? ["Yes"] : [];
    expect(api.answer).toHaveBeenCalledWith(1, picks, "X");
    hidden.resolve(rows());
    await tick();
    expect(card(one)).toBeNull();
    expect(stored()).toBe(raw("X", ...picks));

    if (scenario === "before restore") localStorage.setItem(key(one), raw("Z"));
    const restored = revalidated ? question(1, { options: ["No"] }) : one;
    api.list.mockResolvedValueOnce(rows(restored));
    archive();
    await tick();
    open();
    expect(field().value).toBe(scenario === "before restore" ? "Z" : "X");
    if (revalidated) {
      blur();
      expect(stored()).toBe(raw("X"));
    }
    const edited = scenario === "edited" || scenario === "same text";
    if (edited) input("Y");
    if (scenario === "same text") input("X");
    if (scenario === "external") localStorage.setItem(key(one), raw("Z"));
    answer.resolve();
    await tick();

    expect(stored()).toBe(expected ? raw(expected) : null);
    if (edited) {
      expect(field().value).toBe(expected);
    } else {
      expect(field()).toBeNull();
      open();
      expect(field().value).toBe("");
    }
    blur();
    expect(stored()).toBe(expected ? raw(expected) : null);
    await mount(one);
    open();
    expect(field().value).toBe(expected);
    if (!expected) {
      send();
      expect(api.answer).toHaveBeenCalledTimes(1);
    }
  });

  it.each(["success", "rejection"])("isolates a reused id from a late %s", async (result) => {
    await mount(one);
    open();
    input("first");
    const answer = deferred<void>();
    api.answer.mockReturnValueOnce(answer.promise);
    send();
    const other = question(1, { ownerFqn: "other" });
    await refresh(other);
    expect(field()).toBeNull();
    open(other);
    expect(field().value).toBe("");
    input("new");
    if (result === "success") answer.resolve();
    else answer.reject(new Error("old error"));
    await tick();
    expect(card(other).querySelector(".qb-card-error")).toBeNull();
    expect(field().value).toBe("new");
    expect(stored(other)).toBe(raw("new"));
    expect(stored()).toBeNull();
    await refresh(question(1, { ownerFqn: "other", createdAt: "2026-12-10T00:00:00Z" }));
    expect(field()).toBeNull();
    open();
    expect(field().value).toBe("");
  });

  it.each(["intact", "changed", "deleted", "flushed", "disposed"])(
    "cleans up a sent but unsaved Y when X is %s",
    async (external) => {
      await mount(one);
      open();
      input("X");
      const set = vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
      input("Y");
      expect(stored()).toBe(raw("X"));
      const answer = deferred<void>();
      api.answer.mockReturnValueOnce(answer.promise);
      send();
      expect(api.answer).toHaveBeenCalledWith(1, [], "Y");
      set.mockRestore();
      if (external === "changed") localStorage.setItem(key(one), raw("Z"));
      if (external === "deleted") localStorage.removeItem(key(one));
      if (external === "disposed") unmount();
      if (external === "flushed") {
        blur();
        expect(stored()).toBe(raw("Y"));
      }
      const writes = vi.spyOn(Storage.prototype, "setItem");
      answer.resolve();
      await tick();
      const expected = external === "changed" ? raw("Z") : null;
      expect(stored()).toBe(expected);
      if (external !== "disposed") {
        open();
        expect(field().value).toBe("");
      }
      blur();
      expect(writes).not.toHaveBeenCalled();
      expect(stored()).toBe(expected);
      await mount(one);
      open();
      expect(field().value).toBe(expected ? "Z" : "");
    },
  );

  it("leaves another board's edit intact when a disposed sender finishes", async () => {
    await mount(one);
    open();
    input("old");
    const answer = deferred<void>();
    api.answer.mockReturnValueOnce(answer.promise);
    send();
    await mount(one);
    open();
    input("new");
    answer.resolve();
    await tick();
    expect(stored()).toBe(raw("new"));
    expect(field().value).toBe("new");
  });

  it("retries only deletion if both cleanup operations fail after sending", async () => {
    await mount(one);
    open();
    input("sent");
    const remove = vi.spyOn(Storage.prototype, "removeItem").mockImplementation(deny);
    const set = vi.spyOn(Storage.prototype, "setItem").mockImplementation(deny);
    send();
    await tick();
    expect(stored()).toBe(raw("sent"));
    expect(set).toHaveBeenCalledWith(key(one), raw(""));
    remove.mockRestore();
    set.mockRestore();
    blur();
    expect(stored()).toBeNull();
  });

  it("compares again before replacing a failed deletion with an empty value", async () => {
    await mount(one);
    open();
    input("X");
    vi.spyOn(Storage.prototype, "removeItem").mockImplementationOnce(() => {
      localStorage.setItem(key(one), raw("Z"));
      throw new Error("remove failed");
    });
    input("");
    blur();
    expect(stored()).toBe(raw("Z"));
  });

  it("prunes only stable pre-list orphans and hydrates a concurrent new question", async () => {
    const third = question(3);
    localStorage.setItem(key(one), raw("old"));
    localStorage.setItem(key(two), raw("X"));
    localStorage.setItem("unrelated", "keep");
    const list = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(list.promise);
    start();
    localStorage.setItem(key(two), raw("Z"));
    localStorage.setItem(key(third), raw("new", "No"));
    list.resolve({ questions: [] });
    await tick();
    expect(stored()).toBeNull();
    expect(stored(two)).toBe(raw("Z"));
    expect(stored(third)).toBe(raw("new", "No"));
    await mount(third);
    open(third);
    expect(field(third).value).toBe("new");
    expect(option(third, 1).checked).toBe(true);
    expect(stored(two)).toBeNull();
    expect(localStorage.getItem("unrelated")).toBe("keep");
  });

  it("skips failed, invalidated and disposed lists and snapshots each follow-up", async () => {
    localStorage.setItem(key(one), raw("X"));
    api.list.mockRejectedValueOnce(new Error("offline"));
    start();
    await tick();
    expect(stored()).toBe(raw("X"));
    const first = deferred<{ questions: QuestionView[] }>();
    const second = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    change();
    api.onArchive.mock.calls.at(-1)![0]();
    localStorage.setItem(key(two), raw("Y"));
    first.resolve({ questions: [] });
    await tick();
    expect(stored()).toBe(raw("X"));
    expect(api.list).toHaveBeenCalledTimes(3);
    localStorage.setItem(key(one), raw("Z"));
    second.resolve({ questions: [] });
    await tick();
    expect(stored()).toBe(raw("Z"));
    expect(stored(two)).toBeNull();
    const last = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(last.promise);
    change();
    unmount();
    last.resolve({ questions: [] });
    await tick();
    expect(stored()).toBe(raw("Z"));
  });

  it("waits for a fresh list when enumeration or the final read fails", async () => {
    localStorage.setItem(key(one), raw("X"));
    const enumerate = vi.spyOn(Storage.prototype, "key").mockImplementation(deny);
    await mount();
    enumerate.mockRestore();
    expect(stored()).toBe(raw("X"));
    const list = deferred<{ questions: QuestionView[] }>();
    api.list.mockReturnValueOnce(list.promise);
    change();
    const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(deny);
    list.resolve(rows());
    await tick();
    read.mockRestore();
    expect(stored()).toBe(raw("X"));
    await refresh();
    expect(stored()).toBeNull();
  });

  it("validates restored picks, rechecks live options and retains closed questions", async () => {
    const closed = question(3, { state: "closed-by-agent", turn: null });
    localStorage.setItem(key(closed), raw("keep"));
    localStorage.setItem(key(one), raw("single", "invalid", "No", "Yes"));
    localStorage.setItem(key(two), JSON.stringify({
      draft: "multi", picks: [null, "no", "No", "No", 42, "Yes"], open: true, error: "bad",
    }));
    await mount(one, two, closed);
    expect(card(closed)).toBeNull();
    expect(root.querySelector(".qb-card-error, textarea")).toBeNull();
    open();
    open(two);
    expect(field().value).toBe("single");
    expect(option(one, 0).checked).toBe(false);
    expect(option(one, 1).checked).toBe(true);
    blur();
    expect(stored(two)).toBe(raw("multi", "No", "Yes"));
    await refresh(one, question(2, { options: ["Yes"] }), closed);
    expect(field(two).value).toBe("multi");
    expect(option(two, 0).checked).toBe(true);
    blur();
    expect(stored(two)).toBe(raw("multi", "Yes"));
    expect(stored(closed)).toBe(raw("keep"));
    await refresh(one);
    blur();
    expect(stored(two)).toBeNull();
    await refresh(one, two);
    open(two);
    expect(field(two).value).toBe("");
  });

  it("ignores broken data without automatic rewrites", async () => {
    localStorage.setItem(key(one), "{");
    localStorage.setItem(key(two), '{"draft":false,"picks":["No"]}');
    await mount(one, two);
    open();
    open(two);
    expect(field().value).toBe("");
    expect(option(two, 1).checked).toBe(false);
    const set = vi.spyOn(Storage.prototype, "setItem");
    blur();
    expect(set).not.toHaveBeenCalled();
    input("recovered");
    expect(stored()).toBe(raw("recovered"));
  });

  it("keeps drafts in memory with unknown storage until another explicit edit", async () => {
    localStorage.setItem(key(one), raw("X"));
    const access = vi.spyOn(window, "localStorage", "get").mockImplementation(deny);
    await mount(one);
    open();
    input("Y");
    expect(field().value).toBe("Y");
    access.mockRestore();
    blur();
    expect(stored()).toBe(raw("X"));
    input("new");
    expect(stored()).toBe(raw("new"));
    const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(deny);
    input("retry");
    read.mockRestore();
    expect(stored()).toBe(raw("new"));
    blur();
    expect(stored()).toBe(raw("retry"));
  });
});
