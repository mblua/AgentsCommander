// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

const mockState = vi.hoisted(() => ({
  sessions: {
    showCategories: true,
    alwaysShowSelectedWorkgroup: true,
    hydrated: true,
    toggleInFlight: false,
    coordSortByActivity: false,
  },
  settings: {
    soundsEnabled: true,
    themeLight: true,
    specBoardEnabled: false,
  } as {
    soundsEnabled: boolean;
    themeLight: boolean;
    specBoardEnabled: boolean;
    webBrowserEnabled?: boolean;
    resourceMonitorEnabled?: boolean;
    contextHistoryEnabled?: boolean;
  } | null,
  isBrowser: false,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

vi.mock("../stores/project", () => ({
  projectStore: {
    pickAndCheck: vi.fn(),
    createAndLoad: vi.fn(),
    loadProject: vi.fn(),
  },
}));

vi.mock("../stores/sessions", () => ({
  sessionsStore: {
    get showCategories() {
      return mockState.sessions.showCategories;
    },
    get alwaysShowSelectedWorkgroup() {
      return mockState.sessions.alwaysShowSelectedWorkgroup;
    },
    get coordSortByActivity() {
      return mockState.sessions.coordSortByActivity;
    },
    get hydrated() {
      return mockState.sessions.hydrated;
    },
    get toggleInFlight() {
      return mockState.sessions.toggleInFlight;
    },
    toggleShowCategories: vi.fn(),
    toggleAlwaysShowSelectedWorkgroup: vi.fn(async () => {
      mockState.sessions.alwaysShowSelectedWorkgroup =
        !mockState.sessions.alwaysShowSelectedWorkgroup;
    }),
    toggleCoordSortByActivity: vi.fn(),
  },
}));

vi.mock("../../shared/ipc", () => ({
  ProjectAPI: {
    checkPath: vi.fn(),
  },
  SettingsAPI: {
    setSoundsEnabled: vi.fn(() => Promise.resolve()),
    setThemeLight: vi.fn(() => Promise.resolve()),
    setMainResourceMonitorAttached: vi.fn(() => Promise.resolve()),
  },
  ResourceMonitorAPI: {
    snapshot: vi.fn(() => Promise.resolve(null)),
  },
  SpecBoardAPI: {
    open: vi.fn(),
  },
  emitThemeChanged: vi.fn(() => Promise.resolve()),
  onOpenSettings: vi.fn(() => Promise.resolve(() => undefined)),
}));

let settingsOverride: (() => typeof mockState.settings) | undefined;

vi.mock("../../shared/stores/settings", () => ({
  settingsStore: {
    get current() {
      return settingsOverride ? settingsOverride() : mockState.settings;
    },
    refresh: vi.fn(),
  },
}));

vi.mock("../../shared/sound", () => ({
  setSoundsEnabled: vi.fn(),
}));

type Monitor = Parameters<typeof computeResourceBadgeState>[1];
const [snapshot, setSnapshot] = createSignal<Monitor["snapshot"]>(null);
const [monitorError, setMonitorError] = createSignal<Monitor["error"]>(null);

vi.mock("../../shared/stores/resourceMonitor", () => ({
  resourceMonitorStore: {
    get snapshot() { return snapshot(); },
    get error() { return monitorError(); },
    startPolling: vi.fn(() => vi.fn()),
    stopPolling: vi.fn(),
  },
}));

vi.mock("../../shared/platform", () => ({
  isTauri: false,
  get isBrowser() {
    return mockState.isBrowser;
  },
}));

vi.mock("../../main/stores/home", () => ({
  homeStore: {
    visible: false,
    toggle: vi.fn(),
  },
}));

vi.mock("./SettingsModal", () => ({
  default: () => null,
}));

import { onOpenSettings, SettingsAPI } from "../../shared/ipc";
import { resourceMonitorStore } from "../../shared/stores/resourceMonitor";
import { setSoundsEnabled } from "../../shared/sound";
import { toastStore } from "../../shared/stores/toasts";
import { __setAudioSinkStatusForTests } from "../audio-sink-warning";

import ActionBar, { activeClass, computeResourceBadgeState, triState } from "./ActionBar";
import { projectStore } from "../stores/project";
import {
  centralViewStore,
  __resetCentralViewStoreForTests,
} from "../../main/stores/centralView";

function renderActionBar() {
  const root = document.createElement("div");
  document.body.appendChild(root);
  const dispose = render(() => ActionBar({}), root);
  const pinButton = root.querySelector<HTMLButtonElement>(
    '[data-ac-testid="actionBar.pinSelectedWorkgroup"]'
  );
  if (!pinButton) throw new Error("pin selected workgroup button not rendered");
  return { dispose, pinButton };
}

describe("ActionBar selected workgroup visibility toggle", () => {
  afterEach(() => {
    document.body.innerHTML = "";
    mockState.sessions.showCategories = true;
    mockState.sessions.alwaysShowSelectedWorkgroup = true;
    mockState.sessions.hydrated = true;
    mockState.sessions.toggleInFlight = false;
    mockState.sessions.coordSortByActivity = false;
    mockState.isBrowser = false;
    settingsOverride = undefined;
    setSnapshot(null);
    setMonitorError(null);
    mockState.settings = {
      soundsEnabled: true,
      themeLight: true,
      specBoardEnabled: false,
    };
    __resetCentralViewStoreForTests();
    vi.clearAllMocks();
  });

  it("uses positive wording when selected workgroup pinning is on", () => {
    mockState.sessions.alwaysShowSelectedWorkgroup = true;
    const { dispose, pinButton } = renderActionBar();

    expect(pinButton.title).toBe("Always keep selected room visible");
    expect(pinButton.getAttribute("aria-label")).toBe("Always keep selected room visible");
    expect(pinButton.getAttribute("aria-pressed")).toBe("true");
    expect(pinButton.getAttribute("data-ac-state")).toBe("pinned");
    expect(pinButton.title).not.toContain("Don't force");

    dispose();
  });

  it("keeps the same positive label when selected workgroup pinning is off", () => {
    mockState.sessions.alwaysShowSelectedWorkgroup = false;
    const { dispose, pinButton } = renderActionBar();

    expect(pinButton.title).toBe("Always keep selected room visible");
    expect(pinButton.getAttribute("aria-label")).toBe("Always keep selected room visible");
    expect(pinButton.getAttribute("aria-pressed")).toBe("false");
    expect(pinButton.getAttribute("data-ac-state")).toBe("default");
    expect(pinButton.title).not.toContain("Don't force");

    dispose();
  });

  // The ▦ Resource Monitor button reflects whether RM occupies the
  // central pane (mirrors the 🏠 Home toggle's active state).
  it("marks the Resource Monitor button active when RM is the central view", () => {
    centralViewStore.setInitialView("resourceMonitor");
    const { dispose } = renderActionBar();
    const rmButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.resourceMonitor"]'
    );
    if (!rmButton) throw new Error("resource monitor button not rendered");

    expect(rmButton.className).toContain("active");
    expect(rmButton.getAttribute("aria-pressed")).toBe("true");

    dispose();
  });

  it("does not mark the Resource Monitor button active when the terminal is shown", () => {
    centralViewStore.setInitialView("terminal");
    const { dispose } = renderActionBar();
    const rmButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.resourceMonitor"]'
    );
    if (!rmButton) throw new Error("resource monitor button not rendered");

    expect(rmButton.className).not.toContain("active");
    expect(rmButton.getAttribute("aria-pressed")).toBe("false");

    dispose();
  });

  it("keeps the live badge on the same picker and both views usable when disabled", () => {
    const [enabled, setEnabled] = createSignal(false);
    settingsOverride = () => ({
      soundsEnabled: true,
      themeLight: true,
      specBoardEnabled: false,
      contextHistoryEnabled: true,
      resourceMonitorEnabled: enabled(),
    });
    const sample = (overallState: string, activeAgentGroups = 1) =>
      setSnapshot({
        overallState, activeAgentGroups, maxConcurrentAgentGroups: 4,
      } as Monitor["snapshot"]);
    sample("critical");
    const { dispose } = renderActionBar();
    const button = (id: string) => document.querySelector<HTMLButtonElement>(
      `[data-ac-testid="actionBar.${id}"]`,
    )!;
    const trigger = button("resourceMonitor");
    const name = "Context history and Resource Monitor";
    const badge = (state: string, status: string, active = true) => {
      expect(button("resourceMonitor")).toBe(trigger);
      expect(trigger.disabled).toBe(false);
      expect(trigger.classList.contains("active")).toBe(active);
      expect(trigger.classList.contains("resource-monitor-btn")).toBe(true);
      expect(trigger.classList.contains(`state-${state}`)).toBe(true);
      expect(trigger.dataset.acState).toBe(state);
      expect(trigger.dataset.acRole).toBe("button");
      const glyph = trigger.querySelector(".resource-monitor-glyph");
      expect(glyph?.textContent).toBe("▦");
      expect(glyph?.getAttribute("aria-hidden")).toBe("true");
      expect(trigger.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
      expect(trigger.getAttribute("aria-label")).toBe(name);
      expect(trigger.title).toBe(`${name}\n${status}`);
      const description = document.getElementById(trigger.getAttribute("aria-describedby")!);
      expect(description?.hidden).toBe(true);
      expect(description?.textContent).toBe(status);
    };
    const checkItems = (ctx: boolean) => {
      for (const [id, checked] of [
        ["contextHistory", ctx], ["views.resourceMonitor", !ctx],
      ] as const) {
        const item = button(id);
        expect(item.getAttribute("aria-checked")).toBe(String(checked));
        const marks = item.querySelectorAll('[aria-hidden="true"]');
        expect(marks).toHaveLength(checked ? 1 : 0);
        if (checked) expect(marks[0].textContent).toBe("✓ Showing");
      }
    };
    try {
      badge("disabled", "Resource Monitor disabled", false);
      trigger.click();
      button("contextHistory").click();
      expect(centralViewStore.view).toBe("contextHistory");
      expect(trigger.getAttribute("aria-expanded")).toBe("false");
      badge("disabled", "Resource Monitor disabled");
      trigger.click();
      checkItems(true);
      button("views.resourceMonitor").click();
      expect(centralViewStore.view).toBe("resourceMonitor");
      badge("disabled", "Resource Monitor disabled");
      trigger.click();
      checkItems(false);
      button("contextHistory").click();
      setEnabled(true);
      badge("critical", "Resource Monitor: 1/4 agents, critical");
      setSnapshot(null);
      badge("unknown", "Resource Monitor status unknown");
      sample("enforcing");
      badge("enforcing", "Resource Monitor: 1/4 agents, enforcing");
      setMonitorError("offline");
      badge("unknown", "Resource Monitor: 1/4 agents, unknown");
      setMonitorError(null);
      sample("warn", 5);
      badge("warn", "Resource Monitor: 5/4 agents, warn");
      sample("ok", 4);
      badge("limit", "Resource Monitor: 4/4 agents, limit");
      sample("ok");
      badge("ok", "Resource Monitor: 1/4 agents, ok");
      expect(centralViewStore.view).toBe("contextHistory");
      expect(trigger.getAttribute("aria-expanded")).toBe("false");
    } finally {
      dispose();
    }
  });

  it("keeps Settings without a second theme button on desktop", () => {
    const { dispose } = renderActionBar();
    expect(document.querySelector('[data-ac-testid="actionBar.theme"]')).toBeNull();
    expect(buttonAttrs("actionBar.settings")[0]).toBe("toolbar-gear-btn");
    dispose();
  });

  it.each([
    { themeLight: true, state: "light", icon: "🌙" },
    { themeLight: false, state: "dark", icon: "☀️" },
  ])("shows the destination on the same button as $state settings load", ({
    themeLight, state, icon,
  }) => {
    mockState.isBrowser = true;
    const [settings, setSettings] = createSignal<typeof mockState.settings>(null);
    settingsOverride = settings;
    const { dispose } = renderActionBar();
    try {
      const selector = '[data-ac-testid="actionBar.theme"]';
      const themeButton = document.body.querySelector<HTMLButtonElement>(selector);
      if (!themeButton) throw new Error("theme button not rendered");

      // While settings load, the dark fallback shows the sun for light mode.
      expect(themeButton.disabled).toBe(true);
      expect(themeButton.dataset.acState).toBe("disabled");
      expect(themeButton.textContent).toBe("☀️");

      setSettings({ soundsEnabled: true, themeLight, specBoardEnabled: false });
      expect(document.body.querySelector(selector)).toBe(themeButton);
      expect(themeButton.disabled).toBe(false);
      expect(themeButton.dataset.acState).toBe(state);
      expect(themeButton.textContent).toBe(icon);
    } finally {
      dispose();
    }
  });

  it("shows the browser create-project notice without invoking the folder picker flow", () => {
    mockState.isBrowser = true;
    const { dispose } = renderActionBar();
    const dropdownButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.newOpen"]'
    );
    if (!dropdownButton) throw new Error("new/open dropdown button not rendered");

    dropdownButton.click();

    const newProjectItem = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.menu.newProject"]'
    );
    if (!newProjectItem) throw new Error("new project menu item not rendered");

    newProjectItem.click();

    expect(projectStore.pickAndCheck).not.toHaveBeenCalled();
    const modal = document.body.querySelector<HTMLElement>(
      '[data-ac-testid="project.browserCreateNotice.dialog"]'
    );
    expect(modal).not.toBeNull();
    expect(modal?.textContent).toContain("Create a project from the desktop app");
    expect(modal?.textContent).toContain(
      "Creating a new project isn't available in the browser view."
    );

    const dismiss = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="project.browserCreateNotice.dismiss"]'
    );
    if (!dismiss) throw new Error("browser create-project dismiss button not rendered");
    dismiss.click();

    expect(
      document.body.querySelector('[data-ac-testid="project.browserCreateNotice.dialog"]')
    ).toBeNull();

    dispose();
  });

  it("keeps the desktop new-project flow unchanged", async () => {
    vi.mocked(projectStore.pickAndCheck).mockResolvedValue({
      picked: "C:\\Projects\\Example",
      hasWorkspace: false,
      loadError: null,
    });

    const { dispose } = renderActionBar();
    const dropdownButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.newOpen"]'
    );
    if (!dropdownButton) throw new Error("new/open dropdown button not rendered");

    dropdownButton.click();

    const newProjectItem = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.menu.newProject"]'
    );
    if (!newProjectItem) throw new Error("new project menu item not rendered");

    newProjectItem.click();
    await Promise.resolve();
    await Promise.resolve();

    expect(projectStore.pickAndCheck).toHaveBeenCalledTimes(1);
    expect(projectStore.createAndLoad).toHaveBeenCalledWith("C:\\Projects\\Example");
    expect(
      document.body.querySelector('[data-ac-testid="project.browserCreateNotice.dialog"]')
    ).toBeNull();

    dispose();
  });
  // Byte-equal class / data-ac-state strings for the toolbar buttons
  // whose ternaries moved into triState/activeClass.
  function buttonAttrs(testId: string): [string | null, string | null] {
    const el = document.body.querySelector<HTMLElement>(`[data-ac-testid="${testId}"]`);
    if (!el) throw new Error(`missing ${testId}`);
    return [el.getAttribute("class"), el.getAttribute("data-ac-state")];
  }

  it("renders the default toolbar class and state strings", () => {
    mockState.isBrowser = true;
    const { dispose } = renderActionBar();
    expect(buttonAttrs("actionBar.newOpen")).toEqual(["action-bar-dropdown-btn", "closed"]);
    expect(buttonAttrs("actionBar.home")).toEqual(["toolbar-gear-btn ", "hidden"]);
    expect(buttonAttrs("actionBar.sortCoordinators")).toEqual([
      "toolbar-gear-btn coord-sort-activity-btn ",
      "default",
    ]);
    expect(buttonAttrs("actionBar.sounds")).toEqual(["toolbar-gear-btn ", "audible"]);
    expect(buttonAttrs("actionBar.categories")).toEqual([
      "toolbar-gear-btn show-categories-btn active",
      "visible",
    ]);
    expect(buttonAttrs("actionBar.pinSelectedWorkgroup")).toEqual([
      "toolbar-gear-btn show-categories-btn active",
      "pinned",
    ]);
    expect(buttonAttrs("actionBar.theme")).toEqual(["toolbar-gear-btn", "light"]);
    expect(document.querySelector('[data-ac-testid="actionBar.theme"]')?.textContent).toBe("🌙");
    expect(buttonAttrs("actionBar.resourceMonitor")[0]).toBe(
      "toolbar-gear-btn resource-monitor-btn state-unknown ",
    );
    dispose();
  });

  it("renders the toggled toolbar class and state strings", () => {
    mockState.isBrowser = true;
    mockState.sessions.coordSortByActivity = true;
    mockState.sessions.showCategories = false;
    mockState.sessions.alwaysShowSelectedWorkgroup = false;
    mockState.settings = { soundsEnabled: false, themeLight: false, specBoardEnabled: false };
    const { dispose } = renderActionBar();
    document.body.querySelector<HTMLButtonElement>('[data-ac-testid="actionBar.newOpen"]')!.click();
    expect(buttonAttrs("actionBar.newOpen")[1]).toBe("open");
    expect(buttonAttrs("actionBar.menu.newProject")[1]).toBe("ready");
    expect(buttonAttrs("actionBar.sortCoordinators")).toEqual([
      "toolbar-gear-btn coord-sort-activity-btn active",
      "recent",
    ]);
    expect(buttonAttrs("actionBar.sounds")).toEqual([
      "toolbar-gear-btn active",
      "muted",
    ]);
    expect(buttonAttrs("actionBar.categories")).toEqual([
      "toolbar-gear-btn show-categories-btn ",
      "hidden",
    ]);
    expect(buttonAttrs("actionBar.pinSelectedWorkgroup")).toEqual([
      "toolbar-gear-btn show-categories-btn ",
      "default",
    ]);
    expect(buttonAttrs("actionBar.theme")[1]).toBe("dark");
    expect(document.querySelector('[data-ac-testid="actionBar.theme"]')?.textContent).toBe("☀️");
    dispose();
  });

  it("renders disabled states when settings and sessions are not ready", () => {
    mockState.isBrowser = true;
    mockState.sessions.hydrated = false;
    mockState.settings = null;
    const { dispose } = renderActionBar();
    expect(buttonAttrs("actionBar.sortCoordinators")[1]).toBe("disabled");
    expect(buttonAttrs("actionBar.sounds")[1]).toBe("disabled");
    expect(buttonAttrs("actionBar.theme")[1]).toBe("disabled");
    dispose();
  });
});

