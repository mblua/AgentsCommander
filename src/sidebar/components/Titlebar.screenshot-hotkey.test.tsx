// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ScreenshotHotkeyStatus } from "../../shared/types";

const mocks = vi.hoisted(() => ({
  getHotkeyStatus: vi.fn(),
  startCapture: vi.fn(),
  onStatusChanged: vi.fn(),
  unlistenStatus: vi.fn(),
  statusCallback: null as ((status: unknown) => void) | null,
  emitThemeChanged: vi.fn(),
  setThemeLight: vi.fn(),
  refresh: vi.fn(),
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
  getLabel: vi.fn(),
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invoke,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    minimize: vi.fn(),
    isMaximized: vi.fn(() => Promise.resolve(false)),
    maximize: vi.fn(),
    unmaximize: vi.fn(),
    close: vi.fn(),
  }),
}));

vi.mock("../../shared/ipc", () => ({
  ScreenshotAPI: {
    getHotkeyStatus: mocks.getHotkeyStatus,
    startCapture: mocks.startCapture,
  },
  onScreenshotHotkeyStatusChanged: mocks.onStatusChanged,
  emitThemeChanged: mocks.emitThemeChanged,
  SettingsAPI: {
    setThemeLight: mocks.setThemeLight,
    get: mocks.getSettings,
    update: mocks.updateSettings,
  },
  InstanceAPI: {
    getLabel: mocks.getLabel,
  },
}));

vi.mock("../../shared/stores/settings", () => ({
  settingsStore: { current: { themeLight: false }, refresh: mocks.refresh },
}));

vi.mock("./WebServerMenu", () => ({
  default: () => <span data-testid="webserver-menu" />,
}));

vi.mock("./ZoomStepper", () => ({
  default: () => <span data-testid="zoom-stepper" />,
}));

interface MountOptions {
  native?: boolean;
  status?: unknown;
  rejectStatus?: boolean;
}

interface MountedTitlebar {
  root: HTMLDivElement;
  cleanup: () => void;
}

const cleanups: Array<() => void> = [];
const tauriGlobalKeys = ["__TAURI_INTERNALS__", "__TAURI__"] as const;

const screenshotStatus = (
  overrides: Partial<ScreenshotHotkeyStatus> = {},
): ScreenshotHotkeyStatus => ({
  configured: "Ctrl+1",
  registered: true,
  error: null,
  ...overrides,
});

const setNativeRuntime = (native: boolean) => {
  for (const key of tauriGlobalKeys) {
    if (native) {
      Reflect.set(window, key, {});
    } else {
      Reflect.deleteProperty(window, key);
    }
  }
};

const flushAsyncWork = async () => {
  await vi.dynamicImportSettled();
  await Promise.resolve();
};

const mountTitlebar = async ({
  native = true,
  status = screenshotStatus(),
  rejectStatus = false,
}: MountOptions = {}): Promise<MountedTitlebar> => {
  setNativeRuntime(native);
  mocks.getSettings.mockResolvedValue({ mainSidebarSide: "right" });
  mocks.invoke.mockResolvedValue("");
  mocks.getLabel.mockResolvedValue("");
  if (rejectStatus) {
    mocks.getHotkeyStatus.mockRejectedValue(new Error("status unavailable"));
  } else {
    mocks.getHotkeyStatus.mockResolvedValue(status);
  }

  vi.resetModules();
  const { render } = await import("solid-js/web");
  const { default: Titlebar } = await import("./Titlebar");
  const root = document.createElement("div");
  document.body.append(root);
  const cleanup = render(() => <Titlebar />, root);
  cleanups.push(() => {
    cleanup();
    root.remove();
  });

  await flushAsyncWork();
  return { root, cleanup };
};

const getChip = (root: Element): HTMLElement | null =>
  root.querySelector<HTMLElement>("[data-ac-testid='screenshot-hotkey-status']");

const themeSelector = '[data-ac-testid="actionBar.theme"]';

function getThemeButton(root: Element): HTMLButtonElement {
  const buttons = root.querySelectorAll<HTMLButtonElement>(themeSelector);
  expect(buttons).toHaveLength(1);
  return buttons[0]!;
}

