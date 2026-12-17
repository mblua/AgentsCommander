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
  const entries = new Map<string, { revision: Revision }>();

  function read(q: Question): Draft | undefined {
    const key = keyOf(q);
    const base = readRaw(key);
    entries.set(key, { revision: { base, conflict: false } });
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

  function save(q: Question, value: Draft) {
    const key = keyOf(q);
    const entry = entries.get(key);
    if (!entry) return;
    const raw = readRaw(key);
    const remove = empty(value);
    entry.revision = {
      base: raw === undefined ? entry.revision.base : raw,
      conflict: raw === undefined && entry.revision.conflict,
      pending: remove ? "remove" : "save",
    };
    if (raw !== undefined) write(key, entry.revision, remove ? null : encode(value));
  }

  function flush(questions: Question[], ui: Record<number, Draft | undefined>) {
    for (const q of questions) {
      const key = keyOf(q);
      const revision = entries.get(key)?.revision;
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
    const entry = entries.get(key)!;
    // Flush can confirm a new base on this revision. Editing replaces the revision.
    return {
      key, entry, revision: entry.revision, picks: [...value.picks], draft: value.draft,
      current: () => entries.get(key) === entry,
    };
  }

  function remove({ key, entry, revision }: ReturnType<typeof capture>) {
    const current = entries.get(key);
    if (entry.revision !== revision || (current && current !== entry)) return false;
    if (revision.conflict) return current === entry;
    revision.pending = "remove";
    if (matches(key, revision)) write(key, revision, null);
    return current === entry;
  }

  return { snapshot, read, validPicks, save, flush, prune, capture, remove };
}