describe("ActionBar helpers", () => {
  function snap(overrides: Record<string, unknown> = {}): Monitor {
    return {
      snapshot: {
        overallState: "ok",
        activeAgentGroups: 1,
        maxConcurrentAgentGroups: 4,
        ...overrides,
      },
      error: null,
    } as unknown as Monitor;
  }

  it.each([
    ["disabled", false, snap({ overallState: "critical" })],
    ["unknown", true, { snapshot: null, error: null } as unknown as Monitor],
    ["unknown", undefined, { ...snap(), error: "boom" } as unknown as Monitor],
    ["critical", true, snap({ overallState: "critical" })],
    ["enforcing", true, snap({ overallState: "enforcing" })],
    ["warn", true, snap({ overallState: "warn", activeAgentGroups: 9 })],
    ["limit", true, snap({ activeAgentGroups: 4 })],
    ["ok", true, snap({ activeAgentGroups: 9, maxConcurrentAgentGroups: 0 })],
    ["unknown", true, snap({ overallState: "unknown" })],
    // retired-field probe for step 7: an unknown value of the removed per-agent socket field
    // must not gate the badge
    ["ok", true, snap({ ["network" + "State"]: "unknown" })],
    ["ok", undefined, snap()],
  ])("computeResourceBadgeState -> %s", (expected, enabled, monitor) => {
    expect(computeResourceBadgeState(enabled as boolean | undefined, monitor)).toBe(expected);
  });

  it("triState reads `on` only when not disabled", () => {
    const on = vi.fn(() => true);
    expect(triState(true, on, ["d", "on", "off"])).toBe("d");
    expect(on).not.toHaveBeenCalled();
    expect(triState(false, on, ["d", "on", "off"])).toBe("on");
    expect(triState(false, () => false, ["d", "on", "off"])).toBe("off");
    expect(on).toHaveBeenCalledTimes(1);
  });

  it("activeClass returns the old class suffix strings", () => {
    expect(activeClass(true)).toBe("active");
    expect(activeClass(false)).toBe("");
  });
});


