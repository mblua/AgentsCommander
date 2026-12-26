// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import BrowserApp from "./App";
import { FakeTransport } from "../shared/testing/fake-transport";
import type { WorkgroupGroupsConfig } from "../shared/types";
import {
  baseSettings,
  discovery,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../shared/testing/ui-harness";
import { liveSelection, SESSION_A } from "../shared/testing/session-selection";

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    element: HTMLElement | null = null;
    loadAddon(): void {}
    open(element: HTMLElement): void {
      this.element = element;
    }
    focus(): void {}
    dispose(): void {}
    write(): void {}
    scrollToBottom(): void {}
    paste(): void {}
    hasSelection(): boolean {
      return false;
    }
    getSelection(): string {
      return "";
    }
    attachCustomKeyEventHandler(): void {}
    onData(): { dispose: () => void } {
      return { dispose: () => {} };
    }
    onResize(): { dispose: () => void } {
      return { dispose: () => {} };
    }
  },
}));

vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit = vi.fn();
  },
}));

vi.mock("@xterm/addon-webgl", () => ({
  WebglAddon: class {
    onContextLoss = vi.fn();
    dispose = vi.fn();
  },
}));

vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

const projectPath = "C:\\Project";
const architectSession = session({
  id: SESSION_A,
  name: "wg-1-dev-team/architect",
  workingDirectory: `${projectPath}\\.ac\\wg-1-dev-team\\__agent_architect`,
  isCoordinator: true,
});

function browserDiscovery() {
  return discovery({
    teams: [
      {
        name: "dev-team",
        agents: ["architect", "dev-webpage-ui"],
        coordinator: "architect",
      },
    ],
    workgroups: [
      {
        name: "wg-1-dev-team",
        path: `${projectPath}\\.ac\\wg-1-dev-team`,
        task: null,
        taskTitle: "Browser UI tests",
        teamName: "dev-team",
        agents: [
          {
            name: "architect",
            path: architectSession.workingDirectory,
            repoPaths: [],
            isCoordinator: true,
          },
          {
            name: "dev-webpage-ui",
            path: `${projectPath}\\.ac\\wg-1-dev-team\\__agent_dev-webpage-ui`,
            repoPaths: [],
            isCoordinator: false,
          },
        ],
      },
    ],
  });
}

function groupsConfig(overrides: Partial<WorkgroupGroupsConfig> = {}): WorkgroupGroupsConfig {
  return {
    groups: overrides.groups ?? [],
    showAll: overrides.showAll ?? true,
    showUngrouped: overrides.showUngrouped ?? true,
    nonStop: overrides.nonStop ?? null,
  };
}

function setupBrowserTransport(
  fake: FakeTransport,
  settingsOverrides: Parameters<typeof baseSettings>[0] = {}
): void {
  fake.resolve(
    "get_settings",
    baseSettings({
      projectPaths: [projectPath],
      projectPath,
      telegramBots: [],
      ...settingsOverrides,
    })
  );
  fake.resolve("open_project", {
    path: projectPath,
    registered: true,
    created: false,
  });
  fake.resolve("discover_project", browserDiscovery());
  fake.resolve("get_project_groups", groupsConfig());
  fake.resolve("search_repos", []);
  fake.resolve("list_sessions", [architectSession]);
  fake.resolve("get_active_session", liveSelection(architectSession.id));
  fake.resolve("list_detached_sessions", []);
  fake.resolve("telegram_list_bridges", []);
  fake.resolve("pty_resize", undefined);
  fake.resolve("update_settings", undefined);
}

