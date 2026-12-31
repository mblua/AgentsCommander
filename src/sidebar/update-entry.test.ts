// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __resetCentralViewStoreForTests, centralViewStore } from "../main/stores/centralView";
import { __resetHomeStoreForTests, homeStore } from "../main/stores/home";
import {
  __resetQuestionBoardViewStoreForTests, questionBoardViewStore,
} from "../main/stores/question-board-view";
import { __resetWebBrowserStoreForTests, webBrowserStore } from "../main/stores/webBrowser";
import type { RoomStopEntry } from "../shared/room-stops";
import { resetUiStoresForTests, session } from "../shared/testing/ui-harness";
import type { AcWorkgroup, Session, TaskSnapshot } from "../shared/types";
import { projectStore } from "./stores/project";
import { replicaVolatileStore } from "./stores/replica-volatile";
import type { StoppedRoom } from "./stores/room-stops";
import { sessionsStore } from "./stores/sessions";
import {
  orchestratorInFront, questionsOf, sortUpdates, updateText, type RoomQuestions,
  type UpdateSource,
} from "./update-entry";

const NOW = Date.parse("2026-12-26T12:00:00.000Z");
const minutesAgo = (minutes: number) => NOW - minutes * 60_000;
const isoMinutesAgo = (minutes: number) => new Date(minutesAgo(minutes)).toISOString();

const PROJECT = "Foo";
const PATH = "/a/Foo/.ac/room-1-x";
// The key the backend gives to PATH; `ReplicaBadges.test.tsx` uses the same one.
const ROOM_KEY = "439db738f9ae42e39c2a292e978450d0";
const COORDINATOR = `${PATH}/__agent_lead`;
const ROOM: AcWorkgroup = {
  name: "room-1-x", path: PATH, task: null, taskTitle: "Ship the release",
  agents: [
    { name: "dev", path: `${PATH}/__agent_dev`, repoPaths: [], isCoordinator: false },
    { name: "lead", path: COORDINATOR, repoPaths: [], isCoordinator: true },
  ],
};
const QUESTIONS: RoomQuestions = {
  roomKey: ROOM_KEY, count: 2, blocking: false, question: "Merge the PR?",
};

const entry = (overrides: Partial<RoomStopEntry> = {}): RoomStopEntry => ({
  stoppedAt: minutesAgo(120), opened: false, dismissed: false, closedWhileWorking: false,
  ...overrides,
});
const agentSession = (agent: string, overrides: Partial<Session> = {}) => session({
  id: agent, name: `${ROOM.name}/${agent}`, workingDirectory: `${PATH}/__agent_${agent}`,
  status: "idle", ...overrides,
});
const BLOCKED_MENU: Partial<Session> = {
  communication: { kind: "blockedMenu", visible: true, updatedAt: "2026-12-26T11:00:00.000Z" },
};

const live = (overrides: Partial<Session> = {}) =>
  sessionsStore.setSessions([agentSession("lead", overrides)]);
const exited = (overrides: Partial<Session> = {}) => live({ status: { exited: 0 }, ...overrides });
const text = (overrides: Partial<UpdateSource> = {}) => updateText({
  projectName: PROJECT, room: ROOM, entry: entry(), sessions: sessionsStore.sessions,
  sessionsLoaded: true, questions: undefined, nowMs: NOW, ...overrides,
});
const stateLine = (overrides: Partial<UpdateSource> = {}) => {
  const { state, label, time } = text(overrides);
  return { state, label, time };
};

function writeStatus(status: string): void {
  vi.spyOn(projectStore, "taskSnapshot").mockImplementation((path) =>
    path === PATH ? ({ status } as TaskSnapshot) : undefined);
}

function resetStores(): void {
  resetUiStoresForTests();
  __resetCentralViewStoreForTests();
  __resetHomeStoreForTests();
  __resetWebBrowserStoreForTests();
  __resetQuestionBoardViewStoreForTests();
}

