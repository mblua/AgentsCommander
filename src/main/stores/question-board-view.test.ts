import { beforeEach, describe, expect, it, vi } from "vitest";
import type { WebBrowserSnapshot } from "../../shared/ipc";
import type { QuestionBoardView } from "../../shared/question-board";

const events = vi.hoisted(() => ({
  state: (_snapshot: unknown): void => undefined,
  openRequested: (_snapshot: unknown): void => undefined,
  view: (_view: unknown): void => undefined,
  off: { state: () => undefined, openRequested: () => undefined, view: () => undefined },
}));

vi.mock("../../shared/platform", () => ({ isTauri: false }));
vi.mock("../../shared/ipc", () => ({
  SettingsAPI: { setMainResourceMonitorAttached: vi.fn(() => Promise.resolve()) },
  onWebBrowserState: async (cb: (snapshot: unknown) => void) => {
    events.state = cb;
    return events.off.state;
  },
  onWebBrowserOpenRequested: async (cb: (snapshot: unknown) => void) => {
    events.openRequested = cb;
    return events.off.openRequested;
  },
}));
vi.mock("../../shared/question-board", () => ({
  QuestionBoardAPI: {
    onView: async (cb: (view: unknown) => void) => {
      events.view = cb;
      return events.off.view;
    },
  },
}));

import { wireWebBrowserListeners } from "../listeners-web-browser";
import { __resetCentralViewStoreForTests, centralViewStore } from "./centralView";
import {
  __resetQuestionBoardViewStoreForTests, questionBoardViewStore,
} from "./question-board-view";
import { __resetWebBrowserStoreForTests } from "./webBrowser";

const BOARD = "http://127.0.0.1:4100/?window=questions&project=p&room=room-1&view=app";
const SITE = "https://example.com/?window=other";

const pageEvent = (url: string, loading: boolean, title = ""): WebBrowserSnapshot =>
  ({ url, title, loading, visible: true });
const load = (url: string) => {
  events.state(pageEvent(url, true));
  events.state(pageEvent(url, false));
};
const report = (project: string, room: string) => {
  const view: QuestionBoardView = { project, room };
  events.view(view);
};
const showsRoom = () => questionBoardViewStore.shows("p", "room-1");

describe("questionBoardViewStore", () => {
  beforeEach(async () => {
    __resetCentralViewStoreForTests();
    __resetWebBrowserStoreForTests();
    __resetQuestionBoardViewStoreForTests();
    await wireWebBrowserListeners();
    events.openRequested(pageEvent(BOARD, false));
    load(BOARD);
    report("p", "room-1");
  });

  it("shows the reported room only when both names match", () => {
    expect(showsRoom()).toBe(true);
    expect(questionBoardViewStore.shows("p", "room-2")).toBe(false);
    expect(questionBoardViewStore.shows("other", "room-1")).toBe(false);
    report("p", "room-2");
    expect(showsRoom()).toBe(false);
    expect(questionBoardViewStore.shows("p", "room-2")).toBe(true);
    report("", "");
    expect(questionBoardViewStore.shows("p", "room-2")).toBe(false);
  });

  it("is false under any other central view and true again on return", () => {
    for (const cover of ["terminal", "resourceMonitor", "contextHistory"] as const) {
      centralViewStore.setInitialView(cover);
      expect(showsRoom(), cover).toBe(false);
    }
    centralViewStore.showBrowser();
    expect(showsRoom()).toBe(true);
  });

  it.each([SITE, "about:blank", ""])("is false on the page %j", (url) => {
    events.state(pageEvent(url, false));
    expect(showsRoom()).toBe(false);
  });

  it("forgets the room when another page starts loading, even a board page", () => {
    load(BOARD.replace("room-1", "room-2"));
    expect(showsRoom()).toBe(false);
    report("p", "room-1");
    load(BOARD);
    expect(showsRoom()).toBe(false);
  });

  it("forgets the room when another page replaces one still loading", () => {
    events.state(pageEvent(BOARD, true));
    report("p", "room-1");
    events.state(pageEvent(BOARD.replace("room-1", "room-2"), true));
    expect(showsRoom()).toBe(false);
  });

  it("keeps a report that arrives before its own page finishes loading", () => {
    events.state(pageEvent(BOARD, true));
    report("p", "room-1");
    events.state(pageEvent(BOARD, true, "Questions"));
    events.state(pageEvent(BOARD, false, "Questions"));
    expect(showsRoom()).toBe(true);
  });

  it("returns the three cleanups", async () => {
    const { state, openRequested, view } = events.off;
    expect(await wireWebBrowserListeners()).toEqual([state, openRequested, view]);
  });
});
