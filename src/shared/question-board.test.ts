// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";

const platform = vi.hoisted(() => ({ isTauri: true }));
vi.mock("./platform", () => ({
  get isTauri() {
    return platform.isTauri;
  },
  isBrowser: false,
}));

import { createQuestionBoardAPI, type QuestionBoardChanged } from "./question-board";

type Call = { cmd: string; args?: Record<string, unknown> };

function fakeTransport() {
  const calls: Call[] = [];
  const listens: string[] = [];
  const unlisten = vi.fn();
  return {
    calls,
    listens,
    unlisten,
    transport: {
      invoke: async <T>(cmd: string, args?: Record<string, unknown>) => {
        calls.push(args === undefined ? { cmd } : { cmd, args });
        return undefined as T;
      },
      listen: async <T>(event: string, _cb: (payload: T) => void) => {
        listens.push(event);
        return unlisten;
      },
    },
  };
}

afterEach(() => {
  platform.isTauri = true;
  vi.restoreAllMocks();
  sessionStorage.clear();
});

describe("createQuestionBoardAPI", () => {
  it("sends each command name with its exact args", async () => {
    const fake = fakeTransport();
    const api = createQuestionBoardAPI(fake.transport);
    await api.status();
    await api.open();
    await api.list();
    await api.setRoomHidden("abc", true);
    await api.setRoomHidden("abc", false);
    await api.answer(7, ["A", "B"], "note");
    await api.close(8);
    await api.reopen(9);
    expect(fake.calls).toEqual([
      { cmd: "question_board_status" },
      { cmd: "question_board_open" },
      { cmd: "question_board_list" },
      { cmd: "question_board_set_room_hidden", args: { roomKey: "abc", hidden: true } },
      { cmd: "question_board_set_room_hidden", args: { roomKey: "abc", hidden: false } },
      { cmd: "question_board_answer", args: { id: 7, picked: ["A", "B"], text: "note" } },
      { cmd: "question_board_close", args: { id: 8 } },
      { cmd: "question_board_reopen", args: { id: 9 } },
    ]);
  });

  it("open(target) names its filters and reportView sends what the page shows", async () => {
    const fake = fakeTransport();
    const api = createQuestionBoardAPI(fake.transport);
    await api.open({ project: "Foo", room: "room-1-x" });
    await api.open({ project: "Foo" });
    await api.reportView("Foo", "");
    expect(fake.calls).toEqual([
      { cmd: "question_board_open", args: { project: "Foo", room: "room-1-x" } },
      { cmd: "question_board_open", args: { project: "Foo", room: undefined } },
      { cmd: "question_board_view_changed", args: { project: "Foo", room: "" } },
    ]);
  });

  it("onView listens to question_board_view", async () => {
    const fake = fakeTransport();
    const unlisten = await createQuestionBoardAPI(fake.transport).onView(() => undefined);
    expect(fake.listens).toEqual(["question_board_view"]);
    expect(unlisten).toBe(fake.unlisten);
  });

  it("onChanged listens to question_board_changed", async () => {
    const fake = fakeTransport();
    const api = createQuestionBoardAPI(fake.transport);
    const unlisten = await api.onChanged((_s: QuestionBoardChanged) => {});
    expect(fake.listens).toEqual(["question_board_changed"]);
    expect(unlisten).toBe(fake.unlisten);
  });

  it("open() in browser mode opens ?window=questions in a new tab with the token", async () => {
    platform.isTauri = false;
    const token = "0123abcd-0123-4abc-8def-0123456789ab";
    sessionStorage.setItem("remoteToken", token);
    const open = vi.spyOn(window, "open").mockImplementation(() => null);
    const fake = fakeTransport();
    await expect(createQuestionBoardAPI(fake.transport).open()).resolves.toBeUndefined();
    expect(open).toHaveBeenCalledWith(
      "/?window=questions&remoteToken=" + encodeURIComponent(token),
      "_blank",
      "noopener",
    );
    expect(fake.calls).toEqual([]);
  });

  it("open(view) in browser mode adds both names to the new tab, not view=app", async () => {
    platform.isTauri = false;
    const open = vi.spyOn(window, "open").mockImplementation(() => null);
    const fake = fakeTransport();
    const view = { project: "Diseño & Añil", room: "room-1-x=y #ó+%26" };
    await createQuestionBoardAPI(fake.transport).open(view);
    const url = new URL(String(open.mock.calls[0][0]), "http://localhost");
    expect(Object.fromEntries(url.searchParams)).toEqual({
      window: "questions", remoteToken: "", ...view,
    });
    expect(fake.calls).toEqual([]);
  });

  it("open(project) in browser mode leaves the room out of the new tab", async () => {
    platform.isTauri = false;
    const open = vi.spyOn(window, "open").mockImplementation(() => null);
    const fake = fakeTransport();
    await createQuestionBoardAPI(fake.transport).open({ project: "Diseño & Añil" });
    const url = new URL(String(open.mock.calls[0][0]), "http://localhost");
    expect(Object.fromEntries(url.searchParams)).toEqual({
      window: "questions", remoteToken: "", project: "Diseño & Añil",
    });
    expect(fake.calls).toEqual([]);
  });
});

describe("QuestionBoardAPI", () => {
  it("onConnected filters connection state and returns the transport cleanup", async () => {
    vi.resetModules();
    const stop = vi.fn();
    const listen = vi.fn(async (_cb: (s: { state: string; generation: number }) => void) => stop);
    vi.doMock("./ipc", () => ({ onTransportConnectionState: listen }));
    try {
      const { QuestionBoardAPI } = await import("./question-board");
      const connected = vi.fn();
      const unlisten = await QuestionBoardAPI.onConnected(connected);
      expect(listen).toHaveBeenCalledTimes(1);
      const notify = listen.mock.calls[0][0];
      notify({ state: "disconnected", generation: 1 });
      expect(connected).not.toHaveBeenCalled();
      notify({ state: "connected", generation: 2 });
      expect(connected).toHaveBeenCalledTimes(1);
      unlisten();
      expect(stop).toHaveBeenCalledTimes(1);
    } finally {
      vi.doUnmock("./ipc");
      vi.resetModules();
    }
  });

  it("imports without throwing when ./ipc has no transport; status() rejects", async () => {
    vi.resetModules();
    vi.doMock("./ipc", () => ({}));
    try {
      const mod = await import("./question-board");
      await expect(mod.QuestionBoardAPI.status()).rejects.toBeDefined();
    } finally {
      vi.doUnmock("./ipc");
      vi.resetModules();
    }
  });
});