describe("ActionBar pending mount cleanup", () => {
  afterEach(() => {
    document.body.innerHTML = "";
    vi.clearAllMocks();
  });

  function pendingRegistration() {
    let resolve!: (unlisten: () => void) => void;
    const pending = new Promise<() => void>((done) => { resolve = done; });
    vi.mocked(onOpenSettings).mockReturnValueOnce(pending);
    vi.mocked(resourceMonitorStore.startPolling).mockClear();
    return resolve;
  }

  it("releases late registration and skips polling after disposal", async () => {
    const resolve = pendingRegistration();
    const unlisten = vi.fn();
    const { dispose } = renderActionBar();
    dispose();
    resolve(unlisten);
    await Promise.resolve();

    expect(resourceMonitorStore.startPolling).not.toHaveBeenCalled();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it("retains polling while mounted and releases both handles on disposal", async () => {
    const resolve = pendingRegistration();
    const unlisten = vi.fn();
    const { dispose } = renderActionBar();
    resolve(unlisten);
    await Promise.resolve();

    expect(resourceMonitorStore.startPolling).toHaveBeenCalledOnce();
    const stop = vi.mocked(resourceMonitorStore.startPolling).mock.results[0].value;
    expect(stop).not.toHaveBeenCalled();
    expect(unlisten).not.toHaveBeenCalled();
    dispose();
    expect(stop).toHaveBeenCalledOnce();
    expect(unlisten).toHaveBeenCalledOnce();
  });
});

describe("ActionBar theme toggle document class", () => {
  afterEach(() => {
    mockState.isBrowser = false;
    document.body.innerHTML = "";
    document.documentElement.classList.remove("light-theme");
    mockState.settings = { soundsEnabled: true, themeLight: true, specBoardEnabled: false };
    vi.clearAllMocks();
  });

  it("adds, removes and restores the light-theme class on the document", async () => {
    mockState.isBrowser = true;
    const { SettingsAPI } = await import("../../shared/ipc");
    mockState.settings = { soundsEnabled: true, themeLight: false, specBoardEnabled: false };
    document.documentElement.classList.remove("light-theme");
    const { dispose } = renderActionBar();
    const themeButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.theme"]'
    );
    if (!themeButton) throw new Error("theme button not rendered");
    const classes = document.documentElement.classList;

    expect(classes.contains("light-theme")).toBe(false);
    themeButton.click();
    expect(classes.contains("light-theme")).toBe(true);
    expect(themeButton.textContent).toBe("🌙");
    await Promise.resolve();
    themeButton.click();
    expect(classes.contains("light-theme")).toBe(false);
    expect(themeButton.textContent).toBe("☀️");
    await Promise.resolve();

    vi.mocked(SettingsAPI.setThemeLight).mockRejectedValueOnce(new Error("boom"));
    themeButton.click();
    expect(classes.contains("light-theme")).toBe(true);
    await vi.waitFor(() => expect(classes.contains("light-theme")).toBe(false));
    expect(themeButton.textContent).toBe("☀️");
    expect(document.body.querySelector(".toast-error")?.textContent).toContain(
      "Failed to switch to",
    );

    dispose();
  });

  it("forces the light-theme class on instead of flipping a stale class", () => {
    mockState.isBrowser = true;
    mockState.settings = { soundsEnabled: true, themeLight: false, specBoardEnabled: false };
    document.documentElement.classList.add("light-theme");
    const { dispose } = renderActionBar();
    const themeButton = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.theme"]'
    );
    if (!themeButton) throw new Error("theme button not rendered");

    themeButton.click();
    expect(document.documentElement.classList.contains("light-theme")).toBe(true);

    dispose();
  });
});