beforeEach(resetStores);
afterEach(() => {
  vi.restoreAllMocks();
  resetStores();
});

describe("state of an update", () => {
  it("says when a room closed while working, with the time it stopped", () => {
    replicaVolatileStore.setAutoClosedAt(COORDINATOR, isoMinutesAgo(5));
    expect(stateLine({ entry: entry({ closedWhileWorking: true }) })).toEqual({
      state: "closed-working", label: "Closed while working", time: "Closed 2h ago",
    });
  });

  it("says only when it closed, with the newest closing time", () => {
    exited();
    replicaVolatileStore.setAutoClosedAt(COORDINATOR, isoMinutesAgo(60));
    expect(stateLine()).toEqual({ state: "closed", label: null, time: "Closed 1h ago" });
    replicaVolatileStore.setManuallyClosedAt(COORDINATOR, isoMinutesAgo(10));
    expect(stateLine().time).toBe("Closed 10m ago");
  });

  it("says Closed and when it stopped if the closing time is unknown", () => {
    expect(stateLine()).toEqual({ state: "closed", label: "Closed", time: "Stopped 2h ago" });
  });

  it.each([
    ["with no closing time", {}, undefined],
    ["with a closing time", {}, 5],
    ["closed while working", { closedWhileWorking: true }, 5],
  ] as const)("calls no room closed before the sessions load, %s", (_when, flags, closed) => {
    if (closed) replicaVolatileStore.setAutoClosedAt(COORDINATOR, isoMinutesAgo(closed));
    const loading = { entry: entry(flags), sessionsLoaded: false };
    expect(stateLine(loading)).toEqual({ state: "stopped", label: null, time: "Stopped 2h ago" });
    expect(stateLine({ ...loading, questions: QUESTIONS }).label).toBe("Needs your answer");
    expect(stateLine({ ...loading, sessionsLoaded: true }).state).toMatch(/^closed/);
  });

  it.each([["before", 121], ["at", 120]])(
    "ignores a closing time %s the stop", (_when, minutes) => {
      replicaVolatileStore.setAutoClosedAt(COORDINATOR, isoMinutesAgo(minutes));
      replicaVolatileStore.setManuallyClosedAt(COORDINATOR, isoMinutesAgo(minutes));
      expect(stateLine()).toEqual({ state: "closed", label: "Closed", time: "Stopped 2h ago" });
    },
  );

  it("says that a live room needs an answer, also with a menu waiting", () => {
    live(BLOCKED_MENU);
    const stopped = entry({ stoppedAt: minutesAgo(3) });
    expect(stateLine({ entry: stopped, questions: QUESTIONS })).toEqual({
      state: "question", label: "Needs your answer", time: "Stopped 3m ago",
    });
  });

  it("says that a menu is waiting, whichever agent shows it", () => {
    sessionsStore.setSessions([agentSession("lead"), agentSession("dev", BLOCKED_MENU)]);
    expect(stateLine({ entry: entry({ stoppedAt: minutesAgo(3) }) })).toEqual({
      state: "menu", label: "Menu waiting", time: "Stopped 3m ago",
    });
  });

  it("ignores the menu of an agent that exited while the orchestrator is alive", () => {
    const worker = agentSession("dev", { ...BLOCKED_MENU, status: { exited: 0 } });
    sessionsStore.setSessions([agentSession("lead"), worker]);
    writeStatus("Build ready");
    const update = text({ entry: entry({ stoppedAt: minutesAgo(3) }) });
    expect(update).toMatchObject({
      state: "stopped", label: null, time: "Stopped 3m ago", summary: "Build ready",
    });
  });

  it("says only when it stopped in any other live room", () => {
    live();
    const stopped = entry({ stoppedAt: minutesAgo(3), closedWhileWorking: true });
    const noneOpen = { ...QUESTIONS, count: 0 };
    replicaVolatileStore.setAutoClosedAt(COORDINATOR, isoMinutesAgo(1));
    expect(stateLine({ entry: stopped, questions: noneOpen })).toEqual({
      state: "stopped", label: null, time: "Stopped 3m ago",
    });
  });

  it("keeps the question and its button in a closed room, without asking for an answer", () => {
    const closed = text({ questions: QUESTIONS });
    expect(closed.label).toBe("Closed");
    expect(closed.summary).toBe("Merge the PR?");
    expect(closed.boardButton).toEqual({ text: "Open QB Focused", showing: false });
  });

  it.each([[0, "0m"], [59, "59m"], [60, "1h"], [125, "2h"], [3000, "50h"]])(
    "writes %i minutes as %s", (minutes, expected) => {
      live();
      expect(text({ entry: entry({ stoppedAt: minutesAgo(minutes) }) }).time)
        .toBe(`Stopped ${expected} ago`);
    },
  );

  it("never writes a negative time while the clock is behind", () => {
    live();
    expect(text({ entry: entry({ stoppedAt: NOW + 25_000 }) }).time).toBe("Stopped 0m ago");
  });
});

