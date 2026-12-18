// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// Both platforms are explicit: the seam flips the platform per test.
const platform = vi.hoisted(() => ({ tauri: true }));
vi.mock("../../shared/platform", () => ({
  get isTauri() { return platform.tauri; },
  get isBrowser() { return !platform.tauri; },
  isWindows: false,
}));

import type { AppSettings } from "../../shared/types";
import ActionBar from "./ActionBar";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  installBrowserDomStubs,
  registerCompactHostForTests,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import {
  __disposeSettingsSubscriptionsForTests,
  settingsStore,
} from "../../shared/stores/settings";
import { setSidebarCompactMode } from "../../shared/sidebar-compact";
import * as zoom from "../../shared/zoom";
import ZoomStepper from "./ZoomStepper";
import {
  __resetCentralViewStoreForTests,
  centralViewStore,
  type CentralView,
} from "../../main/stores/centralView";

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: { getByLabel: vi.fn(async () => null) },
}));

const NAME = "Context history and Resource Monitor";
const CTX = "actionBar.contextHistory";
const MONITOR = "actionBar.views.resourceMonitor";
const HOME = '[data-ac-testid="actionBar.home"]';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

function settings(overrides: Partial<AppSettings>, omitEnabled = false): AppSettings {
  const value = baseSettings(overrides);
  if (omitEnabled) delete value.contextHistoryEnabled;
  return value;
}

function setup(value: AppSettings): FakeTransport {
  const fake = new FakeTransport();
  fake.resolve("get_settings", value);
  fake.resolve("get_resource_snapshot", null);
  fake.resolve("question_board_status", { openCount: 0, hasBlocking: false, rooms: [] });
  fake.resolve("set_main_resource_monitor_attached", undefined);
  return fake;
}

function button(id: string) {
  const node = document.querySelector<HTMLButtonElement>(`button[data-ac-testid="${id}"]`);
  if (!node) throw new Error(`Missing button ${id}`);
  return node;
}

const trigger = () => button("actionBar.resourceMonitor");
const menu = () => document.querySelector('[data-ac-testid="actionBar.views"]');

function expectClosed(view: CentralView) {
  expect(centralViewStore.view).toBe(view);
  expect(trigger().getAttribute("aria-expanded")).toBe("false");
  expect(trigger().hasAttribute("aria-controls")).toBe(false);
  expect(menu()).toBeNull();
  expect(document.querySelector(`[data-ac-testid="${CTX}"]`)).toBeNull();
}

function expectItems(view: CentralView) {
  expect(centralViewStore.view).toBe(view);
  expect(trigger().getAttribute("aria-expanded")).toBe("true");
  expect(trigger().classList.contains("active"))
    .toBe(view === "contextHistory" || view === "resourceMonitor");
  const popup = menu()!;
  expect(popup.getAttribute("role")).toBe("menu");
  expect(popup.getAttribute("aria-label")).toBe(NAME);
  expect(popup.id).toBeTruthy();
  expect(document.getElementById(trigger().getAttribute("aria-controls")!)).toBe(popup);
  const items = popup.querySelectorAll('[role="menuitemcheckbox"]');
  expect(Array.from(items, item => item.getAttribute("data-ac-testid"))).toEqual([CTX, MONITOR]);
  expect(popup.querySelectorAll("button")).toHaveLength(2);
  for (const [id, label, checked] of [
    [CTX, "Context history", view === "contextHistory"],
    [MONITOR, "Resource Monitor", view === "resourceMonitor"],
  ] as const) {
    const item = button(id);
    expect(item.tabIndex).toBe(-1);
    expect(item.getAttribute("aria-checked")).toBe(String(checked));
    expect(item.textContent?.trim()).toBe(label + (checked ? "✓ Showing" : ""));
    const marks = item.querySelectorAll<HTMLElement>('[aria-hidden="true"]');
    expect(marks).toHaveLength(checked ? 1 : 0);
    if (checked) {
      expect(marks[0].textContent).toBe("✓ Showing");
      expect(marks[0].hidden).toBe(false);
    }
  }
  expect(button(CTX).dataset.acState).toBe(view === "contextHistory" ? "visible" : "hidden");
}

function open(view: CentralView = "terminal") {
  expectClosed(view);
  expect(trigger().getAttribute("aria-label")).toBe(NAME);
  expect(trigger().getAttribute("aria-haspopup")).toBe("menu");
  expect(trigger().hasAttribute("aria-pressed")).toBe(false);
  trigger().click();
  expectItems(view);
  expect(document.activeElement).toBe(button(CTX));
}

