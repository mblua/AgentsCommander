// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppSettings, JsonValue, WatcherEntry, WatcherReachRow } from "../../shared/types";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
} from "../../shared/testing/ui-harness";
import SettingsModal from "./SettingsModal";
import { newWatcherConfig } from "./settings-watchers";
import { AGENT, reachRow } from "./SettingsModal.watchers.testkit";

/** The debounce the section waits before asking the backend, mirrored from the modal. */
const REACH_DEBOUNCE_MS = 300;

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/**
 * Test 58h. The reach answer belongs to exactly one REQUEST, and the guard is keyed on
 * that request rather than on "any change to the draft".
 *
 * The pair this replaces contradicted itself: an idempotence guard ("skip the call when the
 * serialized request is unchanged") next to a clear-on-any-change rule means a `pattern`
 * keystroke clears the answer and issues no call to replace it, leaving the row pending
 * forever. That case is the last assertion here and it must fail against the old pair.
 */
describe("the reach preview, keyed on the request fingerprint (test 58h)", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  function threeRows(): AppSettings {
    return baseSettings({
      agents: [AGENT],
      watchers: {
        alpha: { ...newWatcherConfig(), pattern: "a" },
        beta: { ...newWatcherConfig(), pattern: "b" },
        gamma: { ...newWatcherConfig(), pattern: "c" },
      },
    });
  }

  function transport(
    reach: (args: Record<string, unknown>) => unknown = () => [
      reachRow("alpha"),
      reachRow("beta"),
      reachRow("gamma"),
    ],
  ): FakeTransport {
    const fake = new FakeTransport();
    fake.resolve("get_settings", threeRows());
    fake.resolve("get_web_server_status", false);
    fake.resolve("save_settings_draft", undefined);
    fake.onInvoke("preview_watcher_reach", reach);
    fake.resolve("preview_watcher_pattern", {
      compiles: true,
      error: null,
      sampled: false,
      matchedRows: 0,
      totalRows: 0,
      samples: [],
      capturesVolatile: false,
    });
    return fake;
  }

  /** Mount, let the settings land, and let the first debounced round settle. */
  async function mounted(fake: FakeTransport) {
    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="watchers" onClose={() => {}} />,
      fake,
    );
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
    await vi.advanceTimersByTimeAsync(0);
    return rendered;
  }

  const reachText = (root: HTMLElement, id: string) =>
    root.querySelector(`[data-ac-testid="settings.watchers.reach.${id}"]`)?.textContent ?? "";

  const selectorMode = (root: HTMLElement, id: string, value: "all" | "selected") => {
    const select = root.querySelector<HTMLSelectElement>(
      `[data-ac-testid="settings.watchers.selectorMode.${id}"]`,
    )!;
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  };

  it("sends one call for the whole draft, watchers and agents together", async () => {
    const fake = transport();
    const rendered = await mounted(fake);
    try {
      const call = fake.lastCall("preview_watcher_reach")!;
      const sent = call.args as {
        watchers: { id: string }[];
        agents: { id: string; command: string }[];
      };
      expect(sent.watchers.map((row) => row.id)).toEqual(["alpha", "beta", "gamma"]);
      expect(sent.agents).toEqual([{ id: "a1", label: "Claude", command: "claude" }]);
    } finally {
      rendered.cleanup();
    }
  });

  it("fires exactly one call for a selector edit, an add, a toggle and a delete", async () => {
    const fake = transport();
    const rendered = await mounted(fake);
    try {
      for (const act of [
        () => selectorMode(rendered.root, "alpha", "selected"),
        () => click(rendered.root.querySelector('[data-ac-testid="settings.watchers.add"]')!),
        () =>
          click(rendered.root.querySelector('[data-ac-testid="settings.watchers.enabled.alpha"]')!),
        () =>
          click(rendered.root.querySelector('[data-ac-testid="settings.watchers.remove.gamma"]')!),
      ]) {
        fake.clearCalls();
        act();
        await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
        await vi.advanceTimersByTimeAsync(0);
        expect(fake.callsFor("preview_watcher_reach")).toHaveLength(1);
      }
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * The agent half of the draft, which is the fail-open the amendment closed. The modal edits
   * agents and watchers in ONE store that one Save writes together, so resolving against the
   * saved agent list answers about a state the user has already left -- and two of the three
   * agent edits over-report that way: deleting an agent leaves it named in a reach list it
   * will not be in, and changing an agent's `command` leaves a watcher reported as reaching it
   * under the old stem.
   */
  it("re-asks with the edited agent when the draft changes an agent's command", async () => {
    const fake = transport();
    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="agents" onClose={() => {}} />,
      fake,
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);
      fake.clearCalls();

      // The command field only exists once the row's editor is open.
      click(rendered.root.querySelector('[data-ac-testid="settings.agentRow.0.toggle"]')!);
      await vi.advanceTimersByTimeAsync(0);
      input(
        rendered.root.querySelector<HTMLInputElement>(
          '[data-ac-testid="settings.agentRow.0.command"]',
        )!,
        "codex",
      );
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);

      const calls = fake.callsFor("preview_watcher_reach");
      expect(calls).toHaveLength(1);
      expect((calls[0].args as { agents: { command: string }[] }).agents).toEqual([
        { id: "a1", label: "Claude", command: "codex" },
      ]);
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Emptying the pattern clears the preview, but clearing without advancing the generation
   * leaves an older answer entitled to paint: the row then reads "Compiles" over a pattern
   * that no longer exists.
   */
  it("discards a pattern preview in flight when the pattern is emptied", async () => {
    const pending = deferred<unknown>();
    const fake = transport();
    fake.onInvoke("preview_watcher_pattern", () => pending.promise);
    const rendered = await mounted(fake);
    try {
      expect(fake.callsFor("preview_watcher_pattern").length).toBeGreaterThan(0);

      input(
        rendered.root.querySelector<HTMLInputElement>(
          '[data-ac-testid="settings.watchers.pattern.alpha"]',
        )!,
        "",
      );
      await vi.advanceTimersByTimeAsync(0);

      pending.resolve({
        compiles: true,
        error: null,
        sampled: true,
        matchedRows: 30,
        totalRows: 30,
        samples: [],
        capturesVolatile: false,
      });
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS * 2);
      await vi.advanceTimersByTimeAsync(0);

      expect(
        rendered.root.querySelector('[data-ac-testid="settings.watchers.preview.alpha"]')
          ?.textContent,
      ).not.toContain("Compiles");
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * The permanent-pending case. A `pattern` keystroke changes the draft but NOT the request,
   * so it must change nothing at all: no call, and above all no clearing.
   */
  it("neither calls nor clears on a pattern keystroke", async () => {
    const fake = transport();
    const rendered = await mounted(fake);
    try {
      const before = reachText(rendered.root, "alpha");
      expect(before).toContain("Would reach 1 agent when enabled");

      fake.clearCalls();
      input(
        rendered.root.querySelector<HTMLInputElement>(
          '[data-ac-testid="settings.watchers.pattern.alpha"]',
        )!,
        "Read (.+)",
      );
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS * 4);
      await vi.advanceTimersByTimeAsync(0);

      expect(fake.callsFor("preview_watcher_reach")).toHaveLength(0);
      expect(reachText(rendered.root, "alpha")).toBe(before);
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Clearing has to be synchronous. A commit-time guard stops a stale answer from being
   * WRITTEN, not from being READ, and this indicator is what a user consults before pressing
   * Save.
   */
  it(
    "clears the displayed answer at once and leaves it cleared until its own " + "answer lands",
    async () => {
      const pending = deferred<WatcherReachRow[]>();
      let round = 0;
      const fake = transport(() => {
        round += 1;
        return round === 1
          ? [reachRow("alpha"), reachRow("beta"), reachRow("gamma")]
          : pending.promise;
      });
      const rendered = await mounted(fake);
      try {
        expect(reachText(rendered.root, "alpha")).toContain("Would reach 1 agent");

        selectorMode(rendered.root, "alpha", "selected");
        await vi.advanceTimersByTimeAsync(0);
        expect(reachText(rendered.root, "alpha")).toBe("Resolving reach...");

        // The call is out and still unanswered: nothing reappears in the meantime.
        await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
        await vi.advanceTimersByTimeAsync(0);
        expect(reachText(rendered.root, "alpha")).toBe("Resolving reach...");

        pending.resolve([reachRow("alpha"), reachRow("beta"), reachRow("gamma")]);
        await vi.advanceTimersByTimeAsync(0);
        expect(reachText(rendered.root, "alpha")).toContain("Would reach 1 agent");
      } finally {
        rendered.cleanup();
      }
    },
  );

  it(
    "re-requests A and settles on A after A to B and back, when A had " + "already answered",
    async () => {
      const fake = transport();
      const rendered = await mounted(fake);
      try {
        fake.clearCalls();
        selectorMode(rendered.root, "alpha", "selected");
        await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
        await vi.advanceTimersByTimeAsync(0);

        selectorMode(rendered.root, "alpha", "all");
        await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
        await vi.advanceTimersByTimeAsync(0);

        // No answer cache: a shape that returns is asked again rather than restored, because a
        // cache would add an invalidation question to save one debounced call.
        const calls = fake.callsFor("preview_watcher_reach");
        expect(calls).toHaveLength(2);
        expect(
          (calls[1].args as { watchers: { commands: unknown }[] }).watchers[0].commands,
        ).toBeNull();
        expect(reachText(rendered.root, "alpha")).toContain("Would reach 1 agent");
      } finally {
        rendered.cleanup();
      }
    },
  );

  it("awaits A's own answer after A to B and back, when A was still in flight", async () => {
    const first = deferred<WatcherReachRow[]>();
    const second = deferred<WatcherReachRow[]>();
    const answers = [first.promise, second.promise];
    const fake = transport(() => answers.shift() ?? []);

    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="watchers" onClose={() => {}} />,
      fake,
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      // Round A is issued and left pending.
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("preview_watcher_reach")).toHaveLength(1);

      // To B, which issues its own round.
      selectorMode(rendered.root, "alpha", "selected");
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("preview_watcher_reach")).toHaveLength(2);

      // And back to A while A is STILL in flight: its own answer is the one to wait for.
      selectorMode(rendered.root, "alpha", "all");
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS * 2);
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.callsFor("preview_watcher_reach")).toHaveLength(2);
      expect(reachText(rendered.root, "alpha")).toBe("Resolving reach...");

      first.resolve([reachRow("alpha"), reachRow("beta"), reachRow("gamma")]);
      await vi.advanceTimersByTimeAsync(0);
      expect(reachText(rendered.root, "alpha")).toContain("Would reach 1 agent");
    } finally {
      rendered.cleanup();
    }
  });

  it("renders an error rather than the previous answer when a call is rejected", async () => {
    let round = 0;
    const fake = transport(() => {
      round += 1;
      if (round === 1) return [reachRow("alpha"), reachRow("beta"), reachRow("gamma")];
      throw new Error("resolution failed");
    });
    const rendered = await mounted(fake);
    try {
      expect(reachText(rendered.root, "alpha")).toContain("Would reach 1 agent");

      selectorMode(rendered.root, "alpha", "selected");
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);

      expect(reachText(rendered.root, "alpha")).toContain("Reach unknown");
      expect(reachText(rendered.root, "alpha")).not.toContain("Would reach 1 agent");
    } finally {
      rendered.cleanup();
    }
  });

  it("never lets a stale response overwrite a newer one", async () => {
    const stale = deferred<WatcherReachRow[]>();
    const fresh = deferred<WatcherReachRow[]>();
    const answers = [stale.promise, fresh.promise];
    const fake = transport(() => answers.shift() ?? []);

    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="watchers" onClose={() => {}} />,
      fake,
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);

      selectorMode(rendered.root, "alpha", "selected");
      await vi.advanceTimersByTimeAsync(REACH_DEBOUNCE_MS);
      await vi.advanceTimersByTimeAsync(0);

      // The newer round answers "reaches nobody"; the older one, arriving after it, claims an
      // agent and must be discarded.
      fresh.resolve([{ id: "alpha", entries: [] }, reachRow("beta"), reachRow("gamma")]);
      await vi.advanceTimersByTimeAsync(0);
      expect(reachText(rendered.root, "alpha")).toContain("Would reach 0 agents");

      stale.resolve([reachRow("alpha"), reachRow("beta"), reachRow("gamma")]);
      await vi.advanceTimersByTimeAsync(0);
      expect(reachText(rendered.root, "alpha")).toContain("Would reach 0 agents");
    } finally {
      rendered.cleanup();
    }
  });

  /**
   * Test 58g, the editor half: a row the Rust decoder would reject is classified
   * unrecognised, is not sent, consumes no budget slot, and survives a save verbatim.
   */
  it("leaves rows the decoder would reject out of the request and intact in the save", async () => {
    // Written as the JSON the file holds, with no cast: `WatcherEntry` now admits any
    // `serde_json::Value`, which is exactly what Rust preserves and hands back.
    const raw = (over: Record<string, JsonValue>): WatcherEntry => ({
      enabled: false,
      mode: "occurrence",
      pattern: "",
      dedupe: "row",
      dedupeWindowMs: 2000,
      ...over,
    });
    const rejected: Record<string, WatcherEntry> = {
      badcommands: raw({ commands: [1] }),
      negative: raw({ dedupeWindowMs: -1 }),
      fractional: raw({ dedupeWindowMs: 1.5 }),
      huge: raw({ dedupeWindowMs: 1e30 }),
      unsafe: raw({ dedupeWindowMs: Number.MAX_SAFE_INTEGER + 2 }),
      // The non-object shapes, which the old mirror could not even express.
      scalar: "claude",
      nothing: null,
      listed: ["claude"],
    };
    const accepted = {
      boundary: { ...newWatcherConfig(), dedupeWindowMs: Number.MAX_SAFE_INTEGER },
      good: { ...newWatcherConfig(), pattern: "Read" },
    };

    const fake = transport();
    fake.resolve(
      "get_settings",
      baseSettings({ agents: [AGENT], watchers: { ...rejected, ...accepted } }),
    );

    const rendered = await mounted(fake);
    try {
      const sent = fake.lastCall("preview_watcher_reach")!.args as {
        watchers: { id: string }[];
      };
      expect(sent.watchers.map((row) => row.id).sort()).toEqual(["boundary", "good"]);

      // Named, not hidden, and not offered for editing.
      const notice = rendered.root.querySelector('[data-ac-testid="settings.watchers.unreadable"]');
      for (const id of Object.keys(rejected)) {
        expect(notice?.textContent).toContain(id);
        expect(
          rendered.root.querySelector(`[data-ac-testid="settings.watchers.row.${id}"]`),
        ).toBeNull();
      }

      click(rendered.root.querySelector('[data-ac-testid="settings.save"]')!);
      await vi.advanceTimersByTimeAsync(0);
      const draft = (fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
      for (const [id, entry] of Object.entries(rejected)) {
        expect(draft.watchers?.[id]).toEqual(entry);
      }
    } finally {
      rendered.cleanup();
    }
  });
});