describe("where an update was left", () => {
  /** Everything available at once; each test takes away what comes before its source. */
  const everything = () => {
    live({ ...BLOCKED_MENU, lastPrompt: "Build it" });
    writeStatus("Build ready");
  };

  it("shows the open question first", () => {
    everything();
    expect(text({ questions: QUESTIONS }).summary).toBe("Merge the PR?");
  });

  it("shows the waiting menu when there is no question", () => {
    everything();
    expect(text().summary).toBe("Interactive menu requires user input");
    expect(text({ questions: { ...QUESTIONS, question: undefined } }).summary)
      .toBe("Interactive menu requires user input");
  });

  it("shows the orchestrator status when no menu is waiting", () => {
    everything();
    live({ lastPrompt: "Build it" });
    expect(text().summary).toBe("Build ready");
  });

  it("forgets the menu of a session that exited", () => {
    everything();
    exited(BLOCKED_MENU);
    expect(text().summary).toBe("Build ready");
  });

  it("shows the first line of the status that has text", () => {
    live();
    writeStatus("\r\n   \n\t Build ready \r\nSecond line");
    expect(text().summary).toBe("Build ready");
  });

  it.each(["", " \n\r\n"])("shows the orchestrator's last prompt after the status %j", (status) => {
    writeStatus(status);
    sessionsStore.setSessions([
      agentSession("dev", { lastPrompt: "Not this one" }),
      agentSession("lead", { lastPrompt: "Build it" }),
    ]);
    expect(text().summary).toBe("Last prompt: Build it");
  });

  it("shows the last prompt of a temporary room, whose agent is not an orchestrator", () => {
    const path = "/config/temp-room-1";
    const agent = { name: "temp-room-1", path, repoPaths: [], isCoordinator: false,
      sessionName: "temp-room-1" };
    const room: AcWorkgroup = { name: "temp-room-1", path, task: null, agents: [agent] };
    sessionsStore.setSessions([
      session({ name: "temp-room-1", workingDirectory: path, lastPrompt: "Try this" }),
    ]);
    expect(text({ room }).summary).toBe("Last prompt: Try this");
  });

  it.each([null, "  "])(
    "says that nothing was written when the last prompt is %j", (lastPrompt) => {
      live({ lastPrompt });
      expect(text().summary).toBe("No status written");
    },
  );

  it("says that nothing was written in a room without sessions", () => {
    expect(text().summary).toBe("No status written");
  });
});

