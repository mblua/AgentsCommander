import { describe, expect, it } from "vitest";
import type { QuestionView } from "../shared/question-board";
import {
  DEFAULT_FILTERS,
  groupRows,
  matches,
  mergeOrder,
  nextWaiting,
  parseFilters,
  reconcileFilters,
  relativeTime,
  sortedIds,
  type BoardFilters,
} from "./board";

function question(id: number, over: Partial<QuestionView> = {}): QuestionView {
  return {
    id,
    ownerFqn: "p:room-1/agent",
    project: "p",
    room: "room-1",
    agent: "agent",
    question: `Question ${id}?`,
    level1: "",
    level2: "",
    options: ["Yes", "No"],
    multiple: false,
    blocking: false,
    state: "open",
    turn: "user",
    createdAt: "2026-12-08T10:00:00Z",
    closedAt: null,
    messages: [],
    ...over,
  };
}

const ALL: BoardFilters = { ...DEFAULT_FILTERS, state: "all" };

describe("stored filters", () => {
  it.each([null, "", "{", "null", "false", "12", '"p"', "[]", "{}"])(
    "uses defaults for %s", (raw) => {
      expect(parseFilters(raw)).toEqual({ filters: DEFAULT_FILTERS, focus: false });
    },
  );

  it.each(["open", "closed", "all"])("preserves literal names and state %s", (state) => {
    const filters = { text: "", project: " P ", room: "same", state };
    const raw = JSON.stringify({ ...filters, focus: false, activeRoom: "/old", extra: 1 });
    expect(parseFilters(raw)).toEqual({ filters, focus: false });
  });

  it("checks fields independently without coercion", () => {
    expect(parseFilters('{"room":" x ","text":0,"project":[],"state":"ALL","focus":"true"}'))
      .toEqual({ filters: { ...DEFAULT_FILTERS, room: " x " }, focus: false });
    expect(parseFilters('{"text":"  abc  ","room":null,"focus":true}'))
      .toEqual({ filters: { ...DEFAULT_FILTERS, text: "  abc  " }, focus: true });
    expect(parseFilters('{"project":"","room":"","state":false,"focus":1}'))
      .toEqual({ filters: DEFAULT_FILTERS, focus: false });
  });

  const rows = [
    question(1), question(2, { project: "other" }),
    question(3, { project: "other", room: "two" }),
    question(4, { project: "root", room: null }),
  ];
  const selected: BoardFilters = { text: "absent", state: "closed", project: "p", room: "room-1" };

  it("keeps valid names even with no matches and homonymous rooms", () => {
    for (const project of ["p", "other", ""]) {
      const f = { ...selected, project };
      expect(reconcileFilters(f, rows)).toBe(f);
    }
    expect(reconcileFilters(ALL, [])).toBe(ALL);
  });

  it("clears both names when the project disappears, even if another room matches", () => {
    for (const remaining of [rows.slice(1), []]) {
      expect(reconcileFilters(selected, remaining)).toEqual({ ...selected, project: "", room: "" });
    }
  });

  it.each([["p", "two"], ["root", "room-1"], ["", "gone"], ["p", "gone"]])(
    "repairs only the room for %s / %s", (project, room) => {
      expect(reconcileFilters({ ...selected, project, room }, rows))
        .toEqual({ ...selected, project, room: "" });
    },
  );
});

describe("matches", () => {
  it("searches message text, case-insensitive", () => {
    const q = question(1, {
      messages: [{ id: 1, author: "agent", text: "Hidden Word", picked: [], createdAt: "" }],
    });
    expect(matches(q, { ...ALL, text: "hidden word" })).toBe(true);
    expect(matches(q, { ...ALL, text: "absent" })).toBe(false);
  });

  it("filters by project", () => {
    expect(matches(question(1), { ...ALL, project: "p" })).toBe(true);
    expect(matches(question(1), { ...ALL, project: "other" })).toBe(false);
  });

  it("a null room matches only all rooms", () => {
    const q = question(1, { room: null });
    expect(matches(q, { ...ALL, room: "" })).toBe(true);
    expect(matches(q, { ...ALL, room: "room-1" })).toBe(false);
  });

  it("filters by state", () => {
    const closed = question(1, { state: "closed-by-user", turn: null });
    expect(matches(closed, DEFAULT_FILTERS)).toBe(false);
    expect(matches(closed, { ...ALL, state: "closed" })).toBe(true);
    expect(matches(question(2), { ...ALL, state: "closed" })).toBe(false);
    expect(matches(closed, ALL)).toBe(true);
  });
});