describe("BrowserApp workflow", () => {
  let cleanupDom: (() => void) | null = null;

  // jsdom's WebSocket is backed by the `ws` package, which throws
  // "ws does not work in the browser" when constructed. BrowserApp's real
  // WsTransport is created lazily (ipc.ts) and an async task can outlive a
  // test's cleanup — after the FakeTransport override is restored — and
  // construct it, surfacing that throw as an unhandled rejection that fails the
  // run even though every assertion passes. Stub WebSocket with an inert no-op
  // for the whole file so those stragglers can't crash it. File-scoped (vitest
  // isolates per file), so no restore is needed.
  beforeAll(() => {
    class NoopWebSocket {
      static readonly CONNECTING = 0;
      static readonly OPEN = 1;
      static readonly CLOSING = 2;
      static readonly CLOSED = 3;
      url: string;
      binaryType = "blob";
      readyState = 0;
      onopen: ((ev?: unknown) => void) | null = null;
      onmessage: ((ev?: unknown) => void) | null = null;
      onclose: ((ev?: unknown) => void) | null = null;
      onerror: ((ev?: unknown) => void) | null = null;
      constructor(url = "") {
        this.url = url;
      }
      send(): void {}
      close(): void {}
      addEventListener(): void {}
      removeEventListener(): void {}
    }
    globalThis.WebSocket = NoopWebSocket as unknown as typeof WebSocket;
  });

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    document.documentElement.classList.remove("light-theme");
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.documentElement.classList.remove("light-theme");
  });

  it("loads sidebar and terminal panes from fake transport", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake);

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() => {
        expect(rendered.root.querySelector(".browser-layout")).not.toBeNull();
        expect(rendered.root.querySelector(".browser-sidebar")).not.toBeNull();
        expect(rendered.root.querySelector(".browser-terminal")).not.toBeNull();
        // Web defaults to the sidebar on the right (mirrors desktop).
        expect(
          rendered.root.querySelector(".sidebar-body")?.getAttribute("data-rail-side")
        ).toBe("right");
        expect(
          rendered.root.querySelector(".browser-layout")
            ?.classList.contains("browser-sidebar-right")
        ).toBe(true);
        expect(rendered.root.querySelector(".workgroup-group-rail")).not.toBeNull();
        expect(rendered.root.textContent).toContain("wg-1-dev-team");
        expect(rendered.root.textContent).toContain("architect");
      });

      expect(fake.callsFor("get_settings").length).toBeGreaterThan(0);
      expect(fake.lastCall("open_project")?.args).toEqual({ path: projectPath });
      expect(fake.lastCall("discover_project")?.args).toEqual({ path: projectPath });
      expect(fake.callsFor("list_sessions").length).toBeGreaterThan(0);
      expect(fake.callsFor("get_active_session").length).toBeGreaterThan(0);
      expect(fake.callsFor("list_detached_sessions").length).toBeGreaterThan(0);
    } finally {
      rendered.cleanup();
    }
  });

  it("applies project_groups_updated events to the groups rail without reloading", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake);

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() => {
        expect(
          rendered.root.querySelector('[data-ac-testid="workgroupGroups.button.all"]')
        ).not.toBeNull();
        expect(fake.callsFor("discover_project")).toHaveLength(1);
        expect(fake.callsFor("get_project_groups")).toHaveLength(1);
      });
      fake.clearCalls();

      fake.emitFromBackend("project_groups_updated", {
        projectPath,
        config: groupsConfig({
          showUngrouped: false,
          groups: [{ id: "live", name: "Live synced", regex: "^wg-1-dev-team$" }],
        }),
      });

      await waitFor(() => {
        const liveButton = rendered.root.querySelector<HTMLElement>(
          '[data-ac-testid="workgroupGroups.button.live"]'
        );
        expect(liveButton).not.toBeNull();
        expect(liveButton?.textContent).toContain("Live synced");
        expect(liveButton?.textContent).toContain("1/1");
      });

      expect(fake.callsFor("discover_project")).toHaveLength(0);
      expect(fake.callsFor("get_project_groups")).toHaveLength(0);
    } finally {
      rendered.cleanup();
    }
  });

  it("updates sidebar width when the divider is dragged (left sidebar)", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake, { mainSidebarSide: "left" });

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      // Wait until the persisted "left" side has been applied — the divider
      // captures the side at mousedown, so dragging before it loads would use
      // the default ("right").
      await waitFor(() =>
        expect(
          rendered.root.querySelector(".sidebar-body")?.getAttribute("data-rail-side")
        ).toBe("left")
      );

      const sidebar = rendered.root.querySelector(".browser-sidebar") as HTMLElement;
      const divider = rendered.root.querySelector(".browser-divider") as HTMLElement;
      expect(sidebar.style.width).toBe("300px");

      divider.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
      document.dispatchEvent(
        new MouseEvent("mousemove", { bubbles: true, cancelable: true, clientX: 480 })
      );
      document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, cancelable: true }));

      // Left sidebar grows directly with clientX.
      expect(sidebar.style.width).toBe("480px");
    } finally {
      rendered.cleanup();
    }
  });

  it(
    "updates sidebar width with mirrored math when the divider is dragged (right sidebar)",
    async () => {
      const fake = new FakeTransport();
      setupBrowserTransport(fake); // default: right

      const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
      try {
        await waitFor(() =>
          expect(
            rendered.root.querySelector(".browser-layout")
              ?.classList.contains("browser-sidebar-right")
          ).toBe(true)
        );

        const sidebar = rendered.root.querySelector(".browser-sidebar") as HTMLElement;
        const divider = rendered.root.querySelector(".browser-divider") as HTMLElement;
        expect(sidebar.style.width).toBe("300px");

        divider.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
        document.dispatchEvent(
          new MouseEvent("mousemove", { bubbles: true, cancelable: true, clientX: 480 })
        );
        document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, cancelable: true }));

        // Right sidebar grows as the pointer moves toward it: innerWidth - clientX.
        const expected = window.innerWidth - 480;
        expect(sidebar.style.width).toBe(`${expected}px`);
      } finally {
        rendered.cleanup();
      }
    }
  );

  it("toggles the sidebar side from the web control and persists mainSidebarSide", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake); // default: right

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      // Starts on the right by default.
      await waitFor(() =>
        expect(
          rendered.root.querySelector(".browser-layout")
            ?.classList.contains("browser-sidebar-right")
        ).toBe(true)
      );

      const toggle = rendered.root.querySelector<HTMLButtonElement>(
        '[data-ac-testid="browser.sidebarSideToggle"]'
      );
      expect(toggle).not.toBeNull();

      fake.clearCalls();
      toggle!.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));

      // Layout + inner rail flip to the left.
      await waitFor(() => {
        expect(
          rendered.root.querySelector(".browser-layout")
            ?.classList.contains("browser-sidebar-right")
        ).toBe(false);
        expect(
          rendered.root.querySelector(".sidebar-body")?.getAttribute("data-rail-side")
        ).toBe("left");
      });

      // The new side is written through to the shared mainSidebarSide setting.
      await waitFor(() => expect(fake.callsFor("update_settings").length).toBeGreaterThan(0));
      const persisted = fake.lastCall("update_settings")?.args as
        | { newSettings?: { mainSidebarSide?: string } }
        | undefined;
      expect(persisted?.newSettings?.mainSidebarSide).toBe("left");
    } finally {
      rendered.cleanup();
    }
  });

  it("applies persisted light theme while children are embedded", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake, { themeLight: true });

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() => expect(fake.callsFor("get_settings").length).toBeGreaterThan(0));
      expect(document.documentElement.classList.contains("light-theme")).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });

  it("corrects a stale light theme to the persisted dark setting", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake, { themeLight: false });
    // Simulate a leftover light-theme class (e.g. HMR / prior state). The
    // corrective read after settings load must drive it back to dark.
    document.documentElement.classList.add("light-theme");

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(false)
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("paints dark on first mount without an optimistic light flash", async () => {
    const fake = new FakeTransport();
    // Dark default: no manual class add. BrowserApp must NOT optimistically
    // paint light before (or after) settings resolve.
    setupBrowserTransport(fake, { themeLight: false });

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() => expect(fake.callsFor("get_settings").length).toBeGreaterThan(0));
      expect(document.documentElement.classList.contains("light-theme")).toBe(false);
    } finally {
      rendered.cleanup();
    }
  });

  it("follows backend theme_changed events in browser mode", async () => {
    const fake = new FakeTransport();
    setupBrowserTransport(fake, { themeLight: false });
    document.documentElement.classList.add("light-theme");

    const rendered = renderWithFakeTransport(() => <BrowserApp />, fake);
    try {
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(false)
      );

      fake.emitFromBackend("theme_changed", { light: true });
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(true)
      );

      fake.emitFromBackend("theme_changed", { light: false });
      await waitFor(() =>
        expect(document.documentElement.classList.contains("light-theme")).toBe(false)
      );
    } finally {
      rendered.cleanup();
    }
  });
});
