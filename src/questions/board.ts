// Question board page (#5886): pure filter, order and time rules. No DOM, no IPC.
import type { QuestionView } from "../shared/question-board";

export type StateFilter = "open" | "closed" | "all";

export interface BoardFilters {
  text: string;
  /** "" = all projects. */
  project: string;
  /** "" = all rooms; a question with `room: null` matches only "". */
  room: string;
  state: StateFilter;
}

export const DEFAULT_FILTERS: BoardFilters = { text: "", project: "", room: "", state: "open" };

export function parseFilters(raw: string | null): { filters: BoardFilters; focus: boolean } {
  let value: unknown;
  try {
    value = raw === null ? null : JSON.parse(raw);
  } catch {
    value = null;
  }
  const saved: Record<string, unknown> =
    value && typeof value === "object" && !Array.isArray(value)
      ? value as Record<string, unknown> : {};
  const { text, project, room, state, focus } = saved;
  return {
    filters: {
      text: typeof text === "string" ? text : DEFAULT_FILTERS.text,
      project: typeof project === "string" ? project : DEFAULT_FILTERS.project,
      room: typeof room === "string" ? room : DEFAULT_FILTERS.room,
      state: state === "open" || state === "closed" || state === "all"
        ? state : DEFAULT_FILTERS.state,
    },
    focus: focus === true,
  };
}

/** Return the original object unless a selector needs repair against the full snapshot. */
export function reconcileFilters(
  f: BoardFilters,
  questions: readonly QuestionView[],
): BoardFilters {
  if (f.project && !questions.some((q) => q.project === f.project)) {
    return { ...f, project: "", room: "" };
  }
  const compatible = (q: QuestionView) =>
    q.room === f.room && (!f.project || q.project === f.project);
  if (f.room && !questions.some(compatible)) {
    return { ...f, room: "" };
  }
  return f;
}

const isOpen = (q: QuestionView): boolean => q.state === "open";

function searchText(q: QuestionView): string {
  return [q.question, q.level1, q.level2, q.agent, ...q.options, ...q.messages.map((m) => m.text)]
    .join("\n")
    .toLowerCase();
}

export function matches(q: QuestionView, f: BoardFilters): boolean {
  if (f.project && q.project !== f.project) return false;
  if (f.room && q.room !== f.room) return false;
  if (f.state === "open" && !isOpen(q)) return false;
  if (f.state === "closed" && isOpen(q)) return false;
  const text = f.text.trim().toLowerCase();
  return !text || searchText(q).includes(text);
}

/** 0 = open and waiting for the user, 1 = other open, 2 = closed. */
function group(q: QuestionView): number {
  if (!isOpen(q)) return 2;
  return q.turn === "user" ? 0 : 1;
}

/** The mock's order: group, then blocking first inside group 0, then newest id first. */
export function compareQuestions(a: QuestionView, b: QuestionView): number {
  const byGroup = group(a) - group(b);
  if (byGroup !== 0) return byGroup;
  if (group(a) === 0 && a.blocking !== b.blocking) return a.blocking ? -1 : 1;
  return b.id - a.id;
}

export function sortedIds(questions: readonly QuestionView[], f: BoardFilters): number[] {
  return questions
    .filter((q) => matches(q, f))
    .sort(compareQuestions)
    .map((q) => q.id);
}

/**
 * Order after a refresh: ids already shown keep their place (even if they no longer match
 * or changed state), ids that no longer exist are dropped, and each new matching id is put
 * before the first already-shown id it sorts before, else at the end.
 */
export function mergeOrder(
  currentOrder: readonly number[],
  questions: readonly QuestionView[],
  f: BoardFilters,
): number[] {
  const byId = new Map(questions.map((q) => [q.id, q]));
  const existing = currentOrder.filter((id) => byId.has(id));
  const known = new Set(existing);
  const result = [...existing];
  for (const id of sortedIds(questions, f)) {
    if (known.has(id)) continue;
    const q = byId.get(id) as QuestionView;
    const before = existing.find((x) => compareQuestions(q, byId.get(x) as QuestionView) < 0);
    if (before === undefined) result.push(id);
    else result.splice(result.indexOf(before), 0, id);
  }
  return result;
}

