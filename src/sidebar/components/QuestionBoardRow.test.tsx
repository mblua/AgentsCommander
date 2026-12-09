// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionBoardStatus } from "../../shared/question-board";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  open: vi.fn(),
  onChanged: vi.fn(),
}));
vi.mock("../../shared/question-board", () => ({ QuestionBoardAPI: api }));

import QuestionBoardRow from "./QuestionBoardRow";

const flush = () => new Promise<void>((r) => queueMicrotask(r)).then(() => Promise.resolve());

let emit: ((s: QuestionBoardStatus) => void) | null = null;
let unlisten: ReturnType<typeof vi.fn>;
let dispose: (() => void) | null = null;
let root: HTMLDivElement;

function mount() {
  root = document.createElement("div");
  document.body.appendChild(root);
  dispose = render(() => <QuestionBoardRow />, root);
}
const row = () => root.querySelector<HTMLButtonElement>('[data-ac-testid="sidebar.questionBoard"]')!;
const pill = () => root.querySelector(".question-board-count");
const errorEl = () => root.querySelector<HTMLElement>(".question-board-row-error");

beforeEach(() => {
  emit = null;
  unlisten = vi.fn();
  api.status.mockReset().mockResolvedValue({ openCount: 3 });
  api.open.mockReset().mockResolvedValue(undefined);
  api.onChanged.mockReset().mockImplementation(async (cb: (s: QuestionBoardStatus) => void) => {
    emit = cb;
    return unlisten;
  });
});

afterEach(() => {
  dispose?.();
  dispose = null;
  root.remove();
  vi.useRealTimers();
});

describe("QuestionBoardRow", () => {
  it("shows the count from status()", async () => {
    mount();
    await flush();
    expect(row().textContent).toContain("Questions");
    expect(pill()?.textContent).toBe("3");
  });

  it("updates on an emitted change and hides the pill at 0", async () => {
    mount();
    await flush();
    emit!({ openCount: 5 });
    expect(pill()?.textContent).toBe("5");
    emit!({ openCount: 0 });
    expect(pill()).toBeNull();
  });

  it("renders no pill when the count is 0", async () => {
    api.status.mockResolvedValue({ openCount: 0 });
    mount();
    await flush();
    expect(pill()).toBeNull();
  });

  it("click calls open()", async () => {
    mount();
    row().click();
    expect(api.open).toHaveBeenCalledTimes(1);
    await flush();
    expect(errorEl()).toBeNull();
  });

  it("a rejected open() shows the message, gone after 6000 ms", async () => {
    vi.useFakeTimers();
    api.open.mockRejectedValue("Web server is not enabled");
    mount();
    row().click();
    await flush();
    expect(errorEl()?.textContent).toBe(
      "Enable the web server in Settings to open the question board.",
    );
    expect(errorEl()?.getAttribute("role")).toBe("status");
    expect(errorEl()?.title).toBe("Web server is not enabled");
    vi.advanceTimersByTime(5999);
    expect(errorEl()).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(errorEl()).toBeNull();
  });

  it("unmount calls the onChanged unlisten", async () => {
    mount();
    await flush();
    expect(unlisten).not.toHaveBeenCalled();
    dispose!();
    dispose = null;
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});
