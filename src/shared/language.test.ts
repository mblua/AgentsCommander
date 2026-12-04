// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type Handler = (event: { payload: unknown }) => void;

const mocks = vi.hoisted(() => ({
  isTauri: true,
  listen: vi.fn<(name: string, handler: Handler) => Promise<() => void>>(),
  emit: vi.fn<(name: string, payload: unknown) => Promise<void>>(),
  currentWindow: vi.fn<() => { label: string }>(),
}));
vi.mock("./platform", () => ({
  get isTauri() {
    return mocks.isTauri;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen, emit: mocks.emit }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: mocks.currentWindow,
}));

const KEY = "agentscommander.language";
const EVENT = "language_changed";
// Node 25+ leaves its own `localStorage` undefined, and the safe reader would hide that.
const storage = (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage;
const storagePrototype = Object.getPrototypeOf(storage) as Storage;
const addWindowListener = window.addEventListener.bind(window);
let storageListeners: EventListenerOrEventListenerObject[] = [];

function deferred<Value>() {
  let resolve!: (value: Value) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<Value>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

async function flushPromises(): Promise<void> {
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
}

async function loadLanguage(label = "main") {
  vi.resetModules();
  mocks.currentWindow.mockReturnValue({ label });
  return import("./language");
}

function lastHandler(name = EVENT): Handler {
  const call = mocks.listen.mock.calls.filter(([registered]) => registered === name).at(-1);
  if (!call) throw new Error(`No listener for ${name}`);
  return call[1];
}

function sendStorageEvent(key: string | null): void {
  window.dispatchEvent(new StorageEvent("storage", { key }));
}

beforeEach(() => {
  vi.stubGlobal("localStorage", storage);
  storage.clear();
  storageListeners = [];
  mocks.isTauri = true;
  mocks.listen.mockReset().mockResolvedValue(() => undefined);
  mocks.emit.mockReset().mockResolvedValue(undefined);
  mocks.currentWindow.mockReset();
  vi.spyOn(window, "addEventListener").mockImplementation(
    (
      type: string,
      listener: EventListenerOrEventListenerObject,
      options?: boolean | AddEventListenerOptions,
    ) => {
      if (type === "storage") storageListeners.push(listener);
      addWindowListener(type, listener, options);
    },
  );
});

afterEach(() => {
  for (const listener of storageListeners) window.removeEventListener("storage", listener);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  storage.clear();
});

describe("language", () => {
  it("Start: the saved language is active before startLanguage is awaited", async () => {
    storage.setItem(KEY, "es");
    const listening = deferred<() => void>();
    mocks.listen.mockReturnValue(listening.promise);
    const { language, startLanguage } = await loadLanguage();

    const starting = startLanguage();
    expect(language()).toBe("es");

    listening.resolve(() => undefined);
    await starting;
  });

  it.each<[string, () => void]>([
    ["a missing value", () => undefined],
    ["fr", () => storage.setItem(KEY, "fr")],
    ["toString", () => storage.setItem(KEY, "toString")],
    [
      "a throwing getItem",
      () => {
        storage.setItem(KEY, "es");
        vi.spyOn(storagePrototype, "getItem").mockImplementation(() => {
          throw new Error("read blocked");
        });
      },
    ],
    [
      "a throwing localStorage getter",
      () => {
        storage.setItem(KEY, "es");
        Object.defineProperty(globalThis, "localStorage", {
          configurable: true,
          get: () => {
            throw new Error("storage blocked");
          },
        });
      },
    ],
  ])("Start: %s gives English and writes nothing", async (_name, arrange) => {
    arrange();
    const setItem = vi.spyOn(storagePrototype, "setItem");
    const { language, startLanguage } = await loadLanguage();

    await expect(startLanguage()).resolves.toBeUndefined();

    expect(language()).toBe("en");
    expect(setItem).not.toHaveBeenCalled();
  });

  it("Start once: two calls add one listener of each kind", async () => {
    const { startLanguage } = await loadLanguage();
    await Promise.all([startLanguage(), startLanguage()]);

    expect(mocks.listen).toHaveBeenCalledTimes(1);
    expect(storageListeners).toHaveLength(1);
  });

  it("Save: writes, applies and sends an event that other windows accept", async () => {
    const sender = await loadLanguage("main");
    expect(sender.setLanguage("es")).toBe(true);
    expect(storage.getItem(KEY)).toBe("es");
    expect(sender.language()).toBe("es");
    await flushPromises();

    expect(mocks.emit).toHaveBeenCalledTimes(1);
    const [name, payload] = mocks.emit.mock.calls[0];
    expect(name).toBe("language_changed");
    expect(payload).toStrictEqual({ code: "es", sender: "main" });

    storage.clear();
    const other = await loadLanguage("terminal-1");
    await other.startLanguage();
    expect(other.language()).toBe("en");
    lastHandler(name)({ payload });
    expect(other.language()).toBe("es");

    mocks.listen.mockClear();
    const same = await loadLanguage("main");
    await same.startLanguage();
    lastHandler(name)({ payload });
    expect(same.language()).toBe("en");
  });

  it("Save: a failed write changes and sends nothing", async () => {
    storage.setItem(KEY, "es");
    const { language, setLanguage, startLanguage } = await loadLanguage();
    await startLanguage();
    const failure = new Error("write blocked");
    vi.spyOn(storagePrototype, "setItem").mockImplementation(() => {
      throw failure;
    });
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);

    expect(setLanguage("en")).toBe(false);
    await flushPromises();

    expect(language()).toBe("es");
    expect(storage.getItem(KEY)).toBe("es");
    expect(mocks.emit).not.toHaveBeenCalled();
    expect(logged).toHaveBeenCalledWith("[language] save failed", failure);
  });

  it("Browser: follows storage events and never calls Tauri", async () => {
    mocks.isTauri = false;
    const { language, setLanguage, startLanguage } = await loadLanguage();
    await startLanguage();

    storage.setItem(KEY, "es");
    sendStorageEvent("another.key");
    expect(language()).toBe("en");
    sendStorageEvent(KEY);
    expect(language()).toBe("es");
    storage.removeItem(KEY);
    sendStorageEvent(KEY);
    expect(language()).toBe("en");

    storage.setItem(KEY, "es");
    sendStorageEvent(null);
    expect(language()).toBe("es");
    storage.clear();
    sendStorageEvent(null);
    expect(language()).toBe("en");

    expect(setLanguage("es")).toBe(true);
    await flushPromises();
    expect(language()).toBe("es");
    expect(storage.getItem(KEY)).toBe("es");
    expect(mocks.listen).not.toHaveBeenCalled();
    expect(mocks.emit).not.toHaveBeenCalled();
  });

  it("Missed event: the second read applies a change made while listen was pending", async () => {
    const listening = deferred<() => void>();
    mocks.listen.mockReturnValue(listening.promise);
    const { language, startLanguage } = await loadLanguage();
    const starting = startLanguage();
    storage.setItem(KEY, "es");
    expect(language()).toBe("en");

    listening.resolve(() => undefined);
    await starting;

    expect(language()).toBe("es");
  });

  it("Early event: the second read does not undo an event that already arrived", async () => {
    storage.setItem(KEY, "en");
    const listening = deferred<() => void>();
    mocks.listen.mockReturnValue(listening.promise);
    const { language, startLanguage } = await loadLanguage("terminal-1");
    const starting = startLanguage();
    lastHandler()({ payload: { code: "es", sender: "main" } });
    expect(language()).toBe("es");

    listening.resolve(() => undefined);
    await starting;

    expect(storage.getItem(KEY)).toBe("en");
    expect(language()).toBe("es");
  });

  it("Late storage event: a storage event alone applies on desktop", async () => {
    storage.setItem(KEY, "en");
    const { language, startLanguage } = await loadLanguage("terminal-1");
    await startLanguage();
    expect(language()).toBe("en");

    storage.setItem(KEY, "es");
    sendStorageEvent(KEY);

    expect(language()).toBe("es");
  });

  it("Tauri event alone: applies on desktop, and an unknown code gives English", async () => {
    storage.setItem(KEY, "en");
    const { language, startLanguage } = await loadLanguage("terminal-1");
    await startLanguage();

    lastHandler()({ payload: { code: "es", sender: "main" } });
    expect(language()).toBe("es");
    lastHandler()({ payload: { code: "fr", sender: "main" } });
    expect(language()).toBe("en");
  });

  it("Own echo: an earlier choice does not undo a newer one", async () => {
    const { language, setLanguage, startLanguage } = await loadLanguage("main");
    await startLanguage();
    setLanguage("es");
    setLanguage("en");
    await flushPromises();

    lastHandler()({ payload: mocks.emit.mock.calls[0][1] });

    expect(language()).toBe("en");
  });

  it("Order and failure: the second event waits, and is sent after the first fails", async () => {
    const firstEmit = deferred<void>();
    mocks.emit.mockReturnValueOnce(firstEmit.promise);
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { language, setLanguage } = await loadLanguage();

    setLanguage("es");
    setLanguage("en");
    await flushPromises();
    expect(mocks.emit.mock.calls).toEqual([[EVENT, { code: "es", sender: "main" }]]);

    const failure = new Error("emit failed");
    firstEmit.reject(failure);
    await flushPromises();

    expect(logged).toHaveBeenCalledWith("[language] announcement failed", failure);
    expect(mocks.emit.mock.calls).toEqual([
      [EVENT, { code: "es", sender: "main" }],
      [EVENT, { code: "en", sender: "main" }],
    ]);
    expect(language()).toBe("en");
    expect(storage.getItem(KEY)).toBe("en");
  });

  it.each<[string, (failure: Error) => void]>([
    ["listen rejects", (failure) => mocks.listen.mockRejectedValue(failure)],
    [
      "listen throws",
      (failure) =>
        mocks.listen.mockImplementation(() => {
          throw failure;
        }),
    ],
    [
      "the window label throws",
      (failure) =>
        mocks.currentWindow.mockImplementation(() => {
          throw failure;
        }),
    ],
  ])("Listener failure: %s and the saved language stays active", async (_name, arrange) => {
    storage.setItem(KEY, "es");
    const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { language, startLanguage } = await loadLanguage();
    const failure = new Error("no listener");
    arrange(failure);

    await expect(startLanguage()).resolves.toBeUndefined();

    expect(language()).toBe("es");
    expect(logged).toHaveBeenCalledWith("[language] listener failed", failure);
  });
});