function roomPart(q: QuestionView) {
  if (q.room === null) return ["none"];
  return q.roomKey == null ? ["name", q.room] : ["key", q.roomKey];
}

export function groupKeys(q: QuestionView) {
  const project = q.projectKey == null
    ? JSON.stringify(["project", "name", q.project])
    : JSON.stringify(["project", "key", q.projectKey]);
  return { project, room: JSON.stringify(["room", project, ...roomPart(q)]) };
}

interface ProjectGroup {
  name: string;
  color?: string | null;
  total: number;
  hasHidden: boolean;
  hiddenWaiting: number;
  rooms: string[];
}

interface RoomGroup {
  hidden: boolean;
  actionKey?: string;
  project: string;
  name: string;
  title: string;
  waiting: number;
  blocking: number;
  ids: number[];
}

/** Stable primitive keys let a single keyed list move headers and cards independently. */
export function groupRows(
  order: readonly number[],
  byId: ReadonlyMap<number, QuestionView>,
  hiddenKeys: ReadonlySet<string> = new Set(),
  filters: BoardFilters = DEFAULT_FILTERS,
) {
  const openKeys = new Set<string>();
  for (const q of byId.values()) {
    if (q.room !== null && q.roomKey && isOpen(q)) openKeys.add(q.roomKey);
  }
  const projects = new Map<string, ProjectGroup>();
  const rooms = new Map<string, RoomGroup>();
  for (const id of order) {
    const q = byId.get(id);
    if (!q) continue;
    const roomKey = q.room === null ? undefined : q.roomKey;
    const hidden = !!roomKey && hiddenKeys.has(roomKey);
    // mergeOrder retains stale cards. Only reveal hidden rows still matching this view.
    if (hidden && !matches(q, filters)) continue;
    const key = groupKeys(q);
    let project = projects.get(key.project);
    if (!project) {
      project = {
        name: q.project, color: q.projectColor, total: 0, rooms: [],
        hasHidden: false, hiddenWaiting: 0,
      };
      projects.set(key.project, project);
    }
    const waiting = isOpen(q) && q.turn === "user";
    if (hidden) {
      project.hasHidden = true;
      if (waiting) project.hiddenWaiting++;
    } else {
      project.total++;
    }
    let room = rooms.get(key.room);
    if (!room) {
      room = {
        project: key.project,
        hidden,
        actionKey: roomKey && openKeys.has(roomKey) ? roomKey : undefined,
        name: q.room ?? "Project agents",
        title: q.room === null ? "No room" : q.taskTitle?.trim() || "Untitled task",
        waiting: 0,
        blocking: 0,
        ids: [],
      };
      project.rooms.push(key.room);
      rooms.set(key.room, room);
    }
    room.ids.push(id);
    if (waiting) room.waiting++;
    if (isOpen(q) && q.blocking) room.blocking++;
  }
  const rows: (string | number)[] = [];
  for (const [key, project] of projects) {
    rows.push(key);
    for (const room of project.rooms) {
      rows.push(room);
      for (const id of rooms.get(room)!.ids) rows.push(id);
    }
  }
  return { projects, rooms, rows };
}

/** First question in `order`, other than `sentId`, that is open and waiting for the user. */
export function nextWaiting(
  order: readonly number[],
  byId: ReadonlyMap<number, QuestionView>,
  sentId: number,
): number | undefined {
  return order.find((id) => {
    const q = byId.get(id);
    return id !== sentId && q !== undefined && isOpen(q) && q.turn === "user";
  });
}

const pad = (n: number): string => String(n).padStart(2, "0");

/** Local "YYYY-MM-DD HH:mm". */
export function localStamp(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  return `${date} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** "just now", "N min ago", "N h ago", "yesterday" or "N days ago". */
export function relativeTime(iso: string, now: number): string {
  const elapsed = now - new Date(iso).getTime();
  if (Number.isNaN(elapsed)) return "";
  if (elapsed < MINUTE) return "just now";
  if (elapsed < HOUR) return `${Math.floor(elapsed / MINUTE)} min ago`;
  if (elapsed < DAY) return `${Math.floor(elapsed / HOUR)} h ago`;
  if (elapsed < 2 * DAY) return "yesterday";
  return `${Math.floor(elapsed / DAY)} days ago`;
}
