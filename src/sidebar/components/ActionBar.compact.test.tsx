// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
import { settingsStore } from "../../shared/stores/settings";
import { setSidebarCompactMode, sidebarCompact } from "../../shared/sidebar-compact";

const platform = vi.hoisted(() => ({ isBrowser: true }));

vi.mock("../../shared/platform", async (importOriginal) => ({
  ...await importOriginal<typeof import("../../shared/platform")>(),
  get isBrowser() { return platform.isBrowser; },
  get isTauri() { return !platform.isBrowser; },
}));

// Compact composition. D11 makes a mode change a no-op without
// a registered host, so every compact arm installs one through the phase-2
// harness first. No prop is passed to ActionBar: the component reads the
// module-level signal directly, and a test that passed a prop would not
// compile against the unchanged `Component` signature.

const COMPACT_TEST_IDS = ["actionBar.theme", "actionBar.settings"] as const;

const EXPANDED_ONLY_TEST_IDS = [
  "actionBar.newOpen",
  "actionBar.specBoard",
  "actionBar.home",
  "sidebar.questionBoard",
  "actionBar.sortCoordinators",
  "actionBar.sounds",
  "actionBar.categories",
  "actionBar.pinSelectedWorkgroup",
  "actionBar.resourceMonitor",
] as const;

function setup(overrides: Partial<AppSettings> = {}): FakeTransport {
  const fake = new FakeTransport();
  fake.resolve(
    "get_settings",
    baseSettings({ contextHistoryEnabled: true, ...overrides }),
  );
  fake.resolve("get_resource_snapshot", null);
  fake.resolve("question_board_status", { openCount: 1, hasBlocking: false, rooms: [] });
  return fake;
}

function gearButtons(root: ParentNode): HTMLButtonElement[] {
  return Array.from(root.querySelectorAll<HTMLButtonElement>(".toolbar-gear-btn"));
}