describe("Titlebar screenshot hotkey status", () => {
  beforeEach(() => {
    mocks.getHotkeyStatus.mockReset();
    mocks.startCapture.mockReset();
    mocks.startCapture.mockResolvedValue(undefined);
    mocks.unlistenStatus.mockReset();
    mocks.statusCallback = null;
    mocks.onStatusChanged.mockReset();
    mocks.onStatusChanged.mockImplementation((cb: (status: unknown) => void) => {
      mocks.statusCallback = cb;
      return Promise.resolve(mocks.unlistenStatus);
    });
    mocks.emitThemeChanged.mockReset().mockResolvedValue(undefined);
    mocks.setThemeLight.mockReset().mockResolvedValue(undefined);
    mocks.refresh.mockReset();
    mocks.getSettings.mockReset();
    mocks.updateSettings.mockReset();
    mocks.getLabel.mockReset();
    mocks.invoke.mockReset();
  });

  afterEach(() => {
    while (cleanups.length > 0) cleanups.pop()?.();
    document.documentElement.classList.remove("light-theme");
    setNativeRuntime(false);
    vi.clearAllMocks();
    vi.useRealTimers();
  });

  it("renders an active native status before WebServerMenu and ZoomStepper", async () => {
    const { root } = await mountTitlebar();
    const controls = root.querySelector<HTMLElement>(".titlebar-controls");
    const chip = getChip(root);
    const webServerMenu = root.querySelector<HTMLElement>("[data-testid='webserver-menu']");
    const zoomStepper = root.querySelector<HTMLElement>("[data-testid='zoom-stepper']");

    expect(controls).not.toBeNull();
    expect(chip).not.toBeNull();
    expect(chip?.tagName).toBe("BUTTON");
    expect(webServerMenu).not.toBeNull();
    expect(zoomStepper).not.toBeNull();
    expect(chip?.querySelector(".screenshot-hotkey-status-text")?.textContent).toBe("Ctrl + 1");

    expect(chip?.parentElement).toBe(controls);
    expect(webServerMenu?.parentElement).toBe(controls);
    expect(zoomStepper?.parentElement).toBe(controls);
    expect(webServerMenu?.previousElementSibling).toBe(chip);
    expect(zoomStepper?.previousElementSibling).toBe(webServerMenu);
  });

  it("switches themes once from the button immediately before the camera", async () => {
    const { root } = await mountTitlebar();
    const theme = getThemeButton(root);
    expect(getChip(root)?.previousElementSibling).toBe(theme);
    expect(theme.className).toBe("titlebar-btn");
    expect(theme.hasAttribute("data-tauri-drag-region")).toBe(false);
    expect(theme.type).toBe("button");
    expect(theme.title).toBe("Toggle theme");
    expect(theme.getAttribute("aria-label")).toBe("Toggle theme");
    expect(theme.dataset.acRole).toBe("button");
    expect(theme.dataset.acState).toBe("dark");
    expect(theme.textContent).toBe("☀️");
    expect(theme.tabIndex).toBe(0);
    theme.focus();
    expect(document.activeElement).toBe(theme);

    theme.click();
    expect(theme.dataset.acState).toBe("light");
    expect(theme.textContent).toBe("🌙");
    expect(document.documentElement.classList.contains("light-theme")).toBe(true);
    await flushAsyncWork();
    expect(mocks.emitThemeChanged.mock.calls).toEqual([[true]]);
    expect(mocks.setThemeLight.mock.calls).toEqual([[true]]);
    expect(mocks.refresh).toHaveBeenCalledOnce();
    expect(mocks.startCapture).not.toHaveBeenCalled();
  });

  it("rolls back locally for 3 seconds without evicting a screenshot error", async () => {
    vi.useFakeTimers();
    const { root } = await mountTitlebar();
    const { toastStore } = await import("../../shared/stores/toasts");
    cleanups.push(() => toastStore.clear());
    for (const message of ["Screenshot failed", "Error 2", "Error 3", "Error 4"]) {
      toastStore.error(message, { pinned: false, durationMs: null });
    }
    const before = toastStore.items.map((item) => ({ ...item }));
    expect(before).toHaveLength(4);
    expect(before[0]?.message).toBe("Screenshot failed");

    mocks.setThemeLight.mockRejectedValueOnce(new Error("boom"));
    const theme = getThemeButton(root);
    theme.click();
    expect(theme.dataset.acState).toBe("light");
    expect(theme.textContent).toBe("🌙");
    await vi.advanceTimersByTimeAsync(0);
    expect(theme.dataset.acState).toBe("dark");
    expect(theme.textContent).toBe("☀️");
    expect(document.documentElement.classList.contains("light-theme")).toBe(false);
    expect(mocks.emitThemeChanged.mock.calls).toEqual([[true], [false]]);
    expect(mocks.setThemeLight.mock.calls).toEqual([[true]]);
    expect(mocks.refresh).not.toHaveBeenCalled();
    expect(mocks.startCapture).not.toHaveBeenCalled();
    expect(toastStore.items).toEqual(before);

    const error = root.querySelector(".toast-error");
    expect(root.querySelectorAll(".toast-error")).toHaveLength(1);
    expect(error?.textContent).toBe("Failed to switch to light theme: boom");
    expect(root.querySelector(".titlebar")?.nextElementSibling).toBe(error);
    await vi.advanceTimersByTimeAsync(2999);
    expect(root.querySelector(".toast-error")).toBe(error);
    await vi.advanceTimersByTimeAsync(1);
    expect(root.querySelector(".toast-error")).toBeNull();
    expect(toastStore.items).toEqual(before);
    expect(getChip(root)?.previousElementSibling).toBe(theme);
  });

  it("restarts the local notice on repeated failures and cancels it on cleanup", async () => {
    vi.useFakeTimers();
    const { root, cleanup } = await mountTitlebar();
    mocks.setThemeLight.mockRejectedValue(new Error("boom"));
    const theme = getThemeButton(root);
    theme.click();
    await vi.advanceTimersByTimeAsync(1000);
    const first = root.querySelector(".toast-error");
    expect(first).not.toBeNull();
    theme.click();
    await vi.advanceTimersByTimeAsync(2000);
    expect(root.querySelectorAll(".toast-error")).toHaveLength(1);
    expect(root.querySelector(".toast-error")).not.toBe(first);
    cleanup();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("formats multipart combinations without changing token order or spelling", async () => {
    const { root } = await mountTitlebar({
      status: screenshotStatus({ configured: "Ctrl+Shift+F9" }),
    });

    expect(getChip(root)?.querySelector(".screenshot-hotkey-status-text")?.textContent)
      .toBe("Ctrl + Shift + F9");
  });

  it("is a keyboard-focusable button with the capture label", async () => {
    const { root } = await mountTitlebar();
    const chip = getChip(root) as HTMLButtonElement | null;

    expect(chip).not.toBeNull();
    expect(chip?.tagName).toBe("BUTTON");
    expect(chip?.type).toBe("button");
    expect(chip?.getAttribute("title")).toBe("Take a screenshot (Ctrl + 1)");
    expect(chip?.getAttribute("aria-label")).toBe("Take a screenshot (Ctrl + 1)");
    expect(chip?.querySelector(".screenshot-hotkey-status-icon")?.getAttribute("aria-hidden"))
      .toBe("true");
    expect(chip?.tabIndex).toBe(0);
  });

  it.each([
    ["unregistered", screenshotStatus({ registered: false })],
    ["error-bearing", screenshotStatus({ error: "already registered" })],
    ["empty", screenshotStatus({ configured: "" })],
    ["malformed", screenshotStatus({ configured: "Ctrl++1" })],
    ["runtime-malformed registration", { ...screenshotStatus(), registered: "true" }],
  ])("shows the camera without a key for a %s status", async (_label, status) => {
    const { root } = await mountTitlebar({ status });
    const chip = getChip(root);

    expect(chip).not.toBeNull();
    expect(chip?.querySelector(".screenshot-hotkey-status-text")).toBeNull();
    expect(chip?.getAttribute("aria-label")).toBe("Take a screenshot");
    expect(chip?.previousElementSibling).toBe(getThemeButton(root));
    chip?.click();
    expect(mocks.startCapture).toHaveBeenCalledOnce();
    expect(mocks.setThemeLight).not.toHaveBeenCalled();
  });

  it("shows the camera without a key for a rejected status request and no error", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { root } = await mountTitlebar({ rejectStatus: true });
    const chip = getChip(root);

    expect(chip).not.toBeNull();
    expect(chip?.querySelector(".screenshot-hotkey-status-text")).toBeNull();
    expect(errorSpy).not.toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it("does not request status in a browser sidebar", async () => {
    const { root } = await mountTitlebar({ native: false });

    expect(getChip(root)).toBeNull();
    expect(root.querySelector(themeSelector)).toBeNull();
    expect(mocks.getHotkeyStatus).not.toHaveBeenCalled();
  });

  it(
    "uses the typed status and label routes while preserving the complete native invoke allowlist",
    async () => {
    await mountTitlebar();

    expect(mocks.getHotkeyStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getLabel).toHaveBeenCalledTimes(1);
    // The sidebar Titlebar now makes NO raw `@tauri-apps/api/core`
    // invoke: `get_instance_label` moved onto `InstanceAPI`, so the whole
    // registry sees it. The empty array is the tripwire: a new raw invoke here
    // must be justified, not appended.
    expect(mocks.invoke.mock.calls).toEqual([]);
  });

  it("shows the chip when a later status reports the registration", async () => {
    vi.useFakeTimers();
    // The first read lands before the backend registration completes; the
    // mocked default supplies the registered status to every later read.
    mocks.getHotkeyStatus.mockResolvedValueOnce(screenshotStatus({ registered: false }));

    const { root } = await mountTitlebar();

    expect(getChip(root)).not.toBeNull();
    expect(getChip(root)?.querySelector(".screenshot-hotkey-status-text")).toBeNull();
    expect(mocks.getHotkeyStatus).toHaveBeenCalledTimes(1);

    // Comfortably past HOTKEY_STATUS_RETRY_DELAY_MS; the second read is
    // terminal, so no third read is ever scheduled.
    await vi.advanceTimersByTimeAsync(1_000);

    expect(mocks.getHotkeyStatus).toHaveBeenCalledTimes(2);
    expect(getChip(root)?.querySelector(".screenshot-hotkey-status-text")?.textContent)
      .toBe("Ctrl + 1");
  });

  it("clicking the chip starts one capture", async () => {
    const { root } = await mountTitlebar();
    getChip(root)?.click();

    expect(mocks.startCapture).toHaveBeenCalledTimes(1);
    expect(mocks.startCapture).toHaveBeenCalledWith();
  });

  it("a failed start is caught", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const failure = new Error("portal busy");
    mocks.startCapture.mockRejectedValue(failure);
    const { root } = await mountTitlebar();

    getChip(root)?.click();
    await flushAsyncWork();
    await Promise.resolve();

    expect(errorSpy).toHaveBeenCalledWith("[screenshot] startCapture failed:", failure);
    errorSpy.mockRestore();
  });

  it("status events update the key", async () => {
    const { root } = await mountTitlebar();
    expect(mocks.statusCallback).not.toBeNull();

    mocks.statusCallback?.(screenshotStatus({ configured: "Ctrl+2" }));
    expect(getChip(root)?.querySelector(".screenshot-hotkey-status-text")?.textContent)
      .toBe("Ctrl + 2");

    mocks.statusCallback?.({ configured: "Ctrl+2", registered: false, error: "x" });
    expect(getChip(root)?.querySelector(".screenshot-hotkey-status-text")).toBeNull();
  });

  it("unsubscribes on cleanup", async () => {
    const { cleanup } = await mountTitlebar();
    await Promise.resolve();
    cleanup();

    expect(mocks.unlistenStatus).toHaveBeenCalledTimes(1);
  });
});