describe("ActionBar toggle button labels", () => {
  afterEach(async () => {
    const { homeStore } = await import("../../main/stores/home");
    (homeStore as { visible: boolean }).visible = false;
    document.body.innerHTML = "";
    mockState.settings = { soundsEnabled: true, themeLight: true, specBoardEnabled: false };
    __resetCentralViewStoreForTests();
    vi.clearAllMocks();
  });

  function labels(testId: string): [string, string | null] {
    const el = document.body.querySelector<HTMLButtonElement>(`[data-ac-testid="${testId}"]`);
    if (!el) throw new Error(`missing ${testId}`);
    return [el.title, el.getAttribute("aria-label")];
  }

  it.each([
    [false, "Show Home"],
    [true, "Hide Home"],
  ])("home button with visible=%s -> %s", async (visible, expected) => {
    const { homeStore } = await import("../../main/stores/home");
    (homeStore as { visible: boolean }).visible = visible;
    const { dispose } = renderActionBar();
    expect(labels("actionBar.home")).toEqual([expected, expected]);
    dispose();
  });

  it.each([
    ["terminal", "Show web browser"],
    ["browser", "Hide web browser"],
  ] as const)("web browser button in %s view -> %s", (view, expected) => {
    mockState.settings = {
      soundsEnabled: true,
      themeLight: true,
      specBoardEnabled: false,
      webBrowserEnabled: true
    };
    centralViewStore.setInitialView(view);
    const { dispose } = renderActionBar();
    expect(labels("actionBar.webBrowser")).toEqual([expected, expected]);
    dispose();
  });

  // WWW is opt-in through webBrowserEnabled; missing or false hides it.
  it.each([
    [undefined, false],
    [false, false],
    [true, true],
  ] as const)(
    "web browser button with webBrowserEnabled=%s -> shown=%s",
    (webBrowserEnabled, shown) => {
      mockState.settings = {
        soundsEnabled: true,
        themeLight: true,
        specBoardEnabled: false,
        webBrowserEnabled
      };
      const { dispose } = renderActionBar();
      const el = document.body.querySelector('[data-ac-testid="actionBar.webBrowser"]');
      expect(el !== null).toBe(shown);
      dispose();
    }
  );

  it.each([
    [true, "Mute all app sounds"],
    [false, "Unmute app sounds"],
  ])("sounds button with soundsEnabled=%s -> %s", (soundsEnabled, expected) => {
    mockState.settings = { soundsEnabled, themeLight: true, specBoardEnabled: false };
    const { dispose } = renderActionBar();
    expect(labels("actionBar.sounds")).toEqual([expected, expected]);
    dispose();
  });
});

