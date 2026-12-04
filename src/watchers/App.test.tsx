// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WatchersApp, { STARTUP_DEGRADED_MESSAGE } from "./App";
import { ALL_SESSIONS_LIMIT } from "./activity";
import {
  AGENT_SESSIONS,
  deferred,
  flush,
  match,
  snapshot,
  startupBanner,
  transportWith,
} from "./App.testkit";
import { FakeTransport } from "../shared/testing/fake-transport";
import {
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../shared/testing/ui-harness";
import type { Session, WatcherActivitySnapshot } from "../shared/types";

// A call that lands after `rendered.cleanup()` restores the test transport falls through to
// the default one, which outside Tauri is a real `WsTransport`. Under jsdom that opens a `ws`
// client and leaves an unhandled rejection. An inert stand-in keeps those late calls
// pending instead of reaching the network.
vi.mock("../shared/transport-ws", () => ({
  WsTransport: class {
    invoke(): Promise<never> {
      return new Promise<never>(() => {});
    }
    listen(): Promise<() => void> {
      return Promise.resolve(() => {});
    }
    emit(): Promise<void> {
      return Promise.resolve();
    }
    connectionState(): { state: "disconnected"; generation: number } {
      return { state: "disconnected", generation: 0 };
    }
  },
}));

describe("the watcher activity window", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  // Test 81, the four states told apart from snapshot values alone.
  it("shows the warming state before the engine has ticked, never the day-one message", async () => {
    const fake = transportWith(snapshot({ warmedUp: false }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.empty.warming"]')
        ).toBeTruthy()
      );
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.empty.unconfigured"]')
      ).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("offers Configure watchers once warmed up with nothing reaching the agent", async () => {
    const fake = transportWith(snapshot({ warmedUp: true, activeWatchers: [] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.configure"]')).toBeTruthy()
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("lists what it is waiting for, with mode and a zero counter", async () => {
    const fake = transportWith(
      snapshot({
        activeWatchers: [
          { watcherId: "permission", mode: "state", count: 0, degraded: false },
        ],
      })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.waiting.permission"]')
        ).toBeTruthy()
      );
      const entry = rendered.root.querySelector('[data-ac-testid="watchers.waiting.permission"]');
      expect(entry?.textContent).toContain("state");
    } finally {
      rendered.cleanup();
    }
  });

  // Tests 82 and 83.
  it("keeps the truncated banner and the unsampled note as separate elements", async () => {
    const fake = transportWith(
      snapshot({ matches: [match()], truncated: true, possiblyMissedFrames: 3 })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.truncated"]')).toBeTruthy()
      );
      const truncated = rendered.root.querySelector('[data-ac-testid="watchers.truncated"]');
      const missed = rendered.root.querySelector('[data-ac-testid="watchers.missedFrames"]');
      expect(missed).toBeTruthy();
      expect(truncated).not.toBe(missed);
      expect(truncated?.textContent).not.toBe(missed?.textContent);
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the best-effort footer in every state", async () => {
    for (const snap of [
      snapshot({ warmedUp: false }),
      snapshot({ warmedUp: true }),
      snapshot({ matches: [match()] }),
    ]) {
      const fake = transportWith(snap);
      const rendered = renderWithFakeTransport(
        () => <WatchersApp initialSessionId="s1" />,
        fake
      );
      try {
        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.footer"]')).toBeTruthy()
        );
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.footer"]')?.textContent
        ).toContain("not an audit log");
      } finally {
        rendered.cleanup();
      }
    }
  });

  // Test 84.
  it("renders a row containing HTML-looking text as text", async () => {
    const hostile = "<img src=x onerror=alert(1)> Read (<script>)";
    const fake = transportWith(
      snapshot({ matches: [match({ captures: [hostile], row: hostile })] })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeTruthy()
      );
      expect(rendered.root.querySelector("img")).toBeNull();
      expect(rendered.root.querySelector("script")).toBeNull();
      expect(rendered.root.textContent).toContain(hostile);
    } finally {
      rendered.cleanup();
    }
  });

  // Test 85.
  it("distinguishes a state row from an occurrence row", async () => {
    const fake = transportWith(
      snapshot({
        matches: [
          match({ seq: 1, mode: "occurrence", watcherId: "reads" }),
          match({ seq: 2, mode: "state", watcherId: "permission" }),
        ],
      })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy()
      );
      const occurrence = rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]');
      const state = rendered.root.querySelector('[data-ac-testid="watchers.row.s1:2"]');
      expect(occurrence?.getAttribute("data-ac-mode")).toBe("occurrence");
      expect(state?.getAttribute("data-ac-mode")).toBe("state");
      expect(occurrence?.textContent).not.toBe(state?.textContent);
    } finally {
      rendered.cleanup();
    }
  });

  // Test 80.
  it("hides the Agent and Workgroup chips in single-session scope and shows them in All sessions", async () => {
    const fake = transportWith(snapshot({ matches: [match()] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeTruthy()
      );
      expect(rendered.root.querySelector('[data-ac-testid="watchers.filter.agent"]')).toBeNull();
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.filter.workgroup"]')
      ).toBeNull();

      const scope = rendered.root.querySelector<HTMLSelectElement>(
        '[data-ac-testid="watchers.scope"]'
      )!;
      scope.value = "all";
      scope.dispatchEvent(new Event("change", { bubbles: true }));

      await waitFor(() =>
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.filter.agent"]')
        ).toBeTruthy()
      );
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.filter.workgroup"]')
      ).toBeTruthy();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * The two labels name each other's concept, so both renames have to hold at once:
   * asserting all three strings in one test makes a half-applied swap -- which would leave
   * two controls labelled AGENT -- fail. The assertions read the source casing because
   * `text-transform: uppercase` is a paint-time rule jsdom does not apply to `textContent`.
   */
  it("labels the dropdown Agent and the chip group Coding-Agent", async () => {
    const fake = transportWith(snapshot({ matches: [match()] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeTruthy()
      );

      const scope = rendered.root.querySelector<HTMLSelectElement>(
        '[data-ac-testid="watchers.scope"]'
      )!;
      scope.value = "all";
      scope.dispatchEvent(new Event("change", { bubbles: true }));

      // The chip group only renders in All-agents scope.
      await waitFor(() =>
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.filter.agent"]')
        ).toBeTruthy()
      );

      // The dropdown is the control that selects among the user's agents.
      expect(
        scope.parentElement?.querySelector(".watchers-filter-label")?.textContent
      ).toBe("Agent");
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.scope"] option[value="all"]')
          ?.textContent
      ).toBe("All agents");
      // The chip group is the one that filters by the CLI behind the session.
      expect(
        rendered.root.querySelector(
          '[data-ac-testid="watchers.filter.agent"] .watchers-filter-label'
        )?.textContent
      ).toBe("Coding-Agent");
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Test 79, the frontend half. The backend focuses the existing window and emits
   * `watchers_scope_request` instead of building a second one; what is left to prove here
   * is that the window actually changes scope when that event arrives.
   */
  it("re-scopes to the requested session when the window is already open", async () => {
    const fake = transportWith(snapshot({ matches: [match()] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(
          rendered.root.querySelector<HTMLSelectElement>('[data-ac-testid="watchers.scope"]')
            ?.value
        ).toBe("s1")
      );

      fake.emitFromBackend("watchers_scope_request", { sessionId: "s2" });

      await waitFor(() =>
        expect(
          rendered.root.querySelector<HTMLSelectElement>('[data-ac-testid="watchers.scope"]')
            ?.value
        ).toBe("s2")
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("shows a match that arrives on the event stream, exactly once", async () => {
    const fake = transportWith(snapshot({ matches: [match({ seq: 1 })] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy()
      );

      // The same match the snapshot already carried, plus a genuinely new one.
      fake.emitFromBackend("watcher_matches", {
        sessionId: "s1",
        matches: [match({ seq: 1 }), match({ seq: 2 })],
      });

      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:2"]')).toBeTruthy()
      );
      expect(
        rendered.root.querySelectorAll('[data-ac-testid="watchers.row.s1:1"]')
      ).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("ignores a batch for a session outside the current scope", async () => {
    const fake = transportWith(snapshot({ matches: [match()] }));
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy()
      );

      fake.emitFromBackend("watcher_matches", {
        sessionId: "s2",
        matches: [match({ sessionId: "s2", seq: 9 })],
      });

      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s2:9"]')).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Test 77, the race the earlier version of this test did not run.
   *
   * Waiting for the snapshot row to be in the DOM and only then emitting proves nothing: it
   * passes even if the window fetched before it subscribed, or dropped whatever arrived
   * first. The overlap has to land while the invoke is still pending.
   */
  it("merges an overlap that arrives while the snapshot fetch is still in flight", async () => {
    const activity = deferred<WatcherActivitySnapshot>();
    const fake = transportWith(snapshot());
    fake.onInvoke("get_watcher_activity", () => activity.promise);

    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      // The fetch is out, so the subscribe that precedes it has completed.
      await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(1));
      expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeNull();

      // seq 7 overlaps the snapshot; seq 8 is only on the stream.
      fake.emitFromBackend("watcher_matches", {
        sessionId: "s1",
        matches: [match({ seq: 7 }), match({ seq: 8 })],
      });

      activity.resolve(snapshot({ matches: [match({ seq: 6 }), match({ seq: 7 })], lastSeq: 7 }));

      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:6"]')).toBeTruthy()
      );
      expect(
        rendered.root.querySelectorAll('[data-ac-testid="watchers.row.s1:7"]')
      ).toHaveLength(1);
      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:8"]')).toBeTruthy();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Test 79d, both orderings of the same race. They fail differently, which is why
   * neither one alone is enough.
   */
  describe("settling the scope on mount (test 79d)", () => {
    it("adopts the event and never fetches the scope it was about to leave", async () => {
      const pull = deferred<string | null>();
      const fake = transportWith(snapshot());
      fake.onInvoke("get_watchers_scope", () => pull.promise);

      const rendered = renderWithFakeTransport(
        () => <WatchersApp initialSessionId="s1" />,
        fake
      );
      try {
        await waitFor(() => expect(fake.callsFor("get_watchers_scope")).toHaveLength(1));
        // Nothing at all is fetched before the scope is settled.
        expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);

        fake.emitFromBackend("watchers_scope_request", { sessionId: "s2" });
        // The pull answers a THIRD session, and it lost: an event was handled since it was
        // issued.
        pull.resolve("s1");

        await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(1));
        expect(fake.callsFor("get_watcher_activity")[0].args.sessionId).toBe("s2");
      } finally {
        rendered.cleanup();
      }
    });

    it("re-scopes on an event that arrives during the first fetch, without waiting for the poll", async () => {
      const first = deferred<WatcherActivitySnapshot>();
      const fake = transportWith(snapshot());
      fake.onInvoke("get_watcher_activity", (args) =>
        args.sessionId === "s1" ? first.promise : snapshot({ matches: [match({ sessionId: "s2", seq: 4 })] })
      );

      const rendered = renderWithFakeTransport(
        () => <WatchersApp initialSessionId="s1" />,
        fake
      );
      try {
        await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(1));

        fake.emitFromBackend("watchers_scope_request", { sessionId: "s2" });

        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s2:4"]')).toBeTruthy()
        );

        // The first scope's answer lands last and must change nothing.
        first.resolve(snapshot({ matches: [match({ sessionId: "s1", seq: 1 })] }));
        await flush();
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });
  });

  /**
   * Test 79e, the content guard. Three assertions that fail independently, because a
   * correct selector over the previous session's rows is the failure this exists to prevent.
   */
  describe("guarding what is painted (test 79e)", () => {
    it("drops the previous scope's rows synchronously, before the new fetch resolves and when it rejects", async () => {
      const second = deferred<WatcherActivitySnapshot>();
      const fake = transportWith(snapshot());
      fake.onInvoke("get_watcher_activity", (args) =>
        args.sessionId === "s1"
          ? snapshot({ matches: [match({ sessionId: "s1", seq: 1 })] })
          : second.promise
      );

      const rendered = renderWithFakeTransport(
        () => <WatchersApp initialSessionId="s1" />,
        fake
      );
      try {
        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy()
        );

        const scope = rendered.root.querySelector<HTMLSelectElement>(
          '[data-ac-testid="watchers.scope"]'
        )!;
        scope.value = "s2";
        scope.dispatchEvent(new Event("change", { bubbles: true }));

        // Already gone, with the new answer still in flight.
        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeNull()
        );

        // And still gone once the new fetch fails outright.
        second.reject(new Error("backend said no"));
        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.error"]')).toBeTruthy()
        );
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeNull();
      } finally {
        rendered.cleanup();
      }
    });

    it("keeps the newer counters when two fetches of the SAME scope resolve out of order", async () => {
      // Both deferred answers are for s1, so only the request counter can tell them apart: a
      // generation keyed on the SCOPE sees one value and lets the older one commit its
      // `lastSeq`, `warmedUp`, `degraded` and counters over the newer ones, leaving the table
      // and the counters describing two different instants.
      const older = deferred<WatcherActivitySnapshot>();
      const newer = deferred<WatcherActivitySnapshot>();
      const forS1 = [older.promise, newer.promise];
      const fake = transportWith(snapshot());
      fake.onInvoke("get_watcher_activity", (args) =>
        args.sessionId === "s1" ? forS1.shift() ?? snapshot() : snapshot()
      );

      const rendered = renderWithFakeTransport(
        () => <WatchersApp initialSessionId="s1" />,
        fake
      );
      try {
        // Round one for s1, left in flight.
        await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(1));

        fake.emitFromBackend("watchers_scope_request", { sessionId: "s2" });
        await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(2));

        // Back to s1: round two for the same scope, also left in flight.
        fake.emitFromBackend("watchers_scope_request", { sessionId: "s1" });
        await waitFor(() => expect(fake.callsFor("get_watcher_activity")).toHaveLength(3));

        newer.resolve(
          snapshot({
            activeWatchers: [
              { watcherId: "reads", mode: "occurrence", count: 9, degraded: true },
            ],
          })
        );
        await waitFor(() =>
          expect(rendered.root.querySelector('[data-ac-testid="watchers.degraded"]')).toBeTruthy()
        );

        older.resolve(
          snapshot({
            activeWatchers: [
              { watcherId: "reads", mode: "occurrence", count: 0, degraded: false },
            ],
          })
        );
        await flush();
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.degraded"]')
        ).toBeTruthy();
      } finally {
        rendered.cleanup();
      }
    });
  });

  /**
   * Test 79f. In "All sessions" the scope is a SET derived from the session list, and
   * the session listeners rewrite it without touching the selection. A generation keyed on
   * the selected session passes every other test here and fails this one.
   */
  it("refetches when a session enters the scope in All sessions, keeping its rows", async () => {
    const fake = new FakeTransport();
    let listed = [AGENT_SESSIONS[0]];
    fake.onInvoke("list_sessions", () => listed);
    fake.resolve("get_settings", { agents: [] });
    fake.resolve("get_watchers_scope", null);
    fake.onInvoke("get_watcher_activity", (args) =>
      snapshot({ matches: [match({ sessionId: String(args.sessionId), seq: 1 })] })
    );

    const rendered = renderWithFakeTransport(() => <WatchersApp />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy()
      );

      listed = AGENT_SESSIONS;
      fake.emitFromBackend("session_created", { sessionId: "s2" });

      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s2:1"]')).toBeTruthy()
      );
      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:1"]')).toBeTruthy();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * A degraded watcher has by definition already emitted matches, so the marker that only
   * lived inside the "configured and waiting" branch could never be reached.
   */
  it("shows the degraded marker while the table is showing rows", async () => {
    const fake = transportWith(
      snapshot({
        matches: [match()],
        activeWatchers: [{ watcherId: "reads", mode: "occurrence", count: 40, degraded: true }],
      })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeTruthy()
      );
      const marker = rendered.root.querySelector('[data-ac-testid="watchers.degraded"]');
      expect(marker?.textContent).toContain("reads");
    } finally {
      rendered.cleanup();
    }
  });

  /** "Nothing has matched yet" over activations a filter is hiding is a false statement. */
  it("says the filters are hiding the activations rather than that none exist", async () => {
    const fake = transportWith(
      snapshot({
        matches: [match()],
        activeWatchers: [{ watcherId: "reads", mode: "occurrence", count: 1, degraded: false }],
      })
    );
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelector('[data-ac-testid="watchers.table"]')).toBeTruthy()
      );

      const search = rendered.root.querySelector<HTMLInputElement>(
        '[data-ac-testid="watchers.filter.text"]'
      )!;
      input(search, "nothing will ever match this");

      await waitFor(() =>
        expect(
          rendered.root.querySelector('[data-ac-testid="watchers.empty.filtered"]')
        ).toBeTruthy()
      );
      expect(
        rendered.root.querySelector('[data-ac-testid="watchers.empty.waiting"]')
      ).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * The synchronous drop has to be as wide as the fetch key that triggered it.
   *
   * Leaving a single session for "All sessions" narrows the per-session limit from 500 to
   * 100, and `keepSessions` alone keeps every one of the 500 painted for the whole round
   * trip -- and forever if the new fetch fails, which is exactly the "correct selector over
   * stale rows" this guard exists to prevent.
   */
  it("drops what the new scope's limit no longer allows, before the new fetch resolves", async () => {
    const held = snapshot({
      matches: Array.from({ length: 150 }, (_, i) => match({ seq: i })),
    });
    const second = deferred<WatcherActivitySnapshot>();
    let round = 0;
    const fake = transportWith(held);
    fake.onInvoke("get_watcher_activity", () => {
      round += 1;
      return round === 1 ? held : second.promise;
    });

    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      await waitFor(() =>
        expect(rendered.root.querySelectorAll("tr.watchers-row")).toHaveLength(150)
      );

      const scope = rendered.root.querySelector<HTMLSelectElement>(
        '[data-ac-testid="watchers.scope"]'
      )!;
      scope.value = "all";
      scope.dispatchEvent(new Event("change", { bubbles: true }));

      await waitFor(() =>
        expect(rendered.root.querySelectorAll("tr.watchers-row")).toHaveLength(
          ALL_SESSIONS_LIMIT
        )
      );
      // And what survived is the newest, not whatever the filter happened to reach first.
      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:149"]')).toBeTruthy();
      expect(rendered.root.querySelector('[data-ac-testid="watchers.row.s1:0"]')).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * The three session listeners each fire their own `list_sessions`, and nothing polls the
   * list afterwards, so an answer that resolves out of order is not a flicker: it is wrong
   * permanently.
   */
  describe("reloading the session list", () => {
    const optionValues = (root: HTMLElement) =>
      [
        ...root.querySelectorAll<HTMLOptionElement>(
          '[data-ac-testid="watchers.scope"] option'
        ),
      ].map((option) => option.value);

    it("does not let a stale list resurrect a session that was destroyed", async () => {
      const stale = deferred<Session[]>();
      const lists: (Session[] | Promise<Session[]>)[] = [
        [AGENT_SESSIONS[0]], // mount
        stale.promise, // the create's reload, left in flight
        [AGENT_SESSIONS[0]], // the destroy's reload, which answers first
      ];
      const fake = transportWith(snapshot());
      fake.onInvoke("list_sessions", () => lists.shift() ?? [AGENT_SESSIONS[0]]);

      const rendered = renderWithFakeTransport(() => <WatchersApp />, fake);
      try {
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(1));

        fake.emitFromBackend("session_created", AGENT_SESSIONS[1]);
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(2));

        fake.emitFromBackend("session_destroyed", { id: "s2" });
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(3));
        await waitFor(() => expect(optionValues(rendered.root)).toEqual(["all", "s1"]));

        // The create's answer arrives last, describing a world that no longer exists.
        stale.resolve(AGENT_SESSIONS);
        await flush();
        expect(optionValues(rendered.root)).toEqual(["all", "s1"]);
      } finally {
        rendered.cleanup();
      }
    });

    it("does not let a stale list remove a session that was just created", async () => {
      const stale = deferred<Session[]>();
      const lists: (Session[] | Promise<Session[]>)[] = [
        [AGENT_SESSIONS[0]], // mount
        stale.promise, // the rename's reload, left in flight
        AGENT_SESSIONS, // the create's reload, which answers first
      ];
      const fake = transportWith(snapshot());
      fake.onInvoke("list_sessions", () => lists.shift() ?? AGENT_SESSIONS);

      const rendered = renderWithFakeTransport(() => <WatchersApp />, fake);
      try {
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(1));

        fake.emitFromBackend("session_renamed", { id: "s1", name: "renamed" });
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(2));

        fake.emitFromBackend("session_created", AGENT_SESSIONS[1]);
        await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(3));
        await waitFor(() => expect(optionValues(rendered.root)).toEqual(["all", "s1", "s2"]));

        stale.resolve([AGENT_SESSIONS[0]]);
        await flush();
        expect(optionValues(rendered.root)).toEqual(["all", "s1", "s2"]);
      } finally {
        rendered.cleanup();
      }
    });
  });

  /**
   * REVERSES what this test used to pin, deliberately.
   *
   * It used to assert that a failed subscribe stopped the mount where it stood
   * (`get_watcher_activity` length 0). That invariant is the defect: the arming of the poll
   * sat behind every startup await, so a window that ended its mount was a window that never
   * polled. A degraded window that polls is strictly more useful than a dead one with a red
   * banner, so a failed step is now logged, raises the persistent startup notice, and the
   * chain continues to its arming point.
   *
   * The "say so" half of the old contract is kept and strengthened: the notice is persistent
   * where `loadError` is cleared by the scope effect and by every successful round. Solid
   * still does not await the promise `onMount(async ...)` returns, so the mount must also
   * still leave no unhandled rejection behind.
   */
  it("keeps starting up and reports it when a subscribe fails", async () => {
    const fake = transportWith(snapshot());
    const realListen = fake.listen.bind(fake);
    fake.listen = ((event: string, callback: (payload: never) => void) =>
      event === "session_renamed"
        ? Promise.reject(new Error("transport closed mid-subscribe"))
        : realListen(event, callback)) as FakeTransport["listen"];

    // Restored in the `finally`: this `describe`'s `afterEach` has no `vi.restoreAllMocks()`
    // and `vitest.config.ts` sets neither `restoreMocks` nor `clearMocks`, so an unrestored
    // spy would leak into every later test in this file.
    const errorSpy = vi.spyOn(console, "error");
    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    try {
      // Waiting on `watchers.error` is what the old version did, and under the new contract
      // that banner never appears, so a verbatim copy would time out after 1s.
      await waitFor(() => expect(startupBanner(rendered.root)).toBeTruthy());
      expect(startupBanner(rendered.root)?.textContent).toBe(STARTUP_DEGRADED_MESSAGE);

      // The assertion that inverts: the mount ran on past the failure and armed, so the scope
      // effect issued its first fetch.
      expect(fake.callsFor("get_watcher_activity")).toHaveLength(1);

      // The original test's real value, preserved: a failed setup stays diagnosable. The raw
      // error goes to the console, never to the banner.
      expect(
        errorSpy.mock.calls.some((args) =>
          args.some(
            (arg) => arg instanceof Error && arg.message === "transport closed mid-subscribe"
          )
        )
      ).toBe(true);
    } finally {
      rendered.cleanup();
      errorSpy.mockRestore();
    }
  });

  /**
   * The P0 this suite itself used to expose: `onMount` crosses several awaits, and a window
   * closed inside one of them left the continuation registering listeners, fetching and
   * starting a poll against a component that no longer existed.
   */
  it("stops the mount where it is when the window closes mid-flight", async () => {
    const sessions = deferred<Session[]>();
    const fake = transportWith(snapshot());
    fake.onInvoke("list_sessions", () => sessions.promise);

    const rendered = renderWithFakeTransport(() => <WatchersApp initialSessionId="s1" />, fake);
    await waitFor(() => expect(fake.callsFor("list_sessions")).toHaveLength(1));

    rendered.cleanup();
    sessions.resolve(AGENT_SESSIONS);
    await flush();

    expect(fake.callsFor("get_watchers_scope")).toHaveLength(0);
    expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);

    // And the listeners are gone with it: this must reach nobody rather than throw.
    fake.emitFromBackend("watcher_matches", { sessionId: "s1", matches: [match()] });
    await flush();
    expect(fake.callsFor("get_watcher_activity")).toHaveLength(0);
  });
});