describe("sortedIds", () => {
  it("orders group 0, then 1, then 2; blocking first only in group 0; then id", () => {
    const qs = [
      question(1, { state: "closed-by-agent", turn: null, blocking: true }),
      question(2, { turn: "agent", blocking: true }),
      question(3, { turn: "agent" }),
      question(4),
      question(5, { blocking: true }),
      question(6),
      question(7, { state: "closed-by-user", turn: null }),
    ];
    expect(sortedIds(qs, ALL)).toEqual([5, 6, 4, 3, 2, 7, 1]);
  });
});

describe("mergeOrder", () => {
  it("keeps existing ids in place and drops removed ones", () => {
    const qs = [question(1), question(3, { state: "closed-by-user", turn: null })];
    expect(mergeOrder([3, 2, 1], qs, DEFAULT_FILTERS)).toEqual([3, 1]);
  });

  it("a state change does not move an id", () => {
    const qs = [question(2), question(1, { turn: "agent" })];
    expect(mergeOrder([1, 2], qs, DEFAULT_FILTERS)).toEqual([1, 2]);
  });

  it("inserts a new id before the first existing id it sorts before, else appends", () => {
    const qs = [
      question(3, { turn: "agent" }),
      question(2),
      question(1, { turn: "agent" }),
      question(4, { blocking: true }),
      question(0, { state: "closed-by-agent", turn: null }),
    ];
    expect(mergeOrder([3, 2, 1], qs, ALL)).toEqual([4, 3, 2, 1, 0]);
    expect(mergeOrder([2], [question(2), question(9, { turn: "agent" })], ALL)).toEqual([2, 9]);
  });
});

describe("nextWaiting", () => {
  it("returns the first other open question waiting for the user", () => {
    const qs = [question(1), question(2, { turn: "agent" }), question(3)];
    const byId = new Map(qs.map((q) => [q.id, q]));
    expect(nextWaiting([1, 2, 3], byId, 1)).toBe(3);
    expect(nextWaiting([1, 2], byId, 1)).toBeUndefined();
  });
});

describe("relativeTime", () => {
  const now = Date.parse("2026-12-08T12:00:00Z");
  it.each([
    ["2026-12-08T11:59:30Z", "just now"],
    ["2026-12-08T11:45:00Z", "15 min ago"],
    ["2026-12-08T09:00:00Z", "3 h ago"],
    ["2026-12-07T10:00:00Z", "yesterday"],
    ["2026-12-04T12:00:00Z", "4 days ago"],
  ])("%s -> %s", (iso, expected) => {
    expect(relativeTime(iso, now)).toBe(expected);
  });
});

describe("groupRows", () => {
  it("groups interleaved ids in first appearance order at both levels", () => {
    const questions = [
      question(1), question(2, { project: "other" }), question(3, { room: "two" }),
      question(4), question(5, { room: "two" }), question(6, { project: "other" }),
    ];
    const { rows, projects, rooms } = groupRows(
      [4, 2, 5, 1, 3, 6], new Map(questions.map((q) => [q.id, q])),
    );
    const [p, other] = projects.keys();
    const [one, two] = projects.get(p)!.rooms;
    const [three] = projects.get(other)!.rooms;
    expect(rows).toEqual([p, one, 4, 1, two, 5, 3, other, three, 2, 6]);
    expect(rooms.get(one)?.ids).toEqual([4, 1]);
  });

  it("separates server keys, legacy names and no-room groups regardless of title or color", () => {
    const keyed = { projectKey: "p", roomKey: "room-1" };
    const questions = [
      question(1, keyed),
      question(2, { ...keyed, taskTitle: "New", projectColor: "amber" }),
      question(3, { ...keyed, roomKey: "different" }),
      question(4, { projectKey: "p" }),
      question(5),
      question(6, { projectKey: "p", room: null }),
      question(7, { room: null }),
      question(8, { ...keyed, projectKey: "another" }),
      question(9, { room: "none" }),
    ];
    const { projects, rooms, rows } = groupRows(
      questions.map((q) => q.id), new Map(questions.map((q) => [q.id, q])),
    );
    expect([...projects.values()].map((p) => p.total)).toEqual([5, 3, 1]);
    expect([...rooms.values()].map((r) => r.ids)).toEqual([
      [1, 2], [3], [4], [5], [6], [7], [8], [9],
    ]);
    expect(new Set(rows).size).toBe(20);
  });
});