describe("title and buttons of an update", () => {
  it("uses the task title, or the room name without one", () => {
    expect(text().title).toBe("Ship the release");
    for (const taskTitle of [null, undefined, "  "]) {
      expect(text({ room: { ...ROOM, taskTitle } }).title).toBe("room-1-x");
    }
  });

  it("offers Restore only once dismissed", () => {
    expect(text().dismissButton).toBe("Dismiss");
    expect(text({ entry: entry({ dismissed: true }) }).dismissButton).toBe("Restore");
  });

  it("offers the question board only with open questions", () => {
    live();
    expect(text().boardButton).toBeNull();
    expect(text({ questions: { ...QUESTIONS, count: 0 } }).boardButton).toBeNull();
    expect(text({ questions: QUESTIONS }).boardButton)
      .toEqual({ text: "Open QB Focused", showing: false });
  });

  it("says that the question board is showing this room, and not another", () => {
    const url = "http://127.0.0.1:4100/?window=questions";
    webBrowserStore.apply({ url, title: "", loading: false, visible: true });
    centralViewStore.showBrowser();
    questionBoardViewStore.receive({ project: PROJECT, room: ROOM.name });
    expect(text({ questions: QUESTIONS }).boardButton)
      .toEqual({ text: "Showing QB Focused", showing: true });
    questionBoardViewStore.receive({ project: "Other", room: ROOM.name });
    expect(text({ questions: QUESTIONS }).boardButton?.showing).toBe(false);
  });
});

describe("the room in front", () => {
  const inFront = () => ({ front: text().front, orchestrator: orchestratorInFront(ROOM) });
  const show = (agent: string, overrides: Partial<Session> = {}) => {
    sessionsStore.setSessions([agentSession("dev", overrides), agentSession("lead", overrides)]);
    sessionsStore.setVisibleActiveIdForTests(agent);
  };
  const NEITHER = { front: false, orchestrator: false };
  const BOTH = { front: true, orchestrator: true };

  it("tells the orchestrator from a worker of the room", () => {
    show("lead");
    expect(inFront()).toEqual(BOTH);
    show("dev");
    expect(inFront()).toEqual({ front: true, orchestrator: false });
    sessionsStore.setVisibleActiveIdForTests(null);
    expect(inFront()).toEqual(NEITHER);
  });

  it("is not in front behind Home or the browser", () => {
    show("lead");
    homeStore.show();
    expect(inFront()).toEqual(NEITHER);
    homeStore.hide();
    expect(inFront()).toEqual(BOTH);
    centralViewStore.showBrowser();
    expect(inFront()).toEqual(NEITHER);
  });

  it("has no terminal to show once the selected session exited", () => {
    show("lead", { status: { exited: 0 } });
    expect(sessionsStore.activeId).toBe("lead");
    expect(inFront()).toEqual(NEITHER);
  });
});

describe("questions of a room", () => {
  it("finds them by the folder of its orchestrator", () => {
    const byRoomKey = new Map([[ROOM_KEY, QUESTIONS]]);
    expect(questionsOf(ROOM, byRoomKey)).toBe(QUESTIONS);
    const path = "/b/Foo/.ac/room-1-x/__agent_lead";
    const other = { ...ROOM, agents: [{ ...ROOM.agents[1], path }] };
    expect(questionsOf(other, byRoomKey)).toBeUndefined();
    expect(questionsOf({ ...ROOM, agents: [] }, byRoomKey)).toBeUndefined();
  });
});

describe("order of the updates", () => {
  const stop = (path: string, minutes: number): StoppedRoom => ({
    path, working: false, markedAt: 0, entry: entry({ stoppedAt: minutesAgo(minutes) }),
  });
  const paths = (stops: StoppedRoom[]) => stops.map(({ path }) => path);

  it("starts with the oldest, breaks ties by path, and can be reversed", () => {
    const stops = [stop("/new", 5), stop("/tie-b", 30), stop("/old", 90), stop("/tie-a", 30)];
    expect(paths(sortUpdates(stops, false))).toEqual(["/old", "/tie-a", "/tie-b", "/new"]);
    expect(paths(sortUpdates(stops, true))).toEqual(["/new", "/tie-b", "/tie-a", "/old"]);
    expect(paths(stops)).toEqual(["/new", "/tie-b", "/old", "/tie-a"]);
  });
});
