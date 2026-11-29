// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { click, input, waitFor } from "../shared/testing/ui-harness";
import { resourceMonitorStore } from "../shared/stores/resourceMonitor";
import type { ResourceSnapshot } from "../shared/types";
import {
  baseSnapshot,
  DEFAULT_KILL_RESULT,
  makeHarness,
  renderApp,
  advance,
  settle,
  must,
  maybe,
  counter,
  order,
  chips,
  pidInput,
  searchInput,
  typePid,
  typeSearch,
  key,
  installIntegralViewHooks,
} from "../shared/testing/resource-monitor-integral-harness";

describe("Resource Monitor integral view", () => {
  installIntegralViewHooks();

  // 0
  it("guards the fixture: every call returns a fresh equal snapshot", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      const first = await harness.fake.invoke("get_resource_snapshot");
      const second = await harness.fake.invoke("get_resource_snapshot");
      // If these were the same object, setSnapshot would emit nothing and every
      // "survives a poll" assertion below would pass vacuously.
      expect(first).not.toBe(second);
      expect(first).toEqual(second);

      const before = must(rendered.root, "resourceMonitor.group.session-a");
      await advance(harness);
      const after = must(rendered.root, "resourceMonitor.group.session-a");
      expect(after).not.toBe(before);
    } finally {
      rendered.cleanup();
    }
  });

  // 7
  it("filters to the group holding the PID and counts the matching process", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "5120");
      expect(order(rendered.root)).toEqual(["session-b"]);
      expect(counter(rendered.root)).toBe(
        "Showing 1 of 3 agents - 1 matching process"
      );
      expect(counter(rendered.root)).not.toContain("matched by root PID only");
    } finally {
      rendered.cleanup();
    }
  });

  // 7c
  it("renders the counter with no filter active and never gates it", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      // must() throws if a mutant restores <Show when={filtersActive()}>.
      expect(counter(rendered.root)).toBe("Showing 3 of 3 agents");

      click(must(rendered.root, "resourceMonitor.filter.status.inactive"));
      await Promise.resolve();
      // The total stays 3: a mutant reading filteredGroups().length for T
      // changes the second number.
      expect(counter(rendered.root)).toBe("Showing 1 of 3 agents");

      click(must(rendered.root, "resourceMonitor.filter.status.all"));
      await Promise.resolve();
      expect(counter(rendered.root)).toBe("Showing 3 of 3 agents");
    } finally {
      rendered.cleanup();
    }
  });

  // 8
  it("counts two PIDs in one group once as a group and twice as processes", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "4242, 4243");
      expect(order(rendered.root)).toEqual(["session-a"]);
      expect(counter(rendered.root)).toBe(
        "Showing 1 of 3 agents - 2 matching processes"
      );
    } finally {
      rendered.cleanup();
    }
  });

  // 9
  it("reports a root-only match separately from a process match", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      // 300 is session-c's rootPid and is absent from its processes[].
      await typePid(rendered.root, "300");
      expect(order(rendered.root)).toEqual(["session-c"]);
      expect(counter(rendered.root)).toBe(
        "Showing 1 of 3 agents - 0 matching processes, 1 matched by root PID only"
      );
    } finally {
      rendered.cleanup();
    }
  });

  // 9b
  it("counts a group matching both ways as a process match and not a root-only one", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      // 100 is session-a's rootPid (absent from its processes[]); 4242 is one
      // of its processes. One group, matched both ways.
      await typePid(rendered.root, "100, 4242");
      expect(order(rendered.root)).toEqual(["session-a"]);
      expect(counter(rendered.root)).toBe(
        "Showing 1 of 3 agents - 1 matching process"
      );
      expect(counter(rendered.root)).not.toContain("matched by root PID only");
      for (const pid of [100, 4242]) {
        expect(
          must(rendered.root, `resourceMonitor.filter.pid.chip.${pid}`).getAttribute(
            "data-ac-state"
          )
        ).toBe("matched");
      }
    } finally {
      rendered.cleanup();
    }
  });

  // 10
  it("shows no chip until the debounce window has elapsed", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      input(pidInput(rendered.root), "5120");
      expect(chips(rendered.root)).toHaveLength(0);
      await settle();
      expect(chips(rendered.root)).toHaveLength(1);
    } finally {
      rendered.cleanup();
    }
  });

  // 10b
  it("cancels the pending apply on every keystroke", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      input(pidInput(rendered.root), "42");
      input(pidInput(rendered.root), "4242");
      await settle();

      expect(chips(rendered.root).map((c) => c.getAttribute("data-ac-testid"))).toEqual([
        "resourceMonitor.filter.pid.chip.4242",
      ]);

      // The clear is required, not tidying: under the set {4242} the group of
      // PID 42 is filtered out, and "not expanded" on an absent row passes
      // under the mutant. Clearing the PID filter collapses nothing, so the row
      // comes back carrying whatever expansion state it really had.
      click(must(rendered.root, "resourceMonitor.filter.pid.clear"));
      await settle();
      expect(
        must(rendered.root, "resourceMonitor.group.session-c.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("false");
      // ...while the group the set really did match is open.
      expect(
        must(rendered.root, "resourceMonitor.group.session-a.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("true");
    } finally {
      rendered.cleanup();
    }
  });

  // 10c
  it("cancels a pending apply when either clear button is used", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "5120");
      input(pidInput(rendered.root), "4242");
      click(must(rendered.root, "resourceMonitor.filter.pid.clear"));
      // A real wait: "zero chips" is already true the instant after the clear,
      // so a waitFor would return before the timer could have fired and the
      // "flush does not cancel" mutant would survive.
      await settle();
      expect(chips(rendered.root)).toHaveLength(0);
      expect(order(rendered.root)).toHaveLength(3);

      // Same for Clear filters. A status filter first, so the button is there.
      click(must(rendered.root, "resourceMonitor.filter.status.active"));
      await Promise.resolve();
      input(pidInput(rendered.root), "4242");
      click(must(rendered.root, "resourceMonitor.filter.clear"));
      await settle();
      expect(chips(rendered.root)).toHaveLength(0);
      expect(order(rendered.root)).toHaveLength(3);
    } finally {
      rendered.cleanup();
    }
  });

  // 11
  it("applies the valid PIDs of a mixed input and names the rejected tokens", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "5120, abc, 42a, -5");
      // The list is never blanked for a typo in the fourth PID.
      expect(order(rendered.root)).toEqual(["session-b"]);
      const notice = must(rendered.root, "resourceMonitor.filter.pid.error");
      expect(notice.textContent).toContain("abc");
      expect(notice.textContent).toContain("42a");
      expect(notice.textContent).toContain("-5");
      expect(notice.getAttribute("data-ac-state")).toBe("warn");
      expect(pidInput(rendered.root).getAttribute("aria-invalid")).toBe("true");
    } finally {
      rendered.cleanup();
    }
  });

  // 11b
  it("truncates beyond 32 PIDs and says so", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(
        rendered.root,
        Array.from({ length: 40 }, (_, i) => 1000 + i).join(",")
      );
      expect(
        must(rendered.root, "resourceMonitor.filter.pid.error").textContent
      ).toContain("Only the first 32 PIDs are applied.");
      expect(chips(rendered.root)).toHaveLength(32);
    } finally {
      rendered.cleanup();
    }
  });

  // 12
  it("applies no PID filter at all when every token is invalid", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "abc, xyz");
      expect(order(rendered.root)).toHaveLength(3);
      expect(chips(rendered.root)).toHaveLength(0);
      expect(
        must(rendered.root, "resourceMonitor.filter.pid.error").getAttribute(
          "data-ac-state"
        )
      ).toBe("error");
    } finally {
      rendered.cleanup();
    }
  });

  // 13 + 13b
  it("states only that a PID is absent from the snapshot, and flags partial coverage", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "9999");
      expect(order(rendered.root)).toHaveLength(0);
      const empty = must(rendered.root, "resourceMonitor.empty");
      // Never "does not exist", "died", or "is not an agent process".
      expect(empty.textContent).toContain(
        "No process in this snapshot matches PID 9999"
      );
      expect(
        must(rendered.root, "resourceMonitor.filter.pid.chip.9999").getAttribute(
          "data-ac-state"
        )
      ).toBe("unmatched");

      // 13b: session-b is partially observed and does NOT match 9999, so it is
      // not visible; a visible-only rule would suppress the one notice that
      // explains the empty screen.
      expect(maybe(rendered.root, "resourceMonitor.filter.coverage")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  // 14a, 14b, 14c
  it("shows the partial pill on its own cause and the coverage notice on another", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      // 14b: no PID applied — pill yes, coverage no. They share a cause, not a
      // condition.
      expect(maybe(rendered.root, "resourceMonitor.group.session-b.partial")).not.toBeNull();
      expect(maybe(rendered.root, "resourceMonitor.filter.coverage")).toBeNull();
      // 14c: a fully observed group carries no pill.
      expect(maybe(rendered.root, "resourceMonitor.group.session-a.partial")).toBeNull();

      // 14a: the partial group visible AND a PID applied — both present.
      await typePid(rendered.root, "5120");
      expect(order(rendered.root)).toEqual(["session-b"]);
      expect(maybe(rendered.root, "resourceMonitor.group.session-b.partial")).not.toBeNull();
      expect(maybe(rendered.root, "resourceMonitor.filter.coverage")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  // 15
  it("composes filters with AND and still calls a present PID matched", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.filter.status.inactive"));
      await Promise.resolve();
      await typePid(rendered.root, "5120");

      expect(order(rendered.root)).toHaveLength(0);
      // The GENERIC text, because the PID set is not the only active filter.
      expect(must(rendered.root, "resourceMonitor.empty").textContent).toContain(
        "No agents match the filters"
      );
      // Chip state is computed against the whole snapshot: 5120 IS in it, so
      // calling it unmatched would be a false claim.
      expect(
        must(rendered.root, "resourceMonitor.filter.pid.chip.5120").getAttribute(
          "data-ac-state"
        )
      ).toBe("matched");
    } finally {
      rendered.cleanup();
    }
  });

  // 16
  it("clears both inputs with Clear filters and one input with its own clear", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "5120");
      await typeSearch(rendered.root, "beta");
      expect(order(rendered.root)).toEqual(["session-b"]);

      click(must(rendered.root, "resourceMonitor.filter.pid.clear"));
      await settle();
      expect(chips(rendered.root)).toHaveLength(0);
      // Search survives its neighbour's clear.
      expect(searchInput(rendered.root).value).toBe("beta");
      expect(order(rendered.root)).toEqual(["session-b"]);

      await typePid(rendered.root, "5120");
      click(must(rendered.root, "resourceMonitor.filter.clear"));
      await settle();
      expect(pidInput(rendered.root).value).toBe("");
      expect(searchInput(rendered.root).value).toBe("");
      expect(order(rendered.root)).toHaveLength(3);
      expect(counter(rendered.root)).toBe("Showing 3 of 3 agents");
    } finally {
      rendered.cleanup();
    }
  });

  // 16b
  it("searches name, agent, room, project and process names, case-insensitively", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      const cases: ReadonlyArray<[string, string[]]> = [
        ["beta-agent", ["session-b"]], // group.name
        ["dev-docs", ["session-c"]], // group.agent
        ["wg-1-alpha", ["session-a"]], // group.workgroup
        ["ProjB", ["session-b"]], // group.project
        ["python", ["session-b"]], // a process name
        ["ALPHA-AGENT", ["session-a"]], // case-insensitive
      ];
      for (const [query, expected] of cases) {
        await typeSearch(rendered.root, query);
        expect(order(rendered.root), `search ${query}`).toEqual(expected);
      }

      await typeSearch(rendered.root, "zzz-nothing");
      expect(order(rendered.root)).toHaveLength(0);
      expect(must(rendered.root, "resourceMonitor.empty").textContent).toContain(
        "No agents match the filters"
      );
    } finally {
      rendered.cleanup();
    }
  });

  // 17
  it("expands every matching group at once and keeps a manual collapse", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "4242, 5120");
      expect(order(rendered.root)).toEqual(["session-a", "session-b"]);
      for (const sessionId of ["session-a", "session-b"]) {
        expect(
          must(rendered.root, `resourceMonitor.group.${sessionId}.toggle`).getAttribute(
            "aria-expanded"
          )
        ).toBe("true");
      }

      click(must(rendered.root, "resourceMonitor.group.session-a.toggle"));
      await advance(harness);
      // A manual collapse wins until the applied PID set changes again.
      expect(
        must(rendered.root, "resourceMonitor.group.session-a.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("false");
      expect(
        must(rendered.root, "resourceMonitor.group.session-b.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("true");
    } finally {
      rendered.cleanup();
    }
  });

  // 17b — the auto-expansion race found reviewing 2df94e2.
  it("auto-expands when the matching snapshot arrives after the PID was applied", async () => {
    // The precondition is "the applied PID set changed while there was nothing
    // to match it against". An empty group list is the deterministic form of
    // that: the store's snapshot signal is module-level and survives between
    // tests in this file, so asserting a literal null snapshot would make this
    // test depend on running first.
    const empty = baseSnapshot();
    empty.groups = [];
    const harness = makeHarness(empty);
    const rendered = await renderApp(harness);
    try {
      expect(order(rendered.root)).toHaveLength(0);
      expect(resourceMonitorStore.snapshot?.groups ?? []).toHaveLength(0);

      await typePid(rendered.root, "4242");
      // Nothing to expand yet, and nothing is claimed about the PID either.
      expect(order(rendered.root)).toHaveLength(0);

      // Now the groups land. The applied set has not changed since, so an
      // implementation that recorded the set as "already handled" against the
      // empty list never expands anything from here on.
      harness.state.current = baseSnapshot();
      await advance(harness);

      expect(order(rendered.root)).toEqual(["session-a"]);
      expect(
        must(rendered.root, "resourceMonitor.group.session-a.toggle").getAttribute(
          "aria-expanded"
        )
      ).toBe("true");
      expect(
        maybe(rendered.root, "resourceMonitor.group.session-a.process.4242")
      ).not.toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  // 20
  it("sums every group's process count in the tile, unaffected by filters", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      const expected = baseSnapshot().groups.reduce((n, g) => n + g.processCount, 0);
      expect(expected).toBe(5);
      expect(
        must(rendered.root, "resourceMonitor.summary.processCount").textContent
      ).toContain(String(expected));

      // Pins the tile order that the plan documents in prose.
      const tiles = Array.from(
        must(rendered.root, "resourceMonitor.summary").querySelectorAll(".rm-status-tile")
      ).map((el) => el.getAttribute("data-ac-testid"));
      expect(tiles).toEqual([
        "resourceMonitor.summary.state",
        "resourceMonitor.summary.activeGroups",
        "resourceMonitor.summary.processCount",
        "resourceMonitor.summary.appPrivateBytes",
      ]);

      await typePid(rendered.root, "5120");
      expect(order(rendered.root)).toEqual(["session-b"]);
      // No other tile reacts to filtering, and neither does this one.
      expect(
        must(rendered.root, "resourceMonitor.summary.processCount").textContent
      ).toContain(String(expected));
    } finally {
      rendered.cleanup();
    }
  });

  // 21
  it("indents the process tree by depth, clamped, with no calc()", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.group.session-a.toggle"));
      await Promise.resolve();

      const cell = (pid: number): HTMLElement =>
        must(rendered.root, `resourceMonitor.group.session-a.process.${pid}.name`);
      expect(cell(4242).style.paddingLeft).toBe("0px");
      expect(cell(4243).style.paddingLeft).toBe("24px");
      // Clamped at 6 so a deep tree cannot push the name out of its column.
      expect(cell(4244).style.paddingLeft).toBe("72px");

      expect(
        must(rendered.root, "resourceMonitor.group.session-a.process.4243").getAttribute(
          "title"
        )
      ).toBe("PID 4243 - parent 4242");

      // A group whose depths are all absent renders exactly as it does today.
      click(must(rendered.root, "resourceMonitor.group.session-c.toggle"));
      await Promise.resolve();
      expect(
        must(rendered.root, "resourceMonitor.group.session-c.process.42.name").style
          .paddingLeft
      ).toBe("0px");
      expect(
        must(rendered.root, "resourceMonitor.group.session-c.process.42").getAttribute(
          "title"
        )
      ).toBe("PID 42");
    } finally {
      rendered.cleanup();
    }
  });

  // 22
  it("keeps the counter's process total equal to the marked rows", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "4242, 5120");
      expect(order(rendered.root)).toEqual(["session-a", "session-b"]);
      expect(counter(rendered.root)).toContain("2 matching processes");

      const marked = rendered.root.querySelectorAll('[data-ac-state="pid-match"]');
      expect(marked).toHaveLength(2);
    } finally {
      rendered.cleanup();
    }
  });

  // 23
  it("labels the kill dialog, focuses Cancel and cycles Tab inside it", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.group.session-a.kill"));
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).not.toBeNull();
      });

      const dialog = must(rendered.root, "resourceMonitor.killConfirm.dialog");
      expect(dialog.getAttribute("role")).toBe("dialog");
      expect(dialog.getAttribute("aria-modal")).toBe("true");
      expect(dialog.getAttribute("tabindex")).toBe("-1");
      const labelledBy = dialog.getAttribute("aria-labelledby");
      expect(labelledBy).toBeTruthy();
      expect(dialog.querySelector(`#${labelledBy}`)?.tagName).toBe("H2");

      const cancel = must(rendered.root, "resourceMonitor.killConfirm.cancel");
      const confirm = must(rendered.root, "resourceMonitor.killConfirm.confirm");
      // Never the destructive button.
      expect(document.activeElement).toBe(cancel);

      confirm.focus();
      expect(key(dialog, { key: "Tab" }).defaultPrevented).toBe(true);
      expect(document.activeElement).toBe(cancel);

      expect(key(dialog, { key: "Tab", shiftKey: true }).defaultPrevented).toBe(true);
      expect(document.activeElement).toBe(confirm);
    } finally {
      rendered.cleanup();
    }
  });

  // 23b
  it("holds focus on the dialog itself while a kill is in flight", async () => {
    // A holder rather than a bare `let`: TypeScript narrows a closure-assigned
    // local to `never` at the call site below.
    const release: { fn: (() => void) | null } = { fn: null };
    const harness = makeHarness(
      baseSnapshot(),
      () =>
        new Promise((resolve) => {
          release.fn = () => resolve(DEFAULT_KILL_RESULT);
        })
    );
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.group.session-a.kill"));
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).not.toBeNull();
      });
      click(must(rendered.root, "resourceMonitor.killConfirm.confirm"));

      const dialog = must(rendered.root, "resourceMonitor.killConfirm.dialog");
      await waitFor(() => {
        expect(document.activeElement).toBe(dialog);
      });

      // Both buttons are disabled, so the enabled list is empty. A handler that
      // only special-cases the two buttons lets both keys escape from here.
      expect(key(dialog, { key: "Escape" }).defaultPrevented).toBe(false);
      expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).not.toBeNull();

      for (const shiftKey of [false, true]) {
        expect(key(dialog, { key: "Tab", shiftKey }).defaultPrevented).toBe(true);
        expect(document.activeElement).toBe(dialog);
      }
    } finally {
      release.fn?.();
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).toBeNull();
      });
      rendered.cleanup();
    }
  });

  // 23c
  it("returns focus to the Agents heading when a finalized kill removes the group", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.group.session-a.kill"));
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).not.toBeNull();
      });

      // The precondition of this path, established rather than assumed: with a
      // poll in flight, refresh() returns the earlier request through
      // `if (inFlight) return inFlight;` and could still carry the group.
      expect(resourceMonitorStore.loading).toBe(false);
      const before = harness.fake.callsFor("get_resource_snapshot").length;

      // The refresh that follows the kill drops the group.
      harness.state.current.groups = harness.state.current.groups.filter(
        (g) => g.sessionId !== "session-a"
      );

      click(must(rendered.root, "resourceMonitor.killConfirm.confirm"));
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.group.session-a")).toBeNull();
      });
      expect(harness.fake.callsFor("get_resource_snapshot")).toHaveLength(before + 1);

      const heading = must(rendered.root, "resourceMonitor.groups.heading");
      expect(document.activeElement).toBe(heading);
      expect(document.activeElement).not.toBe(document.body);
    } finally {
      rendered.cleanup();
    }
  });

  // 23d
  it("returns focus to a re-queried Kill button after a poll replaced every row", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      click(must(rendered.root, "resourceMonitor.group.session-a.kill"));
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).not.toBeNull();
      });

      // Every row node is replaced underneath the open modal, so a DOM
      // reference stored at open time would now be detached.
      await advance(harness);

      key(must(rendered.root, "resourceMonitor.killConfirm.dialog"), { key: "Escape" });
      await waitFor(() => {
        expect(maybe(rendered.root, "resourceMonitor.killConfirm.dialog")).toBeNull();
      });

      expect(document.activeElement).toBe(
        must(rendered.root, "resourceMonitor.group.session-a.kill")
      );
      expect(document.activeElement).not.toBe(document.body);
    } finally {
      rendered.cleanup();
    }
  });

  // 24
  it("disables both filter inputs when monitoring is off", async () => {
    const disabled = baseSnapshot();
    disabled.monitorEnabled = false;
    const harness = makeHarness(disabled);
    const rendered = await renderApp(harness);
    try {
      expect(pidInput(rendered.root).disabled).toBe(true);
      expect(searchInput(rendered.root).disabled).toBe(true);
      expect(pidInput(rendered.root).getAttribute("title")).toContain("disabled");
    } finally {
      rendered.cleanup();
    }
  });

  // 25
  it("keeps filtering the retained snapshot after a failed refresh", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      await typePid(rendered.root, "5120");
      expect(order(rendered.root)).toEqual(["session-b"]);

      harness.state.fail = true;
      await advance(harness);
      expect(resourceMonitorStore.error).not.toBeNull();
      // keepLastSnapshot is on, so the rows are still there and still filtered.
      expect(order(rendered.root)).toEqual(["session-b"]);
      expect(counter(rendered.root)).toBe(
        "Showing 1 of 3 agents - 1 matching process"
      );
    } finally {
      harness.state.fail = false;
      rendered.cleanup();
    }
  });

  // 25b, 25c, 25d
  it("renders every metric cell, hides exactly one element, and leaves the process header at six", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      for (const sessionId of ["session-a", "session-b", "session-c"]) {
        for (const metric of [
          "processCount",
          "privateBytes",
          "workingSetBytes",
          "cpu",
        ]) {
          // Presence, not visibility: jsdom lays nothing out (11.6).
          expect(
            maybe(rendered.root, `resourceMonitor.group.${sessionId}.${metric}`),
            `${sessionId}.${metric}`
          ).not.toBeNull();
        }
        expect(
          must(rendered.root, `resourceMonitor.group.${sessionId}.workingSetBytes`).className
        ).not.toContain("rm-automation-metric");
      }

      const hidden = Array.from(
        rendered.root.querySelectorAll(".rm-automation-metric")
      );
      expect(hidden).toHaveLength(1);
      expect(hidden[0].getAttribute("data-ac-testid")).toBe(
        "resourceMonitor.summary.appWorkingSetBytes"
      );

      click(must(rendered.root, "resourceMonitor.group.session-a.toggle"));
      await Promise.resolve();
      const header = rendered.root.querySelector(".rm-process-header");
      if (!header) throw new Error("missing .rm-process-header");
      // A seventh cell would desynchronize the header from its rows, which
      // share a six-track template. No test would otherwise catch that.
      expect(Array.from(header.querySelectorAll("span")).map((s) => s.textContent)).toEqual([
        "Process",
        "PID",
        "Private",
        "Working Set",
        "CPU",
        "Kill Scope",
      ]);
    } finally {
      rendered.cleanup();
    }
  });

  // The retired per-agent socket field leaves no element behind.
  it("renders no retired socket tile or cell, and seven cells per group row", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      const retiredSummaryId = "resourceMonitor.summary." + "network";
      expect(
        rendered.root.querySelector(`[data-ac-testid="${retiredSummaryId}"]`)
      ).toBeNull();
      for (const groupId of ["session-a", "session-b", "session-c"]) {
        const retiredGroupId = `resourceMonitor.group.${groupId}.` + "network";
        expect(
          rendered.root.querySelector(`[data-ac-testid="${retiredGroupId}"]`),
          retiredGroupId
        ).toBeNull();
      }
      const mains = Array.from(rendered.root.querySelectorAll(".rm-group-main"));
      expect(mains).toHaveLength(3);
      for (const main of mains) {
        expect(main.children).toHaveLength(7);
      }
    } finally {
      rendered.cleanup();
    }
  });

  // A healthy snapshot reads OK even when it still carries an unknown
  // value of the removed per-agent socket field.
  it("renders the healthy state as OK on the State tile and the group row", async () => {
    const okSnapshot = {
      ...baseSnapshot(),
      overallState: "ok",
      ...({ ["network" + "State"]: "unknown" } as Record<string, unknown>),
      groups: [{ ...baseSnapshot().groups[0], ...({ ["network" + "State"]: "unknown" } as Record<string, unknown>) }] } as unknown as ResourceSnapshot;
    const harness = makeHarness(okSnapshot);
    const rendered = await renderApp(harness);
    try {
      const tile = must(rendered.root, "resourceMonitor.summary.state");
      expect(tile.className).toBe("rm-status-tile state-ok");
      expect(tile.getAttribute("data-ac-state")).toBe("ok");
      expect(tile.textContent).toContain("OK");
      const rows = Array.from(rendered.root.querySelectorAll(".rm-group-row"));
      expect(rows).toHaveLength(1);
      expect(rows[0].matches(".rm-group-row.state-ok")).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });

  // The caption strip: one strip, seven spans over the row's seven
  // cells, six captions, and the seventh span empty for the Kill track.
  it("renders one column-header strip whose spans match the row cells", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      expect(rendered.root.querySelectorAll(".rm-column-header")).toHaveLength(1);
      const strip = must(rendered.root, "resourceMonitor.columnHeader");
      expect(strip.getAttribute("aria-hidden")).toBe("true");
      // Two children: the caption grid and the 64px Kill spacer.
      expect(strip.children).toHaveLength(2);
      expect(strip.children[1].textContent).toBe("");

      const captions = must(rendered.root, "resourceMonitor.columnHeader.main");
      expect(Array.from(captions.children).map((el) => el.textContent)).toEqual([
        "",
        "Agent",
        "State",
        "Procs",
        "Private",
        "Working set",
        "CPU",
      ]);

      // The drift guard, and the reason the first caption is empty: one span per
      // row cell, the unlabeled expander included.
      const row = must(rendered.root, "resourceMonitor.group.session-a.toggle");
      expect(row.children).toHaveLength(7);
      expect(captions.children).toHaveLength(row.children.length);
    } finally {
      rendered.cleanup();
    }
  });

  it("renders no strip when the list is empty and none when filters empty it", async () => {
    const harness = makeHarness({ ...baseSnapshot(), groups: [] });
    const rendered = await renderApp(harness);
    try {
      expect(maybe(rendered.root, "resourceMonitor.columnHeader")).toBeNull();
      expect(maybe(rendered.root, "resourceMonitor.empty")).not.toBeNull();
    } finally {
      rendered.cleanup();
    }

    const filtered = makeHarness();
    const second = await renderApp(filtered);
    try {
      expect(maybe(second.root, "resourceMonitor.columnHeader")).not.toBeNull();
      await typePid(second.root, "9999");
      expect(order(second.root)).toHaveLength(0);
      // A caption strip over nothing is the one state variant A must not show.
      expect(maybe(second.root, "resourceMonitor.columnHeader")).toBeNull();
    } finally {
      second.cleanup();
    }
  });

  it("titles every metric cell, so the narrow layout still names each value", async () => {
    const harness = makeHarness();
    const rendered = await renderApp(harness);
    try {
      const titles: ReadonlyArray<[string, string]> = [
        ["state", "State"],
        ["processCount", "Processes"],
        ["privateBytes", "Private memory"],
        ["workingSetBytes", "Working set"],
        ["cpu", "CPU"],
      ];
      for (const [suffix, title] of titles) {
        expect(
          must(rendered.root, `resourceMonitor.group.session-a.${suffix}`).getAttribute(
            "title"
          ),
          suffix
        ).toBe(title);
      }
      // The expander is not a value and gets no tooltip.
      const row = must(rendered.root, "resourceMonitor.group.session-a.toggle");
      expect(row.children[0].getAttribute("title")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });
});