function expectDirect(active = false) {
  const direct = trigger();
  expect(direct.querySelector(".resource-monitor-glyph")?.textContent).toBe("▦");
  expect(direct.title).toBe("Resource Monitor status unknown");
  expect(direct.getAttribute("aria-label")).toBe(direct.title);
  expect(direct.getAttribute("aria-pressed")).toBe(String(active));
  expect(direct.classList.contains("active")).toBe(active);
  expect(direct.querySelector("svg")).toBeNull();
  for (const name of ["aria-expanded", "aria-haspopup", "aria-controls"]) {
    expect(direct.hasAttribute(name)).toBe(false);
  }
  expect(menu()).toBeNull();
  expect(document.querySelector(`[data-ac-testid="${CTX}"]`)).toBeNull();
}

function exerciseDirect() {
  expectDirect();
  trigger().click();
  expect(centralViewStore.view).toBe("resourceMonitor");
  expectDirect(true);
  trigger().click();
  expect(centralViewStore.view).toBe("terminal");
  expectDirect();
}

function keydown(key: string, shiftKey = false) {
  const event = new KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true });
  document.activeElement!.dispatchEvent(event);
  return event;
}

function pointer(target: Element, type: "pointerdown" | "pointerup") {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0 });
  target.dispatchEvent(Object.assign(event, { isPrimary: true }));
  expect(event.defaultPrevented).toBe(false);
}

