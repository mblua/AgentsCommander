// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ScreenshotOverlayState } from "./shared/types";

const mocks = vi.hoisted(() => ({ disposers: [] as (() => void)[] }));

// `main.tsx` discards each root's disposer, so keep it here for cleanup.
vi.mock("solid-js/web", async (importOriginal) => {
  const actual = await importOriginal<typeof import("solid-js/web")>();
  return {
    ...actual,
    render: (...args: Parameters<typeof actual.render>) => {
      const dispose = actual.render(...args);
      mocks.disposers.push(dispose);
      return dispose;
    },
  };
});
vi.mock("./shared/platform", () => ({ isTauri: true, isBrowser: false, isWindows: false }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
  emit: vi.fn(async () => undefined),
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "test-window" }),
}));
vi.mock("./shared/automation-bridge", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./shared/automation-bridge")>()),
  initAutomationBridge: vi.fn(async () => undefined),
}));
vi.mock("./shared/log-level", () => ({ initLogLevelForWindow: vi.fn(async () => undefined) }));
vi.mock("./shared/ipc-blackbox", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./shared/ipc-blackbox")>()),
  installIpcBlackBox: vi.fn(async () => undefined),
  harvestIpcBlackBox: vi.fn(async () => undefined),
}));

const storage = (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage;
const originalUrl = window.location.href;
const addWindowListener = window.addEventListener.bind(window);
let cleanups: (() => void)[] = [];

beforeEach(() => {
  vi.resetModules();
  cleanups = [];
  mocks.disposers.length = 0;
  vi.stubGlobal("localStorage", storage);
  storage.setItem("agentscommander.language", "es");
  vi.spyOn(window, "focus").mockImplementation(() => undefined);
  vi.spyOn(window, "addEventListener").mockImplementation(
    (
      type: string,
      listener: EventListenerOrEventListenerObject,
      options?: boolean | AddEventListenerOptions,
    ) => {
      cleanups.push(() => window.removeEventListener(type, listener, options));
      addWindowListener(type, listener, options);
    },
  );
  const root = document.createElement("div");
  root.id = "root";
  document.body.append(root);
});

afterEach(() => {
  for (const dispose of mocks.disposers) dispose();
  for (const cleanup of cleanups.reverse()) cleanup();
  document.getElementById("root")?.remove();
  delete document.documentElement.dataset.window;
  window.history.replaceState({}, "", originalUrl);
  storage.clear();
  vi.doUnmock("./main/App");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function useFakeTransport() {
  const { installBrowserDomStubs, waitFor } = await import("./shared/testing/ui-harness");
  cleanups.push(installBrowserDomStubs());
  const { FakeTransport } = await import("./shared/testing/fake-transport");
  const { __setTransportForTests } = await import("./shared/ipc");
  const fake = new FakeTransport();
  cleanups.push(__setTransportForTests(fake));
  return { fake, waitFor };
}

it("starts the real screenshot overlay in the saved language", async () => {
  window.history.replaceState(
    {},
    "",
    "?window=screenshot-overlay&captureId=abc-123&monitorId=0",
  );
  const { fake, waitFor } = await useFakeTransport();
  const overlay: ScreenshotOverlayState = {
    captureId: "abc-123",
    monitorId: 0,
    monitorX: 0,
    monitorY: 0,
    width: 400,
    height: 300,
    scaleFactor: 1,
    imageDataUrl:
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAA" +
      "C0lEQVR42mNk+M8AAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
    sessionId: "s1",
    sessionName: "test session",
    targetDirectory: "/test",
  };
  fake.resolve("screenshot_get_overlay_state", overlay);
  fake.resolve("screenshot_cancel_capture", undefined);

  const { language } = await import("./shared/language");
  await import("./main");

  const root = document.getElementById("root");
  expect(root?.querySelector('[data-ac-testid="screenshotOverlay.root"]')).not.toBeNull();
  await waitFor(() => expect(root?.querySelector("canvas")?.width).toBe(400));
  expect(root?.textContent).not.toContain("Something went wrong in this window.");
  expect(language()).toBe("es");
}, 60_000);

it("applies the saved language before the main window first renders", async () => {
  window.history.replaceState({}, "", "/");
  await useFakeTransport();
  const { language } = await import("./shared/language");
  const rendered: string[] = [];
  vi.doMock("./main/App", () => ({
    default: () => {
      rendered.push(language());
      return <div data-ac-testid="main.language.probe" />;
    },
  }));

  await import("./main");

  expect(document.querySelector('[data-ac-testid="main.language.probe"]')).not.toBeNull();
  expect(rendered).toEqual(["es"]);
}, 60_000);