describe("ActionBar sound sink alert", () => {
  const ALERT_LABEL = "Sound alerts cannot play. Click for details and to mute.";
  const MESSAGE =
    "Sound alerts cannot play: the GStreamer element autoaudiosink is missing. Install GStreamer good plugins, then restart AgentsCommander:\n" +
    "- Arch: sudo pacman -S gst-plugins-good\n" +
    "- Debian/Ubuntu: sudo apt install gstreamer1.0-plugins-good\n" +
    "- Fedora: sudo dnf install gstreamer1-plugins-good";
  const soundButton = () =>
    document.body.querySelector<HTMLButtonElement>('[data-ac-testid="actionBar.sounds"]')!;
  const flush = () => new Promise((r) => setTimeout(r, 0));
  const expectButton = (state: string, label: string) => {
    const button = soundButton();
    expect(button.getAttribute("data-ac-state")).toBe(state);
    expect(button.title).toBe(label);
    expect(button.getAttribute("aria-label")).toBe(label);
  };
  const expectOneSinkToast = () => {
    expect(toastStore.items).toHaveLength(1);
    expect(toastStore.items[0]?.tag).toBe("audio-sink-missing");
    expect(toastStore.items[0]?.kind).toBe("warning");
    expect(toastStore.items[0]?.message).toBe(MESSAGE);
  };

  afterEach(() => {
    toastStore.clear();
    __setAudioSinkStatusForTests("unknown");
    document.body.innerHTML = "";
    vi.clearAllMocks();
    mockState.settings = { soundsEnabled: true, themeLight: true, specBoardEnabled: false };
  });

  it("shows the alert state when sounds are on and the sink is missing", () => {
    __setAudioSinkStatusForTests("missing");
    const { dispose } = renderActionBar();
    expectButton("alert", ALERT_LABEL);
    expect(soundButton().getAttribute("class")).toBe("toolbar-gear-btn ");
    expect(soundButton().getAttribute("aria-pressed")).toBe("false");
    expect(soundButton().textContent).toBe("🔊");
    dispose();
  });

  it("follows the sink status without a re-render", () => {
    const { dispose } = renderActionBar();
    expectButton("audible", "Mute all app sounds");
    __setAudioSinkStatusForTests("missing");
    expectButton("alert", ALERT_LABEL);
    __setAudioSinkStatusForTests("ok");
    expectButton("audible", "Mute all app sounds");
    dispose();
  });

  it("a click in alert shows the sticky toast before it mutes", async () => {
    __setAudioSinkStatusForTests("missing");
    const spy = vi.spyOn(toastStore, "warning");
    const { dispose } = renderActionBar();
    soundButton().click();
    await flush();
    expectOneSinkToast();
    expect(setSoundsEnabled).toHaveBeenCalledWith(false);
    expect(SettingsAPI.setSoundsEnabled).toHaveBeenCalledWith(false);
    expect(spy.mock.invocationCallOrder[0]).toBeLessThan(
      vi.mocked(setSoundsEnabled).mock.invocationCallOrder[0]!,
    );
    spy.mockRestore();
    dispose();
  });

  it("two clicks in alert keep one toast", async () => {
    __setAudioSinkStatusForTests("missing");
    const { dispose } = renderActionBar();
    soundButton().click();
    await flush();
    soundButton().click();
    await flush();
    expectOneSinkToast();
    dispose();
  });

  it("sounds off with a missing sink stays muted and unmutes without a toast", async () => {
    mockState.settings = { soundsEnabled: false, themeLight: true, specBoardEnabled: false };
    __setAudioSinkStatusForTests("missing");
    const { dispose } = renderActionBar();
    expectButton("muted", "Unmute app sounds");
    expect(soundButton().getAttribute("class")).toBe("toolbar-gear-btn active");
    soundButton().click();
    await flush();
    expect(toastStore.items).toHaveLength(0);
    expect(setSoundsEnabled).toHaveBeenCalledWith(true);
    dispose();
  });

  it.each(["ok", "unknown"] as const)("sounds on with sink %s is audible", (sink) => {
    __setAudioSinkStatusForTests(sink);
    const { dispose } = renderActionBar();
    expectButton("audible", "Mute all app sounds");
    dispose();
  });

  it("a failed mute save reverts, reports and keeps the sticky toast", async () => {
    __setAudioSinkStatusForTests("missing");
    vi.mocked(SettingsAPI.setSoundsEnabled).mockRejectedValueOnce(new Error("boom"));
    const { dispose } = renderActionBar();
    soundButton().click();
    await flush();
    expect(vi.mocked(setSoundsEnabled).mock.calls).toEqual([[false], [true]]);
    expect(soundButton().getAttribute("data-ac-state")).toBe("alert");
    expect(document.body.textContent).toContain("Failed to mute sounds: boom");
    expect(document.body.querySelector(".toast-error")?.textContent).toContain("mute sounds");
    expectOneSinkToast();
    dispose();
  });

  it("settings not loaded is disabled even with a missing sink", () => {
    mockState.settings = null;
    __setAudioSinkStatusForTests("missing");
    const { dispose } = renderActionBar();
    expect(soundButton().getAttribute("data-ac-state")).toBe("disabled");
    dispose();
  });
});

