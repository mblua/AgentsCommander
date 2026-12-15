// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { QuestionBoardChanged, QuestionBoardStatus } from "../../shared/question-board";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  open: vi.fn(),
  onChanged: vi.fn(),
  onConnected: vi.fn(),
}));
vi.mock("../../shared/question-board", () => ({ QuestionBoardAPI: api }));

import QuestionBoardRow from "./QuestionBoardRow";

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
const status = (openCount: number): QuestionBoardStatus => ({ openCount, rooms: [] });

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

let emit: (s: QuestionBoardChanged) => void;
let connected: () => void;
let disconnect: ReturnType<typeof vi.fn>;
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
  disconnect = vi.fn();
  unlisten = vi.fn();
  api.status.mockReset().mockResolvedValue(status(3));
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
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("QuestionBoardRow", () => {
  it("keeps the global count yellow even with blocking questions", async () => {
    api.status.mockResolvedValue({
      openCount: 3,
      rooms: [{ roomKey: "room", count: 3, blocking: true }],
    });
    mount();
    await flush();
    expect(pill()?.className).toBe("question-board-count");
    expect(row().textContent).toContain("Questions");
    expect(pill()?.textContent).toBe("3");
  });

  it("updates on an emitted change and hides the pill at 0", async () => {
    mount();
    await flush();
    api.status.mockResolvedValue(status(5));
    emit({ openCount: 9 });
    await flush();
    expect(pill()?.textContent).toBe("5");
    api.status.mockResolvedValue(status(0));
    emit({ openCount: 9 });
    await flush();
    expect(pill()).toBeNull();
  });

  it("renders no pill when the count is 0", async () => {
    api.status.mockResolvedValue(status(0));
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
    await vi.advanceTimersByTimeAsync(0);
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

  it("discards an invalidated initial read and coalesces a burst", async () => {
    const first = deferred<QuestionBoardStatus>();
    const next = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(first.promise).mockReturnValueOnce(next.promise);
    mount();
    await flush();
    emit({ openCount: 3 });
    connected();
    emit({ openCount: 3 });
    expect(api.status).toHaveBeenCalledTimes(1);
    first.resolve(status(7));
    await flush();
    expect(pill()).toBeNull();
    expect(api.status).toHaveBeenCalledTimes(2);
    next.resolve(status(1));
    await flush();
    expect(pill()?.textContent).toBe("1");
    expect(api.status).toHaveBeenCalledTimes(2);
  });

  it("keeps the last good value on failure and refreshes on reconnect alone", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    mount();
    await flush();
    api.status.mockRejectedValueOnce(new Error("WS closed"));
    emit({ openCount: 8 });
    await flush();
    expect(warn).toHaveBeenCalledOnce();
    expect(pill()?.textContent).toBe("3");
    api.status.mockResolvedValue(status(1));
    connected();
    await flush();
    expect(pill()?.textContent).toBe("1");
    expect(api.onChanged).toHaveBeenCalledTimes(1);
    expect(api.onConnected).toHaveBeenCalledTimes(1);
  });

  it("never publishes a legacy total and retries on the next change", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    api.status.mockResolvedValueOnce({ openCount: 42 });
    mount();
    await flush();
    expect(warn).toHaveBeenCalledOnce();
    expect(pill()).toBeNull();
    emit({ openCount: 42 });
    await flush();
    expect(pill()?.textContent).toBe("3");
  });

  it.each<"onChanged" | "onConnected">(["onChanged", "onConnected"])(
    "still loads when %s fails and retries the listener on remount",
    async (listener) => {
      const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
      api[listener].mockRejectedValueOnce(new Error("offline"));
      mount();
      await flush();
      expect(warn).toHaveBeenCalledOnce();
      expect(pill()?.textContent).toBe("3");
      expect(api.onChanged).toHaveBeenCalledTimes(1);
      expect(api.onConnected).toHaveBeenCalledTimes(1);
      dispose!();
      root.remove();
      mount();
      expect(pill()).toBeNull();
      await flush();
      expect(api[listener]).toHaveBeenCalledTimes(2);
      expect(pill()?.textContent).toBe("3");
    },
  );

  it("waits for subscription and releases late listeners after unmount", async () => {
    const late = deferred<() => void>();
    const stop = vi.fn();
    api.onChanged.mockReturnValueOnce(late.promise);
    mount();
    await flush();
    expect(api.status).not.toHaveBeenCalled();
    dispose!();
    root.remove();
    expect(disconnect).toHaveBeenCalledOnce();
    mount();
    late.resolve(stop);
    await flush();
    expect(stop).toHaveBeenCalledOnce();
    expect(api.status).toHaveBeenCalledTimes(1);
    expect(pill()?.textContent).toBe("3");
  });

  it("ignores reads and both callbacks from an old mount", async () => {
    const old = deferred<QuestionBoardStatus>();
    api.status.mockReturnValueOnce(old.promise);
    mount();
    await flush();
    const staleChange = emit;
    const staleConnect = connected;
    dispose!();
    root.remove();
    mount();
    await flush();
    old.resolve(status(99));
    staleChange({ openCount: 99 });
    staleConnect();
    await flush();
    expect(api.status).toHaveBeenCalledTimes(2);
    expect(pill()?.textContent).toBe("3");
  });

  it("unmount calls the onChanged unlisten", async () => {
    mount();
    await flush();
    expect(unlisten).not.toHaveBeenCalled();
    dispose!();
    dispose = null;
    expect(unlisten).toHaveBeenCalledTimes(1);
    expect(disconnect).toHaveBeenCalledTimes(1);
  });
});
