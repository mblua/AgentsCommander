import { FakeTransport } from "../shared/testing/fake-transport";
import { session } from "../shared/testing/ui-harness";
import type { WatcherActivitySnapshot, WatcherMatchPayload } from "../shared/types";

export function snapshot(
  overrides: Partial<WatcherActivitySnapshot> = {}
): WatcherActivitySnapshot {
  return {
    matches: [],
    lastSeq: 0,
    truncated: false,
    possiblyMissedFrames: 0,
    warmedUp: true,
    activeWatchers: [],
    ...overrides,
  };
}

export function match(overrides: Partial<WatcherMatchPayload> = {}): WatcherMatchPayload {
  return {
    sessionId: "s1",
    seq: 1,
    watcherId: "reads",
    mode: "occurrence",
    at: "2026-07-30T22:31:05Z",
    captures: ["C:/repo/main.rs"],
    row: "Read (C:/repo/main.rs)",
    rowTruncated: false,
    ...overrides,
  };
}

export const AGENT_SESSIONS = [
  session({
    id: "s1",
    name: "claude@repo",
    agentId: "a1",
    agentLabel: "Claude Sandbox",
    workingDirectory: "C:/p/.ac/wg-19-team/__agent_dev-rust",
  }),
  session({
    id: "s2",
    name: "codex@repo",
    agentId: "a2",
    agentLabel: "Codex",
    workingDirectory: "C:/p/.ac/wg-20-team/__agent_dev-ui",
  }),
];

export function transportWith(snap: WatcherActivitySnapshot): FakeTransport {
  const fake = new FakeTransport();
  fake.resolve("list_sessions", AGENT_SESSIONS);
  fake.resolve("get_settings", { agents: [] });
  fake.resolve("get_watcher_activity", snap);
  // The authoritative scope, pulled after the subscribe. `null` is "nothing was requested",
  // which leaves the query parameter standing.
  fake.resolve("get_watchers_scope", null);
  return fake;
}

/** A promise this test resolves by hand, so an ordering can be pinned instead of raced. */
export function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void; reject: (reason: unknown) => void } {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** Let every already-resolved microtask run, without waiting on a condition. */
export async function flush(): Promise<void> {
  for (let i = 0; i < 8; i += 1) await Promise.resolve();
}

/**
 * The persistent startup notice, mirroring `errorBanner` below.
 *
 * Module-scoped rather than local to one `describe`, because the two suites that assert it --
 * the rewritten subscribe-failure test in the activity-window block and the whole mount-chain block -- are
 * different blocks and this is one helper, not two.
 */
export const startupBanner = (root: HTMLElement): HTMLElement | null =>
  root.querySelector<HTMLElement>('[data-ac-testid="watchers.startupDegraded"]');

