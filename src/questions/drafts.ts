// One storage key per question. Only an explicit edit can take over a changed key.
interface Question {
  id: number;
  createdAt: string;
  ownerFqn: string;
  options: string[];
  multiple: boolean;
}

interface Draft {
  picks: string[];
  draft: string;
}

const prefix = "agentscommander.questions.drafts.v1:";
const keyOf = (q: Question) => prefix + JSON.stringify([q.id, q.createdAt, q.ownerFqn]);
const empty = (value: Draft) => !value.picks.length && value.draft === "";
const encode = ({ picks, draft }: Draft) => JSON.stringify({ picks, draft });

function validPicks(q: Question, picks: unknown[]): string[] {
  const valid = new Set<string>();
  for (const pick of picks) {
    if (typeof pick === "string" && q.options.includes(pick)) {
      valid.add(pick);
      if (!q.multiple) break;
    }
  }
  return [...valid];
}

function readRaw(key: string): string | null | undefined {
  try {
    return localStorage.getItem(key);
  } catch {
    return undefined; // Unknown is different from confirmed absence.
  }
}

function snapshot() {
  const before = new Map<string, string>();
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (!key?.startsWith(prefix)) continue;
      const raw = readRaw(key);
      if (typeof raw === "string") before.set(key, raw);
    }
  } catch {
    // An incomplete enumeration can wait for the next list.
    before.clear();
  }
  return before;
}

interface Revision {
  base: string | null | undefined;
  pending?: "save" | "remove";
  conflict: boolean;
}

function matches(key: string, revision: Revision) {
  const raw = readRaw(key);
  if (revision.conflict || revision.base === undefined || raw === undefined) return false;
  if (revision.base === raw) return true;
  revision.conflict = true;
  revision.pending = undefined;
  return false;
}

function write(key: string, revision: Revision, value: string | null) {
  try {
    if (value !== null) {
      localStorage.setItem(key, value);
    } else if (revision.base !== null) {
      try {
        localStorage.removeItem(key);
      } catch {
        if (!matches(key, revision)) return;
        value = encode({ picks: [], draft: "" });
        localStorage.setItem(key, value);
      }
    }
    revision.base = value;
    revision.pending = undefined;
  } catch {
    // Keep the operation and its original base for the next flush.
  }
}

export function createDrafts() {
  const entries = new Map<string, Revision>();

  function read(q: Question, sent?: ReturnType<typeof capture>): Draft | undefined {
    const key = keyOf(q);
    const base = readRaw(key);
    const revision: Revision = { base, conflict: false };
    entries.set(key, revision);
    // Follow flushes after restore only if we reloaded the sender's own bytes.
    if (sent?.key === key && !sent.edited && !sent.revision.conflict && base !== undefined) {
      if (base === sent.revision.base) sent.revision = revision;
      else sent.revision.conflict = true;
    }
    if (!base) return;
    try {
      const saved: unknown = JSON.parse(base);
      if (!saved || typeof saved !== "object" || !("draft" in saved) ||
          typeof saved.draft !== "string" || !("picks" in saved) || !Array.isArray(saved.picks)) {
        return;
      }
      return { picks: validPicks(q, saved.picks), draft: saved.draft };
    } catch {
      return;
    }
  }

  function save(q: Question, value: Draft, sent?: ReturnType<typeof capture>) {
    const key = keyOf(q);
    const previous = entries.get(key);
    if (!previous) return;
    if (sent?.key === key) sent.edited = true;
    const raw = readRaw(key);
    const remove = empty(value);
    const revision: Revision = {
      base: raw === undefined ? previous.base : raw,
      conflict: raw === undefined && previous.conflict,
      pending: remove ? "remove" : "save",
    };
    entries.set(key, revision);
    if (raw !== undefined) write(key, revision, remove ? null : encode(value));
  }

  function flush(questions: Question[], ui: Record<number, Draft | undefined>) {
    for (const q of questions) {
      const key = keyOf(q);
      const revision = entries.get(key);
      const value = ui[q.id];
      if (!value || !revision || (!revision.pending && empty(value))) continue;
      if (!matches(key, revision)) continue;
      const remove = revision.pending === "remove" || empty(value);
      revision.pending = remove ? "remove" : "save";
      write(key, revision, remove ? null : encode(value));
    }
  }

  function prune(before: Map<string, string>, questions: Question[]) {
    const live = new Set(questions.map(keyOf));
    for (const key of entries.keys()) {
      if (!live.has(key)) entries.delete(key);
    }
    for (const [key, raw] of before) {
      if (live.has(key) || readRaw(key) !== raw) continue;
      try {
        localStorage.removeItem(key);
      } catch {
        // Only retry after another accepted list and comparison.
      }
    }
  }

  function capture(q: Question, value: Draft) {
    const key = keyOf(q);
    // The send outlives a row removed by archive. Only explicit edits supersede it.
    return {
      key, revision: entries.get(key)!, edited: false,
      picks: [...value.picks], draft: value.draft,
      current: () => entries.has(key),
    };
  }

  function remove({ key, revision, edited }: ReturnType<typeof capture>) {
    if (edited) return false;
    // A restored row may have read another tab's value. Guard cleanup and retries
    // with the sender's confirmed base, including any flush during the request.
    if (entries.has(key)) entries.set(key, revision);
    revision.pending = revision.conflict ? undefined : "remove";
    if (matches(key, revision)) write(key, revision, null);
    return true;
  }

  return { snapshot, read, validPicks, save, flush, prune, capture, remove };
}