describe("ActionBar #5061 P06 new-project dialog parity", () => {
  afterEach(() => {
    document.body.innerHTML = "";
    mockState.isBrowser = false;
    vi.clearAllMocks();
  });

  const count = (selector: string) => document.body.querySelectorAll(selector).length;
  const notice = '[data-ac-testid="project.browserCreateNotice.overlay"]';
  const noticeDialog = '[data-ac-testid="project.browserCreateNotice.dialog"]';
  const confirmOverlay = '[data-ac-testid="project.createConfirm.overlay"]';
  const confirmDialog = '[data-ac-testid="project.createConfirm.dialog"]';

  function openNewProject() {
    const newOpen = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.newOpen"]'
    );
    if (!newOpen) throw new Error("new/open dropdown button not rendered");
    newOpen.click();
    const item = document.body.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.menu.newProject"]'
    );
    if (!item) throw new Error("new project menu item not rendered");
    item.click();
  }

  it("browser: one notice overlay and dialog, dismissed once, without picker or creation", () => {
    mockState.isBrowser = true;
    const { dispose } = renderActionBar();
    openNewProject();
    expect(count(notice)).toBe(1);
    expect(count(noticeDialog)).toBe(1);
    expect(count(`${notice} ${noticeDialog}`)).toBe(1);
    const dismiss = document.body.querySelectorAll<HTMLButtonElement>(
      '[data-ac-testid="project.browserCreateNotice.dismiss"]'
    );
    expect(dismiss).toHaveLength(1);
    dismiss[0].click();
    expect(count(notice)).toBe(0);
    expect(count(noticeDialog)).toBe(0);
    expect(projectStore.pickAndCheck).toHaveBeenCalledTimes(0);
    expect(projectStore.createAndLoad).toHaveBeenCalledTimes(0);
    dispose();
  });

  it("desktop: one picker and one creation, no notice or confirm", async () => {
    vi.mocked(projectStore.pickAndCheck).mockResolvedValue({
      picked: "C:\\Projects\\P06",
      hasWorkspace: false,
      loadError: null,
    });
    const { dispose } = renderActionBar();
    openNewProject();
    await vi.waitFor(() => expect(projectStore.createAndLoad).toHaveBeenCalledTimes(1));
    expect(projectStore.pickAndCheck).toHaveBeenCalledTimes(1);
    expect(projectStore.createAndLoad).toHaveBeenCalledWith("C:\\Projects\\P06");
    expect(count(notice)).toBe(0);
    expect(count(noticeDialog)).toBe(0);
    expect(count(confirmOverlay) + count(confirmDialog)).toBe(0);
    dispose();
  });
});

