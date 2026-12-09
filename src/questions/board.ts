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
