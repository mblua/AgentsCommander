import type { JsonValue } from "./settings-path-report";

/** What a watcher match means. Mirrors `WatcherMode` (`config/settings.rs`). */
export type WatcherMode = "state" | "occurrence";

/** What makes two `occurrence` matches the same one inside the dedupe window. */
export type WatcherDedupe = "row" | "capture" | "none";

/**
 * One watcher activation.
 *
 * Mirrors `WatcherMatchPayload` (`pty/watchers/mod.rs`), pinned field for field by
 * `the_payload_serializes_to_the_exact_camel_case_contract`. **No field is ever absent**:
 * the Rust struct carries no `skip_serializing_if`, so absent never becomes a third state
 * beside null and the value.
 */
export interface WatcherMatchPayload {
  sessionId: string;
  /**
   * Monotonic per session. The same value the ring stores, so the window merges snapshot
   * and stream on `(sessionId, seq)`. Two matches from one tick share `at` and are only
   * distinguishable by this.
   */
  seq: number;
  /** The key of the root `watchers` map. The same grouping key everywhere. */
  watcherId: string;
  mode: WatcherMode;
  /** RFC3339 UTC. The tick's instant, not the match's: a match has no instant of its own. */
  at: string;
  /** Groups 1..n in order, without group 0. `null` per element means "did not capture". */
  captures: (string | null)[];
  /** The logical row, truncated to 256 bytes on a char boundary. */
  row: string;
  /** Whether `row` lost bytes to the cap; `row.length` cannot answer it, the cap is on bytes. */
  rowTruncated: boolean;
}

/** One tick's matches for one session, coalesced. Payload of `watcher_matches`. */
export interface WatcherMatchBatch {
  sessionId: string;
  matches: WatcherMatchPayload[];
}

/** One watcher's standing on one session. Present even when `count` is 0. */
export interface WatcherActivityCounter {
  watcherId: string;
  mode: WatcherMode;
  count: number;
  /** True while this watcher is hitting a per-tick cap or is suspended. */
  degraded: boolean;
}

/** Everything `get_watcher_activity` answers with. */
export interface WatcherActivitySnapshot {
  /** Oldest first. `limit` trims from the new end: the n most recent, still oldest first. */
  matches: WatcherMatchPayload[];
  /** The highest `seq` ever inserted for this session; the merge fence against the stream. */
  lastSeq: number;
  /** The ring dropped at least one entry since the session started. */
  truncated: boolean;
  /** Monotonic since the session started. NOT a count of lost matches. */
  possiblyMissedFrames: number;
  /**
   * False until the engine has ticked this session at least once. Without it an empty
   * `activeWatchers` cannot tell "no watcher reaches this agent" from "the engine has not
   * run yet".
   */
  warmedUp: boolean;
  activeWatchers: WatcherActivityCounter[];
}

/** What a candidate pattern does, before it is saved. */
export interface WatcherPatternPreview {
  compiles: boolean;
  error: string | null;
  /**
   * False when no session was given, or the session had no readable frame. This is what
   * distinguishes "matched nothing" from "could not look".
   */
  sampled: boolean;
  matchedRows: number;
  totalRows: number;
  /** Up to 3 matched logical rows, each truncated to 256 bytes. */
  samples: string[];
  /**
   * True when the captures of the lowest match differed between two samples taken about a
   * second apart: a pattern capturing a clock matches one row and still emits constantly.
   */
  capturesVolatile: boolean;
}

/**
 * One watcher row of the draft the Settings modal holds in memory.
 *
 * Only the three fields `reaches` and the budget depend on. `pattern`, `mode`, `dedupe` and
 * `capturedAgainst` take part in neither and are deliberately not sent: the row already shows
 * its pattern, and `previewWatcherPattern` answers compilability separately, so carrying it
 * here would inflate every debounced payload to restate an answer already on screen.
 */
export interface WatcherDraftEntry {
  id: string;
  enabled: boolean;
  commands?: string[] | null;
}

/**
 * One agent row of the same draft.
 *
 * The modal edits agents and watchers in ONE store and one Save writes both, so resolving
 * against the SAVED agent list would answer about a state the user has already left. Two of
 * the three agent edits over-report that way: deleting an agent leaves it named in a reach
 * list it will not be in, and changing an agent's `command` leaves a watcher reported as
 * reaching it under the old stem. Only adding an agent under-reports.
 */