describe("ActionBar #5339 project open/new errors", () => {
  afterEach(() => {
    document.body.innerHTML = "";
    vi.clearAllMocks();
  });

  function clickMenu(item: string) {
    document.body.querySelector<HTMLButtonElement>('[data-ac-testid="actionBar.newOpen"]')?.click();
    const el = document.body.querySelector<HTMLButtonElement>(`[data-ac-testid="${item}"]`);
    if (!el) throw new Error(`${item} not rendered`);
    el.click();
  }
  const toastText = () => document.body.querySelector(".toast-error")?.textContent;

  it("10a open: shows the load error", async () => {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const { ProjectAPI } = await import("../../shared/ipc");
    vi.mocked(open).mockResolvedValue("C:\\Projects\\Dup");
    vi.mocked(ProjectAPI.checkPath).mockResolvedValue(true);
    vi.mocked(projectStore.loadProject).mockResolvedValue("dup error");
    const { dispose } = renderActionBar();
    clickMenu("actionBar.menu.openProject");
    await vi.waitFor(() => expect(toastText()).toBe("dup error"));
    dispose();
  });

  it("10d open: a folder without .ac/ shows a warning", async () => {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const { ProjectAPI } = await import("../../shared/ipc");
    vi.mocked(open).mockResolvedValue("C:\\Projects\\Empty");
    vi.mocked(ProjectAPI.checkPath).mockResolvedValue(false);
    const { dispose } = renderActionBar();
    clickMenu("actionBar.menu.openProject");
    await vi.waitFor(() =>
      expect(document.body.querySelector(".toast-warning")?.textContent).toBe(
        "No AC project found in this folder (.ac/ not found)",
      ),
    );
    expect(toastText()).toBeUndefined();
    dispose();
  });

  it("10b new on existing workspace: shows the load error, no creation", async () => {
    vi.mocked(projectStore.pickAndCheck).mockResolvedValue({
      picked: "C:\\Projects\\Dup",
      hasWorkspace: true,
      loadError: "dup error",
    });
    const { dispose } = renderActionBar();
    clickMenu("actionBar.menu.newProject");
    await vi.waitFor(() => expect(toastText()).toBe("dup error"));
    expect(projectStore.createAndLoad).not.toHaveBeenCalled();
    dispose();
  });

  it("10c new: shows the createAndLoad rejection", async () => {
    vi.mocked(projectStore.pickAndCheck).mockResolvedValue({
      picked: "C:\\Projects\\Dup",
      hasWorkspace: false,
      loadError: null,
    });
    vi.mocked(projectStore.createAndLoad).mockRejectedValue("dup error");
    const { dispose } = renderActionBar();
    clickMenu("actionBar.menu.newProject");
    await vi.waitFor(() => expect(toastText()).toBe("dup error"));
    dispose();
  });
});
