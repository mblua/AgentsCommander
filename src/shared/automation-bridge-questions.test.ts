// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { initAutomationBridge, resetAutomationBridgeForTests } from "./automation-bridge";
import type { UiAutomationRequest } from "./types";

const ipc = vi.hoisted(() => ({
  AutomationAPI: {
    enabled: vi.fn(),
    frontendReady: vi.fn(async () => undefined),
    complete: vi.fn(async () => undefined),
    resetTerminalControllerForTests: vi.fn(),
  },
  onUiAutomationRequest: vi.fn(async (_listener: (request: UiAutomationRequest) => void) =>
    () => undefined),
}));

vi.mock("./platform", () => ({ isTauri: false, isQuestionsPage: true }));
vi.mock("./ipc", () => ipc);

const { AutomationAPI, onUiAutomationRequest } = ipc;

function domRect(x = 10, y = 20, width = 120, height = 30): DOMRect {
  return {
    x,
    y,
    width,
    height,
    top: y,
    right: x + width,
    bottom: y + height,
    left: x,
    toJSON: () => ({}),
  } as DOMRect;
}

function domRectList(rect: DOMRect): DOMRectList {
  const list = [rect] as unknown as DOMRectList;
  Object.defineProperty(list, "item", {
    configurable: true,
    value: (index: number) => list[index] ?? null,
  });
  return list;
}

function makeVisible<T extends HTMLElement>(element: T, rect = domRect()): T {
  Object.defineProperty(element, "getBoundingClientRect", {
    configurable: true,
    value: () => rect,
  });
  Object.defineProperty(element, "getClientRects", {
    configurable: true,
    value: () => domRectList(rect),
  });
  return element;
}

function addQuestionsRoot() {
  const root = makeVisible(document.createElement("div"));
  root.setAttribute("data-ac-testid", "questions.root");
  document.body.append(root);
}

function query(window: string) {
  // WebSocket requests omit the token carried by Tauri requests.
  return {
    requestId: "r1",
    window,
    action: "query",
    selector: "questions.root",
  } as unknown as UiAutomationRequest;
}

async function startListener() {
  AutomationAPI.enabled.mockResolvedValueOnce(true);
  await initAutomationBridge("questions");
  expect(onUiAutomationRequest).toHaveBeenCalledTimes(1);
  return onUiAutomationRequest.mock.calls[0][0];
}

function expectInactive() {
  expect(onUiAutomationRequest).not.toHaveBeenCalled();
  expect(AutomationAPI.frontendReady).not.toHaveBeenCalled();
  expect(AutomationAPI.complete).not.toHaveBeenCalled();
}

beforeEach(() => {
  resetAutomationBridgeForTests();
  vi.clearAllMocks();
});

afterEach(() => {
  document.body.replaceChildren();
});

describe("Questions automation bridge", () => {
  it("listens and announces the questions window when enabled", async () => {
    await startListener();
    expect(AutomationAPI.enabled).toHaveBeenCalledTimes(1);
    expect(AutomationAPI.frontendReady).toHaveBeenCalledTimes(1);
    expect(AutomationAPI.frontendReady).toHaveBeenCalledWith("questions");
  });

  it.each([
    { value: false },
    { value: "true" },
    { value: 1 },
    { value: {} },
    { value: [] },
  ])("stops after enabled returns $value", async ({ value }) => {
    AutomationAPI.enabled.mockResolvedValueOnce(value);
    await initAutomationBridge("questions");
    expect(AutomationAPI.enabled).toHaveBeenCalledTimes(1);
    expectInactive();
  });

  it("stops if the backend rejects the enabled check", async () => {
    AutomationAPI.enabled.mockRejectedValueOnce(new Error("unsupported command"));
    await initAutomationBridge("questions");
    expect(AutomationAPI.enabled).toHaveBeenCalledTimes(1);
    expectInactive();
  });

  it("completes a tokenless query through the registered listener", async () => {
    const listener = await startListener();
    addQuestionsRoot();
    listener(query("questions"));
    await vi.waitFor(() => expect(AutomationAPI.complete).toHaveBeenCalledTimes(1));
    expect(AutomationAPI.complete).toHaveBeenCalledWith(expect.objectContaining({
      ok: true,
      requestId: "r1",
      window: "questions",
    }));
  });

  it("ignores a request for the main window", async () => {
    const listener = await startListener();
    addQuestionsRoot();
    listener(query("main"));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(AutomationAPI.complete).not.toHaveBeenCalled();
  });

  it("does nothing in a plain browser even with an explicit questions label", async () => {
    vi.resetModules();
    vi.doMock("./platform", () => ({ isTauri: false, isQuestionsPage: false }));
    try {
      const bridge = await import("./automation-bridge");
      await bridge.initAutomationBridge("questions");
      expect(AutomationAPI.enabled).not.toHaveBeenCalled();
      expectInactive();
    } finally {
      vi.doUnmock("./platform");
      vi.resetModules();
    }
  });
});
