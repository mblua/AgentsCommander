// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { click } from "../shared/testing/ui-harness";
import {
  pinSnapshot,
  tieSnapshot,
  numericPinSnapshot,
  makeHarness,
  renderApp,
  advance,
  must,
  maybe,
  order,
  sortBy,
  flipDirection,
  typePid,
  installIntegralViewHooks,
} from "../shared/testing/resource-monitor-integral-harness";

describe("Resource Monitor integral view", () => {
  installIntegralViewHooks();

  // 18
  it("sorts by CPU and keeps an unknown last in both directions", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      expect(
        must(rendered.root, "resourceMonitor.sort.direction").getAttribute("data-ac-state")
      ).toBe("desc");
      expect(order(rendered.root)).toEqual(["session-a", "session-b", "session-c"]);

      await flipDirection(rendered.root);
      expect(
        must(rendered.root, "resourceMonitor.sort.direction").getAttribute("data-ac-state")
      ).toBe("asc");
      // session-c has cpuPercent: null. An Unknown must never head the list of
      // biggest consumers, and reversing must not promote it either.
      expect(order(rendered.root)).toEqual(["session-b", "session-a", "session-c"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 18b
  it("sorts by private bytes, process count and name", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "private");
      expect(order(rendered.root)).toEqual(["session-a", "session-b", "session-c"]);
      await flipDirection(rendered.root);
      expect(order(rendered.root)).toEqual(["session-b", "session-a", "session-c"]);

      await sortBy(rendered.root, "processes");
      // 3, 1, 1 — the tie between b and c breaks by sessionId ascending.
      expect(order(rendered.root)).toEqual(["session-a", "session-b", "session-c"]);
      await flipDirection(rendered.root);
      expect(order(rendered.root)).toEqual(["session-b", "session-c", "session-a"]);

      await sortBy(rendered.root, "name");
      // Name opens ascending, unlike the three metrics.
      expect(
        must(rendered.root, "resourceMonitor.sort.direction").getAttribute("data-ac-state")
      ).toBe("asc");
      expect(order(rendered.root)).toEqual(["session-a", "session-b", "session-c"]);
      await flipDirection(rendered.root);
      expect(order(rendered.root)).toEqual(["session-c", "session-b", "session-a"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 18c
  it("breaks ties by sessionId ascending, in both directions and across a poll", async () => {
    const harness = makeHarness(tieSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      // Snapshot order is tie-z, tie-a. A mutant that drops the tie-break
      // leaves them that way.
      expect(order(rendered.root)).toEqual(["tie-a", "tie-z"]);
      await flipDirection(rendered.root);
      expect(order(rendered.root)).toEqual(["tie-a", "tie-z"]);
      await advance(harness);
      expect(order(rendered.root)).toEqual(["tie-a", "tie-z"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 19
  it("pins one expanded row at its index across a poll, and releases it on collapse", async () => {
    const harness = makeHarness(pinSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      expect(order(rendered.root)).toEqual(["p-1", "p-2", "p-3", "p-4", "p-5"]);

      click(must(rendered.root, "resourceMonitor.group.p-3.toggle"));
      await Promise.resolve();

      // p-5 jumps to the front, which would push p-3 from index 2 to index 3.
      await advance(harness, (s) => {
        s.groups[4].cpuPercent = 100;
      });
      expect(order(rendered.root)).toEqual(["p-5", "p-1", "p-3", "p-2", "p-4"]);

      click(must(rendered.root, "resourceMonitor.group.p-3.toggle"));
      await Promise.resolve();
      expect(order(rendered.root)).toEqual(["p-5", "p-1", "p-2", "p-3", "p-4"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 19b
  it("pins several expanded rows and releases only the one collapsed", async () => {
    const harness = makeHarness(pinSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      click(must(rendered.root, "resourceMonitor.group.p-1.toggle"));
      click(must(rendered.root, "resourceMonitor.group.p-2.toggle"));
      await Promise.resolve();

      // Reverse the metric outright: without the pins the order would invert.
      await advance(harness, (s) => {
        [50, 40, 30, 20, 10].forEach((_, i) => {
          s.groups[i].cpuPercent = 10 * (i + 1);
        });
      });
      expect(order(rendered.root)).toEqual(["p-1", "p-2", "p-5", "p-4", "p-3"]);

      click(must(rendered.root, "resourceMonitor.group.p-2.toggle"));
      await Promise.resolve();
      // p-2 falls back to its sorted position (last); p-1 is still pinned at 0.
      expect(order(rendered.root)).toEqual(["p-1", "p-5", "p-4", "p-3", "p-2"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 19c
  it("clamps pins past the end of a shrunken list, deterministically", async () => {
    const harness = makeHarness(pinSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      click(must(rendered.root, "resourceMonitor.group.p-4.toggle"));
      click(must(rendered.root, "resourceMonitor.group.p-5.toggle"));
      await Promise.resolve();
      expect(order(rendered.root)).toEqual(["p-1", "p-2", "p-3", "p-4", "p-5"]);

      // Three entries left, and the two pinned rows now top the metric, so a
      // missing clamp or a lost order would be visible.
      await advance(harness, (s) => {
        s.groups = s.groups.filter((g) => g.sessionId !== "p-2" && g.sessionId !== "p-3");
        s.groups[1].cpuPercent = 90;
        s.groups[2].cpuPercent = 80;
      });
      // Sorted would be p-4, p-5, p-1. Pinned at 3 and 4, both clamp to the end
      // in ascending recorded-index order.
      expect(order(rendered.root)).toEqual(["p-1", "p-4", "p-5"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 19d
  it("never resurrects a pinned row that stopped matching the filter", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      await typePid(rendered.root, "4242");
      expect(order(rendered.root)).toEqual(["session-a"]);
      expect(
        must(rendered.root, "resourceMonitor.group.session-a.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("true");

      await advance(harness, (s) => {
        s.groups[0].processes = s.groups[0].processes.filter((p) => p.pid !== 4242);
      });
      // Reinsertion only ever repositions a row already in the sorted list.
      expect(order(rendered.root)).toHaveLength(0);
      expect(maybe(rendered.root, "resourceMonitor.group.session-a")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  // 19e
  it("re-registers the pins at their new positions when the direction changes", async () => {
    const harness = makeHarness(pinSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      click(must(rendered.root, "resourceMonitor.group.p-1.toggle"));
      click(must(rendered.root, "resourceMonitor.group.p-2.toggle"));
      await Promise.resolve();

      await flipDirection(rendered.root);
      // The direction change empties the pin map; the open rows are re-pinned
      // at their NEW sorted positions in the same pass.
      expect(order(rendered.root)).toEqual(["p-5", "p-4", "p-3", "p-2", "p-1"]);

      // The mutation is what makes this non-vacuous: with the metric moved, an
      // unregistered pin lets the two rows swap.
      await advance(harness, (s) => {
        s.groups[0].cpuPercent = 40;
        s.groups[1].cpuPercent = 50;
      });
      expect(order(rendered.root)).toEqual(["p-5", "p-4", "p-3", "p-2", "p-1"]);
    } finally {
      rendered.cleanup();
    }
  });

  // 19f — pin indices are ordered numerically, not as strings.
  it("reinserts pins in numeric index order past index 9", async () => {
    const harness = makeHarness(numericPinSnapshot());
    const rendered = await renderApp(harness);
    try {
      await sortBy(rendered.root, "cpu");
      const all = Array.from({ length: 12 }, (_, i) => `n-${String(i).padStart(2, "0")}`);
      expect(order(rendered.root)).toEqual(all);

      // Expand every row. Nothing reorders between clicks, so each group is
      // registered at its own index and the recorded indices run 0..11 — which
      // is the only way indices past 9 ever exist to be compared.
      for (const sessionId of all) {
        click(must(rendered.root, `resourceMonitor.group.${sessionId}.toggle`));
      }
      await Promise.resolve();
      // Joined rather than compared as arrays: a twelve-element array diff
      // prints as "Array(12)" and says nothing about which rows moved.
      expect(order(rendered.root).join(" ")).toBe(all.join(" "));

      // Keep the rows recorded at 2, 3, 10 and 11, and reverse their metric so
      // the sorted order is the exact opposite of the recorded order. Every
      // pin now clamps, and the clamp is where the comparator shows: each
      // insertion index is min(recorded, current length), so the ORDER the
      // pins are walked in decides the result.
      await advance(harness, (s) => {
        s.groups = s.groups.filter((g) =>
          ["n-02", "n-03", "n-10", "n-11"].includes(g.sessionId)
        );
        const byId = new Map(s.groups.map((g) => [g.sessionId, g]));
        byId.get("n-11")!.cpuPercent = 90;
        byId.get("n-10")!.cpuPercent = 80;
        byId.get("n-03")!.cpuPercent = 70;
        byId.get("n-02")!.cpuPercent = 60;
      });

      // Three outcomes are distinguishable here, which is what makes this
      // test strong in both directions:
      //   numeric pins (2, 3, 10, 11)      -> n-02, n-03, n-10, n-11  <- correct
      //   string pins  ("10","11","2","3") -> n-10, n-11, n-02, n-03
      //   no pinning at all (plain sorted) -> n-11, n-10, n-03, n-02
      expect(order(rendered.root)).toEqual(["n-02", "n-03", "n-10", "n-11"]);
    } finally {
      rendered.cleanup();
    }
  });
});