describe("ActionBar compact composition", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    platform.isBrowser = true;
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    vi.restoreAllMocks();
  });

  it("renders exactly the theme and settings controls while compact", async () => {
    // The flag is on for this arm on purpose: "specBoard included whatever the
    // flag says" is only proved if the hidden control was present expanded.
    const fake = setup({ specBoardEnabled: true });
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    try {
      await settingsStore.load();
      await waitFor(() => expect(gearButtons(rendered.root)).toHaveLength(10));

      registerCompactHostForTests();
      setSidebarCompactMode(true);
      expect(sidebarCompact()).toBe(true);

      await waitFor(() => expect(gearButtons(rendered.root)).toHaveLength(2));
      expect(
        gearButtons(rendered.root).map((button) => button.getAttribute("data-ac-testid")),
      ).toEqual([...COMPACT_TEST_IDS]);
      for (const testId of EXPANDED_ONLY_TEST_IDS) {
        expect(rendered.root.querySelector(`[data-ac-testid="${testId}"]`)).toBeNull();
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps only Settings on compact desktop and restores the other controls", async () => {
    platform.isBrowser = false;
    const fake = setup({ specBoardEnabled: true });
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    const ids = () => gearButtons(rendered.root).map((button) => button.dataset.acTestid);
    const trigger = () => rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="actionBar.resourceMonitor"]',
    )!;
    const menu = () => rendered.root.querySelector('[data-ac-testid="actionBar.views"]');
    const expanded = [
      "actionBar.specBoard",
      "actionBar.home",
      "sidebar.questionBoard",
      "actionBar.sortCoordinators",
      "actionBar.sounds",
      "actionBar.categories",
      "actionBar.pinSelectedWorkgroup",
      "actionBar.resourceMonitor",
      "actionBar.settings",
    ];
    try {
      await settingsStore.load();
      await waitFor(() => expect(ids()).toEqual(expanded));
      const buttons = () =>
        rendered.root.querySelectorAll('[data-ac-testid="sidebar.questionBoard"]');
      const board = () => buttons().item(0);
      expect(buttons()).toHaveLength(1);
      await waitFor(() => expect(board()?.textContent).toBe("1"));
      expect(rendered.root.textContent).not.toContain("Questions");
      registerCompactHostForTests();
      trigger().click();
      expect(menu()).not.toBeNull();
      setSidebarCompactMode(true);
      await waitFor(() => expect(ids()).toEqual(["actionBar.settings"]));
      expect(menu()).toBeNull();
      await waitFor(() => expect(document.activeElement).toBe(gearButtons(rendered.root)[0]));
      expect(buttons()).toHaveLength(0);
      expect(rendered.root.textContent).not.toContain("Questions");
      expect(rendered.root.querySelector(".action-bar-expanded")).toBeNull();
      fake.resolve("question_board_status", { openCount: 2, hasBlocking: true, rooms: [] });
      setSidebarCompactMode(false);
      await waitFor(() => expect(ids()).toEqual(expanded));
      expect(trigger().getAttribute("aria-expanded")).toBe("false");
      expect(menu()).toBeNull();
      await waitFor(() => expect(board()?.textContent).toBe("2"));
      expect(buttons()).toHaveLength(1);
      expect(rendered.root.textContent).not.toContain("Questions");
      expect(board()?.closest(".action-bar-expanded")).not.toBeNull();
      expect(fake.callsFor("question_board_status")).toHaveLength(2);
      fake.setConnectionState({ state: "connected", generation: 2 });
      await waitFor(() => expect(fake.callsFor("question_board_status")).toHaveLength(3));
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps nine toolbar buttons expanded with Spec Board disabled", async () => {
    const fake = setup({ specBoardEnabled: false });
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    try {
      await settingsStore.load();
      await waitFor(() => expect(gearButtons(rendered.root)).toHaveLength(9));
      expect(rendered.root.querySelector('[data-ac-testid="actionBar.specBoard"]')).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("places questions after Home in the expanded browser toolbar", async () => {
    const fake = setup({ specBoardEnabled: true });
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    try {
      await settingsStore.load();
      await waitFor(() => expect(gearButtons(rendered.root)).toHaveLength(10));
      const buttons = gearButtons(rendered.root);
      expect(buttons.map((button) => button.dataset.acTestid)).toEqual([
        ...EXPANDED_ONLY_TEST_IDS.slice(1),
        ...COMPACT_TEST_IDS,
      ]);
      expect(rendered.root.querySelectorAll('[data-ac-testid="sidebar.questionBoard"]'))
        .toHaveLength(1);
      expect(rendered.root.textContent).not.toContain("Questions");
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the settings hint as a toast if the desktop board cannot open", async () => {
    platform.isBrowser = false;
    const fake = setup();
    fake.reject("question_board_open", "raw backend failure");
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    try {
      await settingsStore.load();
      const board = rendered.root.querySelector<HTMLButtonElement>(
        '[data-ac-testid="sidebar.questionBoard"]',
      );
      board!.click();
      const hint = "Enable the web server in Settings to open the question board.";
      await waitFor(() => expect(rendered.root.querySelector(".toast-error")?.textContent)
        .toBe(hint));
      expect(rendered.root.textContent?.split(hint)).toHaveLength(2);
      expect(rendered.root.innerHTML).not.toContain("raw backend failure");
      expect(fake.callsFor("question_board_open")).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("resizes neither surviving button and adds no inline sizing while compact", async () => {
    const fake = setup();
    const rendered = renderWithFakeTransport(() => <ActionBar />, fake);
    try {
      registerCompactHostForTests();
      setSidebarCompactMode(true);
      await waitFor(() => expect(gearButtons(rendered.root)).toHaveLength(2));

      for (const testId of COMPACT_TEST_IDS) {
        const button = rendered.root.querySelector<HTMLButtonElement>(
          `[data-ac-testid="${testId}"]`,
        );
        expect(button).not.toBeNull();
        expect(button!.classList.contains("toolbar-gear-btn")).toBe(true);
        expect(button!.className.trim()).toBe("toolbar-gear-btn");
        expect(button!.getAttribute("style")).toBeNull();
      }
    } finally {
      rendered.cleanup();
    }
  });
});
