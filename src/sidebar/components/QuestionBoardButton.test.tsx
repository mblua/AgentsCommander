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

import QuestionBoardButton from "./QuestionBoardButton";

const flush = () => new Promise<void>((r) => queueMicrotask(r)).then(() => Promise.resolve());
const blocking = { openCount: 2, hasBlocking: true };
const normal = { openCount: 1, hasBlocking: false };
const onError = vi.fn();
let emit: (s: QuestionBoardStatus) => void;
const unlisten = vi.fn();
let dispose: (() => void) | null = null;
let root: HTMLDivElement;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: Error) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

function mount() {
  root = document.createElement("div");
  document.body.appendChild(root);
  dispose = render(() => <QuestionBoardButton onError={onError} />, root);
  return root.querySelector<HTMLButtonElement>('[data-ac-testid="sidebar.questionBoard"]')!;
}

function expectBubble(button: HTMLButtonElement, label: string, red = false) {
  const svg = button.querySelector("svg")!;
  expect(svg.textContent).toBe(label);
  expect(svg.classList.contains("has-questions")).toBe(label !== "?");
  expect(svg.classList.contains("has-blocking")).toBe(red);
}

beforeEach(() => {
  unlisten.mockClear();
  onError.mockClear();
  api.status.mockReset().mockResolvedValue(normal);
  api.open.mockReset().mockResolvedValue(undefined);
  api.onChanged.mockReset().mockImplementation(async (cb: typeof emit) => {
    emit = cb;
    return unlisten;
  });
});

afterEach(() => {
  dispose?.();
  dispose = null;
  root.remove();
  vi.restoreAllMocks();
});

describe("QuestionBoardButton", () => {
  it.each([
    [0, "?"],
    [1, "1"],
    [99, "99"],
    [100, "99+"],
  ] as const)("renders %i open questions from a legacy server", async (openCount, label) => {
    api.status.mockResolvedValue({ openCount });
    const button = mount();
    await flush();
    expectBubble(button, label);
  });

  it("is a focusable labelled button and opens the board once", async () => {
    const button = mount();
    expect(button.type).toBe("button");
    expect(button.title).toBe("Open the question board");
    expect(button.getAttribute("aria-label")).toBe(button.title);
    expect(button.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
    button.focus();
    expect(document.activeElement).toBe(button);
    button.click();
    await flush();
    expect(api.open).toHaveBeenCalledTimes(1);
    expect(onError).not.toHaveBeenCalled();
  });

  it("reports only the settings hint to the parent on open failure", async () => {
    api.open.mockRejectedValue("raw failure");
    mount().click();
    await flush();
    expect(api.open).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledWith(
      "Enable the web server in Settings to open the question board.",
    );
    expect(root.textContent).not.toContain("raw failure");
  });

  it("counts all open questions and changes color even when the total stays the same", async () => {
    const mixed = { openCount: 3, hasBlocking: true };
    api.status.mockResolvedValueOnce(mixed);
    const button = mount();
    await flush();
    expectBubble(button, "3", true);
    api.status.mockResolvedValueOnce({ openCount: 3, hasBlocking: false });
    emit(mixed);
    await flush();
    expectBubble(button, "3");
    api.status.mockResolvedValueOnce({ openCount: 0, hasBlocking: false });
    emit(normal);
    await flush();
    expectBubble(button, "?");
  });

  it("waits for registration before reading the initial status", async () => {
    const registration = deferred<() => void>();
    api.onChanged.mockReturnValueOnce(registration.promise);
    const button = mount();
    await flush();
    expect(api.status).not.toHaveBeenCalled();
    registration.resolve(unlisten);
    await flush();
    expectBubble(button, "1");
  });

  it("still reads status after a failed registration", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    api.onChanged.mockRejectedValueOnce(new Error("offline"));
    const button = mount();
    await flush();
    expect(warn).toHaveBeenCalledTimes(1);
    expect(api.status).toHaveBeenCalledTimes(1);
    expectBubble(button, "1");
  });

  it("rechecks a delayed older notice without ever painting its payload", async () => {
    const latest = deferred<QuestionBoardStatus>();
    const button = mount();
    await flush();
    api.status.mockResolvedValueOnce(blocking).mockReturnValueOnce(latest.promise);
    emit(blocking);
    await flush();
    expectBubble(button, "2", true);
    emit(normal);
    expect(api.status).toHaveBeenCalledTimes(3);
    expectBubble(button, "2", true);
    latest.resolve(blocking);
    await flush();
    expectBubble(button, "2", true);
    expect(api.status).toHaveBeenCalledTimes(3);
  });

  it("discards a stale initial read and serializes a burst of reversed notices", async () => {
    const first = deferred<QuestionBoardStatus>();
    const latest = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(first.promise).mockReturnValueOnce(latest.promise);
    const button = mount();
    await flush();
    emit(blocking);
    emit(normal);
    expect(api.status).toHaveBeenCalledTimes(1);
    first.resolve(normal);
    await flush();
    expectBubble(button, "?");
    expect(api.status).toHaveBeenCalledTimes(2);
    latest.resolve(blocking);
    await flush();
    expectBubble(button, "2", true);
    expect(api.status).toHaveBeenCalledTimes(2);
  });

  it("retains the last pair on failure and retries only for pending or later notices", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const failed = deferred<QuestionBoardStatus>();
    api.status.mockResolvedValueOnce(blocking).mockReturnValueOnce(failed.promise);
    const button = mount();
    await flush();
    emit(normal);
    emit(normal);
    api.status.mockRejectedValueOnce(new Error("still offline"));
    failed.reject(new Error("offline"));
    await flush();
    expect(warn).toHaveBeenCalledTimes(2);
    expect(api.status).toHaveBeenCalledTimes(3);
    expectBubble(button, "2", true);
    emit(normal);
    await flush();
    expectBubble(button, "1");
  });

  it("unsubscribes once and ignores late reads, pending work and late events", async () => {
    const first = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(first.promise);
    const button = mount();
    await flush();
    emit(blocking);
    expect(unlisten).not.toHaveBeenCalled();
    dispose!();
    dispose = null;
    first.resolve(normal);
    emit(normal);
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(api.status).toHaveBeenCalledTimes(1);
    expectBubble(button, "?");
  });

  it("releases a late registration once without starting a read", async () => {
    const registration = deferred<() => void>();
    api.onChanged.mockReturnValueOnce(registration.promise);
    mount();
    dispose!();
    dispose = null;
    registration.resolve(unlisten);
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(api.status).not.toHaveBeenCalled();
  });
});
