// @vitest-environment jsdom
import * as solid from "solid-js";
import * as web from "solid-js/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import { WindowAPI, __setTransportForTests } from "./ipc";
import { installMainPageDiagnostics } from "./main-window-diagnostics";
import { FakeTransport } from "./testing/fake-transport";
import {
  baseSettings, installBrowserDomStubs, resetUiStoresForTests, session,
} from "./testing/ui-harness";
import { WindowErrorBoundary } from "./window-error-boundary";
import Titlebar from "../sidebar/components/Titlebar";
import Sidebar from "../sidebar/App";
import Watchers from "../watchers/App";

const { createComponent } = solid;
const { render } = web;
const desktop = vi.hoisted(() => ({
  native: true,
  win: {
    label: "main",
    minimize: vi.fn(),
    maximize: vi.fn(),
    unmaximize: vi.fn(),
    isMaximized: vi.fn(),
    close: vi.fn(),
    destroy: vi.fn(),
    setFocus: vi.fn(),
    onCloseRequested: vi.fn(),
    onMoved: async () => () => {},
    onResized: async () => () => {},
  },
}));
vi.mock("./platform", () => ({
  get isTauri() { return desktop.native; },
  get isBrowser() { return !desktop.native; },
  isWindows: false,
  isQuestionsPage: false,
}));
vi.mock("@tauri-apps/api/event", () => ({ emit: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => desktop.win }));
vi.mock("../sidebar/components/ThemeButton", () => ({ default: () => null }));
vi.mock("../sidebar/components/WebServerMenu", () => ({ default: () => null }));
vi.mock("../sidebar/components/ZoomStepper", () => ({ default: () => null }));
vi.mock("../sidebar/components/ActionBar", () => ({ default: () => null }));
vi.mock("../sidebar/components/RootAgentBanner", () => ({ default: () => null }));
vi.mock("../sidebar/components/TemporaryRoomsPanel", () => ({ default: () => null }));
vi.mock("../sidebar/components/RoomGroupRail", () => ({ default: () => null }));
vi.mock("../sidebar/components/ProjectPanel", () => ({ default: () => null }));
vi.mock("../watchers/components/WatchersTitlebar", () => ({ default: () => null }));
vi.mock("./window-geometry", () => ({ initWindowGeometry: async () => () => {} }));
vi.mock("./zoom", () => ({ initZoom: async () => () => {} }));
// Pause unrelated project hydration after the sidebar registers its click listener.
vi.mock("./window-layout", () => ({ applyWindowLayout: () => new Promise(() => {}) }));

const atMs = 1_800_000_000_000;
const sink = vi.mocked(emit);
const { win } = desktop;
let fake: FakeTransport;
let root: HTMLDivElement;
let dispose: (() => void) | undefined;
let restoreTransport: () => void;
let restoreDom: () => void;

function target(label: string) {
  win.label = label;
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWebview: { label } } });
}

beforeEach(() => {
  desktop.native = true;
  target("main");
  restoreDom = installBrowserDomStubs();
  resetUiStoresForTests();
  fake = new FakeTransport();
  fake.resolve("get_settings", baseSettings({ raiseTerminalOnClick: true }));
  fake.resolve("get_instance_label", "");
  fake.resolve("screenshot_get_hotkey_status", { registered: true });
  fake.resolve("focus_main_window", undefined);
  restoreTransport = __setTransportForTests(fake);
  root = document.createElement("div");
  root.id = "root";
  document.body.append(root);
  sink.mockReset().mockResolvedValue(undefined);
  vi.spyOn(Date, "now").mockReturnValue(atMs);
});

