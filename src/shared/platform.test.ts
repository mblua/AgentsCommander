// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// #5886 D11: the question board page never uses Tauri IPC, even inside a Tauri webview.
type TauriWindow = Window & { __TAURI_INTERNALS__?: unknown };

beforeEach(() => {
  vi.resetModules();
  (window as TauriWindow).__TAURI_INTERNALS__ = {};
});

afterEach(() => {
  delete (window as TauriWindow).__TAURI_INTERNALS__;
  history.replaceState(null, "", "/");
  vi.doUnmock("./transport-tauri");
  vi.doUnmock("./transport-ws");
});

const isTauriAt = async (url: string): Promise<boolean> => {
  history.replaceState(null, "", url);
  return (await import("./platform")).isTauri;
};

describe("isTauri", () => {
  it("is false on the questions page even with Tauri internals", async () => {
    expect(await isTauriAt("/?window=questions")).toBe(false);
  });

  it("is true for another window with Tauri internals", async () => {
    expect(await isTauriAt("/?window=sidebar")).toBe(true);
  });

  it("is false without Tauri internals", async () => {
    delete (window as TauriWindow).__TAURI_INTERNALS__;
    expect(await isTauriAt("/?window=sidebar")).toBe(false);
  });
});

describe("transport on the questions page", () => {
  it("constructs WsTransport and never calls TauriTransport.create", async () => {
    const created: string[] = [];
    const fake = {
      invoke: async () => ({ openCount: 0 }),
      listen: async () => () => undefined,
      connectionState: () => ({ state: "connected", generation: 0 }),
    };
    vi.doMock("./transport-tauri", () => ({
      TauriTransport: {
        create: () => {
          created.push("tauri");
          return fake;
        },
      },
    }));
    vi.doMock("./transport-ws", () => ({
      WsTransport: class {
        constructor() {
          created.push("ws");
          return fake;
        }
      },
    }));
    history.replaceState(null, "", "/?window=questions");
    await (await import("./question-board")).QuestionBoardAPI.status();
    expect(created).toEqual(["ws"]);
  });
});