describe("ActionBar central views", () => {
  let cleanupDom: () => void;
  let cleanup: (() => void) | undefined;

  beforeEach(() => {
    platform.tauri = true;
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    __resetCentralViewStoreForTests();
    __disposeSettingsSubscriptionsForTests();
  });

  function dispose() {
    cleanup?.();
    cleanup = undefined;
  }

  afterEach(() => {
    dispose();
    cleanupDom();
    resetUiStoresForTests();
    __resetCentralViewStoreForTests();
    __disposeSettingsSubscriptionsForTests();
    vi.restoreAllMocks();
  });

  async function render(
    fake = setup(settings({ contextHistoryEnabled: true })),
    withZoom = false,
  ) {
    const rendered = renderWithFakeTransport(() => (
      <div tabindex="-1">
        <ActionBar />
        {withZoom && <ZoomStepper />}
        <button type="button" data-ac-testid="outside">Outside</button>
      </div>
    ), fake);
    cleanup = rendered.cleanup;
    await waitFor(() => expect(rendered.root.querySelector(HOME)).toBeTruthy());
    return fake;
  }

  it("toggles each real view exactly once and persists only attachment changes", async () => {
    const fake = await render();
    await settingsStore.load();
    open();
    expect(fake.callsFor("set_main_resource_monitor_attached")).toHaveLength(0);
    for (const [id, view] of [
      [CTX, "contextHistory"], [MONITOR, "resourceMonitor"], [CTX, "contextHistory"],
      [CTX, "terminal"], [MONITOR, "resourceMonitor"], [MONITOR, "terminal"],
    ] as const) {
      pointer(button(id), "pointerup");
      expect(menu()).not.toBeNull();
      button(id).click();
      expectClosed(view);
      expect(document.activeElement).toBe(trigger());
      open(view);
    }
    const writes = fake.callsFor("set_main_resource_monitor_attached");
    expect(writes.map(call => call.args.value)).toEqual([true, false, true, false]);
  });

  it("updates the two checks and visible marks in place for external view changes", async () => {
    await render();
    await settingsStore.load();
    open();
    const popup = menu();
    centralViewStore.showContextHistory();
    expectItems("contextHistory");
    centralViewStore.showResourceMonitor();
    expectItems("resourceMonitor");
    centralViewStore.showBrowser();
    expectItems("browser");
    centralViewStore.showContextHistory();
    expectItems("contextHistory");
    centralViewStore.showTerminal();
    expectItems("terminal");
    expect(menu()).toBe(popup);
  });

  it("wraps focus, handles Home and End, consumes Escape and allows native Tab", async () => {
    await render();
    await settingsStore.load();
    open();
    for (const [key, id] of [
      ["ArrowDown", MONITOR], ["ArrowDown", CTX], ["ArrowUp", MONITOR], ["ArrowUp", CTX],
      ["End", MONITOR], ["Home", CTX],
    ]) {
      expect(keydown(key).defaultPrevented).toBe(true);
      expect(document.activeElement).toBe(button(id));
    }
    const bubble = vi.fn();
    window.addEventListener("keydown", bubble);
    try {
      expect(keydown("Escape").defaultPrevented).toBe(true);
      expect(bubble).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener("keydown", bubble);
    }
    expectClosed("terminal");
    expect(document.activeElement).toBe(trigger());
    for (const shift of [false, true]) {
      open();
      expect(keydown("Tab", shift).defaultPrevented).toBe(false);
      expectClosed("terminal");
      expect(document.activeElement).toBe(trigger());
    }
  });

  it("dismisses on a second trigger or an outside click without swallowing it", async () => {
    await render();
    await settingsStore.load();
    open();
    trigger().click();
    expectClosed("terminal");
    expect(document.activeElement).toBe(trigger());
    open();
    const outside = button("outside");
    const action = vi.fn();
    outside.addEventListener("click", action);
    outside.focus();
    expect(keydown("ArrowDown").defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(outside);
    outside.click();
    expect(action).toHaveBeenCalledOnce();
    expectClosed("terminal");
    expect(document.activeElement).toBe(trigger());
  });

  it("dismisses on disabled Zoom out release and allows exactly one Zoom in click", async () => {
    vi.spyOn(zoom, "getZoomState").mockReturnValue({ zoom: 0.5, windowType: "main" });
    const request = vi.spyOn(zoom, "setUiZoom").mockResolvedValue(undefined);
    await render(undefined, true);
    await settingsStore.load();
    const out = button("titlebar.zoom.out");
    const increase = button("titlebar.zoom.in");
    expect(out.disabled).toBe(true);
    expect(increase.disabled).toBe(false);
    open();
    const ancestor = out.closest<HTMLElement>('[tabindex="-1"]')!;
    pointer(out, "pointerdown");
    ancestor.focus();
    expect(document.activeElement).toBe(ancestor);
    expectItems("terminal");
    pointer(out, "pointerup");
    expectClosed("terminal");
    expect(document.activeElement).toBe(trigger());
    expect(document.querySelector('[data-ac-testid="titlebar.zoom.value"]')?.textContent)
      .toBe("50%");
    expect(request).not.toHaveBeenCalled();
    open();
    const focus = vi.spyOn(trigger(), "focus");
    pointer(increase, "pointerdown");
    increase.focus();
    expect(document.activeElement).toBe(increase);
    expectItems("terminal");
    pointer(increase, "pointerup");
    expectClosed("terminal");
    increase.click();
    expectClosed("terminal");
    expect(request).toHaveBeenCalledExactlyOnceWith(0.6);
    expect(focus).toHaveBeenCalledOnce();
    expect(document.activeElement).toBe(trigger());
  });

  it.each(["close", "dispose"])("removes open listeners on %s", async (end) => {
    await render();
    await settingsStore.load();
    const outside = button("outside");
    const original = trigger();
    const focus = vi.spyOn(original, "focus");
    const add = vi.spyOn(document, "addEventListener");
    const remove = vi.spyOn(document, "removeEventListener");
    const windowAdd = vi.spyOn(window, "addEventListener");
    const windowRemove = vi.spyOn(window, "removeEventListener");
    open();
    if (end === "close") trigger().click();
    else dispose();
    for (const name of ["keydown", "pointerup", "click"]) {
      const entry = add.mock.calls.find(([type, , capture]) => name === type && capture === true);
      expect(entry).toBeDefined();
      expect(remove).toHaveBeenCalledWith(name, entry![1], true);
    }
    const blur = windowAdd.mock.calls.find(([name]) => name === "blur");
    expect(blur).toBeDefined();
    expect(blur![2]).toBeFalsy();
    expect(windowRemove).toHaveBeenCalledWith(...blur!);
    dispose();
    focus.mockClear();
    pointer(document.body, "pointerup");
    expect(keydown("Escape").defaultPrevented).toBe(false);
    expect(focus).not.toHaveBeenCalled();
    expect(outside.isConnected).toBe(false);
    expect(centralViewStore.view).toBe("terminal");
  });

  it("returns from WWW once without stealing page focus or a later control's focus", async () => {
    await render();
    await settingsStore.load();
    centralViewStore.showBrowser();
    open("browser");
    keydown("ArrowDown");
    expect(document.activeElement).toBe(button(MONITOR));
    expectItems("browser");
    const focus = vi.spyOn(trigger(), "focus");
    window.dispatchEvent(new Event("blur"));
    expectClosed("browser");
    expect(focus).not.toHaveBeenCalled();
    expect(document.activeElement).not.toBe(trigger());
    window.dispatchEvent(new Event("focus"));
    expect(document.activeElement).toBe(trigger());
    expectClosed("browser");
    button("outside").focus();
    window.dispatchEvent(new Event("focus"));
    expect(document.activeElement).toBe(button("outside"));
    expect(focus).toHaveBeenCalledOnce();
    open("browser");
    window.dispatchEvent(new Event("blur"));
    button("outside").focus();
    window.dispatchEvent(new Event("focus"));
    expect(document.activeElement).toBe(button("outside"));
    expect(focus).toHaveBeenCalledOnce();
  });

  it.each(["dispose", "compact", "disable", "reopen"])(
    "cancels a pending return on %s", async (reason) => {
      const fake = await render();
      await settingsStore.load();
      open();
      const focus = vi.spyOn(trigger(), "focus");
      const add = vi.spyOn(window, "addEventListener");
      const remove = vi.spyOn(window, "removeEventListener");
      window.dispatchEvent(new Event("blur"));
      expectClosed("terminal");
      const entry = add.mock.calls.find(([name]) => name === "focus");
      expect(entry).toBeDefined();
      expect(entry![2]).toBeFalsy();
      if (reason === "dispose") dispose();
      if (reason === "compact") {
        registerCompactHostForTests();
        setSidebarCompactMode(true);
      }
      if (reason === "disable") {
        fake.resolve("get_settings", settings({ contextHistoryEnabled: false }));
        await settingsStore.load();
        expectDirect();
      }
      if (reason === "reopen") open();
      expect(remove).toHaveBeenCalledWith(...entry!);
      window.dispatchEvent(new Event("focus"));
      expect(focus).not.toHaveBeenCalled();
      if (reason === "reopen") expect(document.activeElement).toBe(button(CTX));
    },
  );

  for (const [name, value] of [
    ["missing", settings({}, true)],
    ["false", settings({ contextHistoryEnabled: false })],
  ] as const) {
    it(`keeps a direct monitor when the preference is ${name}`, async () => {
      await render(setup(value));
      await settingsStore.load();
      expect(settingsStore.current).toBeTruthy();
      exerciseDirect();
    });
  }

  it("updates the direct monitor title and accessible name when monitoring stops", async () => {
    const value = settings({ contextHistoryEnabled: false, resourceMonitorEnabled: true });
    const fake = await render(setup(value));
    await settingsStore.load();
    const direct = trigger();
    expectDirect();

    fake.resolve("get_settings", { ...value, resourceMonitorEnabled: false });
    await settingsStore.load();
    expect(trigger()).toBe(direct);
    expect(direct.title).toBe("Resource Monitor disabled");
    expect(direct.getAttribute("aria-label")).toBe("Resource Monitor disabled");
  });

  it("keeps a direct monitor in the browser even when enabled", async () => {
    platform.tauri = false;
    await render();
    await settingsStore.load();
    expect(settingsStore.current?.contextHistoryEnabled).toBe(true);
    exerciseDirect();
  });

  it("focuses the replacement when disabled while open and preserves CTX", async () => {
    const fake = await render();
    await settingsStore.load();
    centralViewStore.showContextHistory();
    open("contextHistory");
    fake.resolve("get_settings", settings({ contextHistoryEnabled: false }));
    await settingsStore.load();
    expectDirect();
    expect(centralViewStore.view).toBe("contextHistory");
    await waitFor(() => expect(document.activeElement).toBe(trigger()));
    button("outside").focus();
    fake.resolve("get_settings", settings({ contextHistoryEnabled: true }));
    await settingsStore.load();
    expect(document.activeElement).toBe(button("outside"));
    open("contextHistory");
  });

  it("keeps the accepted picker across a pending and rejected refresh", async () => {
    const fake = await render();
    await settingsStore.load();
    open();
    const popup = menu();
    const pending = deferred<AppSettings>();
    fake.onInvoke("get_settings", () => pending.promise);
    const refresh = settingsStore.load();
    expectItems("terminal");
    pending.reject(new Error("settings read failed"));
    await expect(refresh).rejects.toThrow();
    expectItems("terminal");
    expect(menu()).toBe(popup);
    trigger().click();
    button("outside").focus();
    fake.resolve("get_settings", settings({ contextHistoryEnabled: false }));
    await settingsStore.load();
    expect(document.activeElement).toBe(button("outside"));
    exerciseDirect();
  });

  it("keeps a direct monitor during the first load and after rejection", async () => {
    const fake = setup(settings({ contextHistoryEnabled: true }));
    const pending = deferred<AppSettings>();
    fake.onInvoke("get_settings", () => pending.promise);
    await render(fake);
    const first = settingsStore.load();
    exerciseDirect();
    pending.reject(new Error("settings read failed"));
    await expect(first).rejects.toThrow();
    expect(settingsStore.current).toBeNull();
    exerciseDirect();
  });
});