afterEach(() => {
  dispose?.();
  dispose = undefined;
  root.remove();
  restoreTransport();
  restoreDom();
  resetUiStoresForTests();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

function expectCall(caller: string, action: string, next: number) {
  expect(sink.mock.calls).toStrictEqual([
    ["main-window-diagnostic", { label: "main", atMs, caller, action }],
  ]);
  expect(sink.mock.invocationCallOrder[0]).toBeLessThan(next);
}

function failSink(mode: string) {
  const error = new Error("diagnostic unavailable");
  if (mode === "throw") sink.mockImplementationOnce(() => { throw error; });
  if (mode === "reject") sink.mockRejectedValueOnce(error);
}

describe("Titlebar", () => {
  const actions = ["minimize", "maximize", "unmaximize", "close"] as const;
  async function clickAction(action: typeof actions[number]) {
    win.isMaximized.mockResolvedValue(action === "unmaximize");
    dispose = render(() => createComponent(Titlebar, {}), root);
    const button = action === "unmaximize" ? "Maximize" : action[0].toUpperCase() + action.slice(1);
    root.querySelector<HTMLButtonElement>(`button[title="${button}"]`)!.click();
    await vi.waitFor(() => expect(win[action]).toHaveBeenCalledOnce());
  }

  it.each(actions)("records %s before the plugin even if the bridge fails", async (action) => {
    failSink(action === "minimize" ? "throw" : "reject");
    await clickAction(action);
    expectCall("Titlebar", action, win[action].mock.invocationCallOrder[0]);
  });

  it.each(actions)("skips %s diagnostics for a secondary target", async (action) => {
    win.label = "resource-monitor";
    await clickAction(action);
    expect(sink).not.toHaveBeenCalled();
  });

  it("offers no native actions in a browser", () => {
    desktop.native = false;
    dispose = render(() => createComponent(Titlebar, {}), root);
    expect(root.querySelector('button[title="Minimize"]')).toBeNull();
    expect(sink).not.toHaveBeenCalled();
  });
});

describe("WindowErrorBoundary", () => {
  function crash() {
    vi.spyOn(console, "error").mockImplementation(() => {});
    dispose = render(() => createComponent(WindowErrorBoundary, {
      label: "main",
      get children(): never { throw new Error("broken render"); },
    }), root);
  }

  it.each(["main", "detached"])("checks the actual %s target on Exit", async (label) => {
    win.label = label;
    win.onCloseRequested.mockResolvedValue(() => {});
    failSink("throw");
    crash();
    await vi.waitFor(() => expect(win.onCloseRequested).toHaveBeenCalledOnce());
    win.onCloseRequested.mock.calls[0][0]({ preventDefault: vi.fn() });
    expect(sink).not.toHaveBeenCalled();
    Array.from(root.querySelectorAll("button")).find(b => b.textContent === "Exit")!.click();
    expect(win.destroy).toHaveBeenCalledOnce();
    if (label === "main") {
      expectCall("WindowErrorBoundary", "destroy", win.destroy.mock.invocationCallOrder[0]);
    } else {
      expect(sink).not.toHaveBeenCalled();
    }
  });

  it("does nothing when close arrives before a window is available", async () => {
    win.onCloseRequested.mockImplementationOnce((handler) => {
      handler({ preventDefault: vi.fn() });
      return new Promise(() => {});
    });
    crash();
    await vi.waitFor(() => expect(root.textContent).toContain("Exit"));
    Array.from(root.querySelectorAll("button")).find(b => b.textContent === "Exit")!.click();
    expect(win.destroy).not.toHaveBeenCalled();
    expect(sink).not.toHaveBeenCalled();
  });
});

describe.each(["focusMain", "ensureTerminal"] as const)("WindowAPI.%s", (alias) => {
  it.each(["throw", "reject"])("keeps the transport promise on diagnostic %s", async (mode) => {
    target("watchers");
    failSink(mode);
    const invoke = vi.spyOn(fake, "invoke");
    const error = new Error("focus failed");
    if (mode === "reject") fake.onInvoke("focus_main_window", () => { throw error; });
    const result = WindowAPI[alias]();
    expect(result).toBe(invoke.mock.results[0].value);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("focus_main_window", undefined);
    expectCall(`WindowAPI.${alias}`, "show", invoke.mock.invocationCallOrder[0]);
    if (mode === "reject") await expect(result).rejects.toBe(error);
    else await expect(result).resolves.toBeUndefined();
  });

  it("preserves the browser request without diagnostics", async () => {
    desktop.native = false;
    await WindowAPI[alias]();
    expect(fake.calls.map(call => call.cmd)).toEqual(["focus_main_window"]);
    expect(sink).not.toHaveBeenCalled();
  });
});

it("raises main once for an eligible nonembedded sidebar click", async () => {
  const added = vi.spyOn(document, "addEventListener");
  const focus = vi.fn();
  fake.onInvoke("focus_main_window", focus);
  dispose = render(() => createComponent(Sidebar, { embedded: false }), root);
  await vi.waitFor(() => expect(added).toHaveBeenCalledWith("mousedown", expect.any(Function)));
  const press = () => new MouseEvent("mousedown", { bubbles: true });
  root.querySelector("button")!.dispatchEvent(press());
  expect(sink).not.toHaveBeenCalled();
  root.querySelector(".sidebar-body")!.dispatchEvent(press());
  await vi.waitFor(() => expect(win.setFocus).toHaveBeenCalledOnce());
  expect(focus).toHaveBeenCalledOnce();
  expectCall("WindowAPI.focusMain", "show", focus.mock.invocationCallOrder[0]);
});

it.each([true, false])("opens watcher settings after focus settles (success=%s)", async (ok) => {
  target("watchers");
  fake.resolve("list_sessions", [session({ id: "s1", agentId: "a1" })]);
  fake.resolve("get_watchers_scope", null);
  fake.resolve("get_watcher_activity", {
    matches: [], lastSeq: 0, truncated: false, possiblyMissedFrames: 0,
    warmedUp: true, activeWatchers: [],
  });
  let finish!: () => void;
  const request = new Promise<void>((resolve, reject) => {
    finish = ok ? resolve : () => reject(new Error("focus failed"));
  });
  const focus = vi.fn(() => request);
  fake.onInvoke("focus_main_window", focus);
  if (!ok) vi.spyOn(console, "error").mockImplementation(() => {});
  dispose = render(() => createComponent(Watchers, { initialSessionId: "s1" }), root);
  const configure = () =>
    root.querySelector<HTMLButtonElement>('[data-ac-testid="watchers.configure"]');
  await vi.waitFor(() => expect(configure()).toBeTruthy());
  configure()!.click();
  expect(focus).toHaveBeenCalledOnce();
  expectCall("WindowAPI.focusMain", "show", focus.mock.invocationCallOrder[0]);
  expect(fake.callsFor("broadcast_event")).toHaveLength(0);
  finish();
  await vi.waitFor(() => expect(fake.callsFor("broadcast_event")).toEqual([
    { cmd: "broadcast_event", args: { event: "open_settings", payload: { section: "watchers" } } },
  ]));
});

vi.mock("./console-capture", () => ({ isDebugEnabled: () => false }));
vi.mock("./language", async (original) => ({
  ...await original<typeof import("./language")>(), startLanguage: vi.fn(),
}));
vi.mock("./automation-bridge", () => ({ initAutomationBridge: vi.fn() }));
vi.mock("./log-level", () => ({ initLogLevelForWindow: vi.fn() }));
vi.mock("../main/App", () => ({ default: () => null }));
vi.mock("../browser/App", () => ({ default: () => null }));
vi.mock("../terminal/App", () => ({ default: () => null }));
vi.mock("../resource-monitor/App", () => ({ default: () => null }));
vi.mock("../spec-board/App", () => ({ default: () => null }));
vi.mock("../screenshot-overlay/App", () => ({ default: () => null }));
vi.mock("../questions/App", () => ({ default: () => null }));

describe("main bootstrap", () => {
  async function boot() {
    // Re-run the entry point with the same Solid owner for render and onCleanup.
    vi.resetModules();
    vi.doMock("../watchers/App", () => ({ default: () => null }));
    vi.doMock("solid-js", () => solid);
    vi.doMock("solid-js/web", () => ({
      ...web,
      render: (...args: Parameters<typeof render>) => {
        dispose = render(...args);
        return dispose;
      },
    }));
    const ipc = await import("./ipc");
    restoreTransport();
    restoreTransport = ipc.__setTransportForTests(fake);
    fake.resolve("ipc_blackbox_report", []);
    const disabled = vi.fn(() => false);
    fake.onInvoke("ipc_blackbox_enabled", disabled);
    const addWindow = vi.spyOn(window, "addEventListener");
    const addDocument = vi.spyOn(document, "addEventListener");
    await import("../main");
    expect(disabled).toHaveBeenCalledOnce();
    expect(sink).not.toHaveBeenCalled();
    return { addWindow, addDocument, disabled };
  }

  afterEach(() => {
    vi.doUnmock("../watchers/App");
    vi.doUnmock("solid-js/web");
    vi.doUnmock("solid-js");
  });

  const hide = () => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true }));
  const change = () => document.dispatchEvent(new Event("visibilitychange"));

  it("sends pagehide synchronously before suspension and survives bfcache", async () => {
    const { addWindow, disabled } = await boot();
    const index = addWindow.mock.calls.findIndex(([name]) => name === "pagehide");
    expect(addWindow.mock.invocationCallOrder[index]).toBeLessThan(
      disabled.mock.invocationCallOrder[0],
    );
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    vi.mocked(Date.now).mockReturnValue(atMs + 5);
    failSink("throw");
    hide();
    expect(sink.mock.calls).toStrictEqual([["main-window-diagnostic", {
      label: "main", caller: "MainPage", action: "pagehide", atMs: atMs + 5, state: "hidden",
    }]]);
    window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
    hide();
    expect(sink).toHaveBeenCalledTimes(2);
    dispose!();
    hide();
    expect(sink).toHaveBeenCalledTimes(2);
  });

  it("sends visibilitychange once with live state and callback time", async () => {
    const { addDocument, disabled } = await boot();
    const index = addDocument.mock.calls.findIndex(([name]) => name === "visibilitychange");
    expect(addDocument.mock.invocationCallOrder[index]).toBeLessThan(
      disabled.mock.invocationCallOrder[0],
    );
    const { installMainPageDiagnostics: reinstall } = await import("./main-window-diagnostics");
    reinstall();
    const state = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    failSink("reject");
    change();
    expect(sink.mock.calls).toStrictEqual([["main-window-diagnostic", {
      label: "main", caller: "MainPage", action: "visibilitychange", atMs, state: "hidden",
    }]]);
    state.mockReturnValue("visible");
    vi.mocked(Date.now).mockReturnValue(atMs + 42);
    change();
    expect(sink).toHaveBeenCalledTimes(2);
    expect(sink.mock.calls[1]).toStrictEqual(["main-window-diagnostic", {
      label: "main", caller: "MainPage", action: "visibilitychange", atMs: atMs + 42,
      state: "visible",
    }]);
    dispose!();
    change();
    expect(sink).toHaveBeenCalledTimes(2);
  });

  it.each(["watchers", "browser"])("ignores the %s page", async (label) => {
    if (label === "browser") desktop.native = false;
    else target(label);
    const { addWindow, addDocument } = await boot();
    expect(addWindow.mock.calls.map(([name]) => name)).not.toContain("pagehide");
    expect(addDocument.mock.calls.map(([name]) => name)).not.toContain("visibilitychange");
    change();
    hide();
    expect(sink).not.toHaveBeenCalled();
  });

  it("does not duplicate either listener or dispose a newer installation", () => {
    const first = installMainPageDiagnostics()!;
    expect(installMainPageDiagnostics()).toBe(first);
    hide();
    change();
    expect(sink).toHaveBeenCalledTimes(2);
    first();
    const second = installMainPageDiagnostics()!;
    first();
    hide();
    change();
    expect(sink).toHaveBeenCalledTimes(4);
    second();
    hide();
    change();
    expect(sink).toHaveBeenCalledTimes(4);
  });
});
