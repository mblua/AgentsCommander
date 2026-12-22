// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionBoardChanged, QuestionBoardStatus } from "../../shared/question-board";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  open: vi.fn(),
  onChanged: vi.fn(),
  onArchive: vi.fn(),
  onConnected: vi.fn(),
}));
vi.mock("../../shared/question-board", () => ({ QuestionBoardAPI: api }));

import QuestionBoardButton from "./QuestionBoardButton";

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
const blocking = { openCount: 2, hasBlocking: true, rooms: [] };
const normal = { openCount: 1, hasBlocking: false, rooms: [] };
const onError = vi.fn();
let emit: (s: QuestionBoardChanged) => void;
let connected: () => void;
let archive: () => void;
const stopArchive = vi.fn();
const listeners = ["onChanged", "onConnected", "onArchive"] as const;
const disconnect = vi.fn();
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
  onError.mockClear();
  disconnect.mockClear();
  stopArchive.mockClear();
  api.onArchive.mockReset().mockImplementation(async (cb: () => void) => {
    archive = cb;
    return stopArchive;
  });
  unlisten.mockClear();
  api.status.mockReset().mockResolvedValue(normal);
  api.open.mockReset().mockResolvedValue(undefined);
  api.onConnected.mockReset().mockImplementation(async (cb: () => void) => {
    connected = cb;
    return disconnect;
  });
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
  ] as const)("renders %i pending questions without a blocking flag", async (openCount, label) => {
    api.status.mockResolvedValue({ openCount, rooms: [] });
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

  it.each([
    ["the backend text", "Port 9 is already in use.", "Port 9 is already in use."],
    [
      "the settings hint for any other failure",
      new Error("raw failure"),
      "Enable the web server in Settings to open the question board.",
    ],
  ])("reports %s to the parent on open failure", async (_name, reason, message) => {
    api.open.mockRejectedValue(reason);
    mount().click();
    await flush();
    expect(api.open).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError).toHaveBeenCalledWith(message);
    expect(root.textContent).not.toContain("raw failure");
  });

  it("ignores an open failure after unmount", async () => {
    const opening = deferred<void>();
    api.open.mockReturnValueOnce(opening.promise);
    mount().click();
    dispose!();
    dispose = null;
    opening.reject(new Error("offline"));
    await flush();
    expect(onError).not.toHaveBeenCalled();
  });

  it("uses the global flag even when the visible rooms suggest otherwise", async () => {
    api.status.mockResolvedValueOnce(blocking);
    const button = mount();
    await flush();
    expectBubble(button, "2", true);
    api.status.mockResolvedValueOnce({
      openCount: 2,
      rooms: [{ roomKey: "room", count: 2, blocking: true }],
    });
    emit({ openCount: 2 });
    await flush();
    expectBubble(button, "2");
    api.status.mockResolvedValueOnce({ ...blocking, openCount: 0 });
    emit({ openCount: 0 });
    await flush();
    expectBubble(button, "?");
  });

  it("drops an answered blocking question even while both questions remain open", async () => {
    api.status.mockResolvedValueOnce(blocking);
    const button = mount();
    await flush();
    expectBubble(button, "2", true);
    emit({ openCount: 2 });
    await flush();
    expectBubble(button, "1");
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

  it("rechecks a delayed older notice without ever painting its payload", async () => {
    const latest = deferred<QuestionBoardStatus>();
    const button = mount();
    await flush();
    api.status.mockResolvedValueOnce(blocking).mockReturnValueOnce(latest.promise);
    emit({ openCount: 2 });
    await flush();
    expectBubble(button, "2", true);
    emit({ openCount: 9 });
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
    emit({ openCount: 2 });
    connected();
    emit({ openCount: 1 });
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
    emit({ openCount: 1 });
    emit({ openCount: 1 });
    api.status.mockRejectedValueOnce(new Error("still offline"));
    failed.reject(new Error("offline"));
    await flush();
    expect(warn).toHaveBeenCalledTimes(2);
    expect(api.status).toHaveBeenCalledTimes(3);
    expectBubble(button, "2", true);
    emit({ openCount: 1 });
    await flush();
    expectBubble(button, "1");
  });

  it("keeps the last good value on failure and refreshes on reconnect alone", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    api.status.mockResolvedValueOnce(blocking);
    const button = mount();
    await flush();
    api.status.mockRejectedValueOnce(new Error("WS closed"));
    emit({ openCount: 8 });
    await flush();
    expect(warn).toHaveBeenCalledOnce();
    expectBubble(button, "2", true);
    connected();
    await flush();
    expectBubble(button, "1");
    expect(api.onChanged).toHaveBeenCalledTimes(1);
    expect(api.onConnected).toHaveBeenCalledTimes(1);
  });

  it("never publishes a legacy total and retries on the next change", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    api.status.mockResolvedValueOnce({ openCount: 42 });
    const button = mount();
    await flush();
    expect(warn).toHaveBeenCalledOnce();
    expectBubble(button, "?");
    emit({ openCount: 42 });
    await flush();
    expectBubble(button, "1");
  });

  it.each(listeners)(
    "still loads when %s fails and retries the listener on remount",
    async (listener) => {
      const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
      api[listener].mockRejectedValueOnce(new Error("offline"));
      let button = mount();
      await flush();
      expect(warn).toHaveBeenCalledOnce();
      expectBubble(button, "1");
      expect(api.onChanged).toHaveBeenCalledTimes(1);
      expect(api.onConnected).toHaveBeenCalledTimes(1);
      dispose!();
      root.remove();
      button = mount();
      expectBubble(button, "?");
      await flush();
      expect(api[listener]).toHaveBeenCalledTimes(2);
      expectBubble(button, "1");
    },
  );

  it.each(listeners)(
    "releases late %s registration without reading after unmount",
    async (listener) => {
      const late = deferred<() => void>();
      const stop = vi.fn();
      api[listener].mockReturnValueOnce(late.promise);
      mount();
      await flush();
      expect(api.status).not.toHaveBeenCalled();
      dispose!();
      dispose = null;
      late.resolve(stop);
      await flush();
      expect(stop).toHaveBeenCalledOnce();
      expect(api.status).not.toHaveBeenCalled();
    },
  );

  it("drops stale totals and refreshes blocking and zero on archive events", async () => {
    const stale = deferred<QuestionBoardStatus>();
    const fresh = deferred<QuestionBoardStatus>();
    const button = mount();
    await flush();
    api.status.mockReturnValueOnce(stale.promise).mockReturnValueOnce(fresh.promise);
    emit({ openCount: 99 });
    archive();
    archive();
    expect(api.status).toHaveBeenCalledTimes(2);
    stale.resolve(blocking);
    await flush();
    expectBubble(button, "1");
    expect(api.status).toHaveBeenCalledTimes(3);
    fresh.resolve({ openCount: 0, rooms: [] });
    await flush();
    expectBubble(button, "?");
    api.status.mockResolvedValueOnce(blocking);
    archive();
    await flush();
    expectBubble(button, "2", true);
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    api.status.mockRejectedValueOnce(new Error("offline"));
    archive();
    await flush();
    expect(warn).toHaveBeenCalledOnce();
    expectBubble(button, "2", true);
    expect(api.onArchive).toHaveBeenCalledOnce();
  });

  it("ignores reads and callbacks from an old mount", async () => {
    const old = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(old.promise);
    mount();
    await flush();
    const staleChange = emit;
    const staleConnect = connected;
    const staleArchive = archive;
    emit({ openCount: 99 });
    dispose!();
    root.remove();
    const button = mount();
    await flush();
    old.resolve(blocking);
    staleChange({ openCount: 99 });
    staleConnect();
    staleArchive();
    await flush();
    expect(api.status).toHaveBeenCalledTimes(2);
    expectBubble(button, "1");
  });

  it("unsubscribes once and ignores late reads, pending work and late events", async () => {
    const first = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(first.promise);
    const button = mount();
    await flush();
    emit({ openCount: 2 });
    expect(unlisten).not.toHaveBeenCalled();
    dispose!();
    dispose = null;
    first.resolve(normal);
    emit({ openCount: 1 });
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(disconnect).toHaveBeenCalledTimes(1);
    expect(stopArchive).toHaveBeenCalledOnce();
    expect(api.status).toHaveBeenCalledTimes(1);
    expectBubble(button, "?");
  });
});