export interface WatcherAgentDraftEntry {
  id: string;
  label: string;
  command: string;
}

/** One agent that a draft row's selector reaches. */
export interface WatcherReachEntry {
  agentId: string;
  agentLabel: string;
  commandStem: string;
  /**
   * Whether this row is enabled in the draft AND holds one of this agent's 8 slots once every
   * other enabled row of the draft is counted. It is slot assignment, **not** a promise that
   * the watcher will emit anything: a resolved watcher whose pattern does not compile is
   * allocated a slot and is inert, and compilability is answered separately by
   * `previewWatcherPattern`. A disabled row is always false here, and the editor, which owns
   * `enabled`, says "disabled" rather than "budget".
   */
  allocated: boolean;
}

/**
 * The reach of one draft row.
 *
 * Exactly one per requested row, in request order. It carries `id` back because the editor
 * filters unrecognised rows out of the request, so its table positions do not match the
 * response positions. A row that reaches nobody is still present, with `entries: []`.
 */
export interface WatcherReachRow {
  id: string;
  /**
   * Every agent this row's selector reaches, whether or not the row is enabled: reach is a
   * property of the selector alone, and `allocated` is where enablement and budget land.
   * Ordered by `agentLabel` with `agentId` as the tie-break, so the list does not reshuffle
   * between keystrokes.
   */
  entries: WatcherReachEntry[];
}

/** One user-configured watcher. Mirrors `WatcherConfig` (`config/settings.rs`). */
export interface WatcherConfig {
  enabled: boolean;
  mode: WatcherMode;
  pattern: string;
  /**
   * Absent or null reaches every configured agent; present reaches only entries whose
   * command executable stem matches exactly; `[]` reaches none. **Absent and `[]` are
   * opposites**, which is why this is not a plain `string[]`.
   */
  commands?: string[] | null;
  dedupe: WatcherDedupe;
  dedupeWindowMs: number;
  /** Free text, e.g. "claude 2.1.212". Never validated, never parsed. */
  capturedAgainst?: string | null;
}

/**
 * One entry of the root `watchers` map, valid or not.
 *
 * Mirrors the untagged `WatcherEntry` (`config/settings.rs`), which exists so a hand-written
 * `"mode": "State"` skips one watcher instead of failing the whole `AppSettings` parse and
 * starting with no agents configured. The invalid value is kept verbatim so a save
 * round-trips the user's bytes; typing this map as `WatcherConfig` alone would claim a
 * guarantee the backend deliberately does not make, and an editor built on that claim would
 * delete what it could not read.
 */
export type WatcherEntry = WatcherConfig | UnrecognizedWatcherEntry;

/**
 * An entry that did not deserialize as a `WatcherConfig`, preserved verbatim.
 *
 * This is `serde_json::Value` and therefore **any** JSON value, not only an object: a
 * hand-written `"permission": "claude"`, `"permission": 7`, `"permission": null` or
 * `"permission": ["claude"]` all land here and are all written back unchanged. Modelling
 * only objects made the contract claim a narrowness Rust does not have, and forced every
 * test of a real case through `as unknown as WatcherEntry` -- a cast is what a type says
 * when it is wrong.
 */
export type UnrecognizedWatcherEntry = JsonValue;

/** One configured weekly-quota source. Mirrors `QuotaSourceConfig`
 *  (`config/settings.rs`); `kind` is the discriminant and the extension point, so a
 *  second agent's source is a second member of this union. Capture group 1 is the USED
 *  percentage for `screenRegex` and the REMAINING percentage for `screenRegexRemaining`. */
export type QuotaSourceConfig = {
  kind: "screenRegex" | "screenRegexRemaining";
  pattern: string;
  enabled?: boolean;
};

/** One entry of the root `quotaSources` map, valid or not. Mirrors
 *  `QuotaSourceEntry`; same shape and same reason as `WatcherEntry`. An entry from a
 *  newer AC round-trips verbatim. The fallback arm is the existing `JsonValue` (`:848`),
 *  NOT `Record<string, unknown>`: p1's Rust arm is `Invalid(serde_json::Value)`, which
 *  accepts every JSON value - `null`, a number, a string, a boolean, an array - not only
 *  an object, and an object type would let the reader index into a number. */
export type QuotaSourceEntry = QuotaSourceConfig | JsonValue;
