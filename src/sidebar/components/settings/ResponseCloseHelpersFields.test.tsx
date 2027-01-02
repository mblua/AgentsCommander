// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { FakeTransport } from "../../../shared/testing/fake-transport";
import { click, input, renderWithFakeTransport } from "../../../shared/testing/ui-harness";
import type { ResponseCloseHelperEntry } from "../../../shared/types";
import {
  HELPER_CHECK_DEBOUNCE_MS, ResponseCloseHelpersFields,
} from "./ResponseCloseHelpersFields";

const PREVIEW = "preview_response_close_helper";
const rule = (pattern: string, enabled = true) => ({ pattern, enabled });
const rules = (count: number) => Array.from({ length: count }, (_, n) => rule(`helper-${n}`));

let cleanup: (() => void) | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  vi.useRealTimers();
});

function mount(initial?: ResponseCloseHelperEntry[]) {
  const fake = new FakeTransport();
  fake.resolve(PREVIEW, { error: null, broad: false });
  const [helpers, setHelpers] = createSignal(initial);
  const view = renderWithFakeTransport(() => (
    <ResponseCloseHelpersFields helpers={helpers()} onChange={setHelpers} testid="row" />
  ), fake);
  cleanup = view.cleanup;
  const find = <T extends HTMLElement>(id: string) =>
    view.root.querySelector<T>(`[data-ac-testid="row.responseCloseHelpers.${id}"]`);
  return {
    fake, helpers, find, root: view.root,
    pattern: (n: number) => find<HTMLInputElement>(`${n}.pattern`)!,
    status: (n: number) => find(`${n}.status`)?.textContent ?? null,
  };
}

const waitForCheck = () => vi.advanceTimersByTimeAsync(HELPER_CHECK_DEBOUNCE_MS);

describe("ResponseCloseHelpersFields list", () => {
  it("adds, edits, turns off and removes a rule", () => {
    const { helpers, find, pattern } = mount();
    click(find("add")!);
    expect(helpers()).toEqual([rule("")]);
    input(pattern(0), "mcp-.*");
    click(find("add")!);
    input(pattern(1), "other");
    expect(helpers()).toEqual([rule("mcp-.*"), rule("other")]);
    click(find("0.enabled")!);
    expect(helpers()).toEqual([rule("mcp-.*", false), rule("other")]);
    click(find("0.remove")!);
    expect(helpers()).toEqual([rule("other")]);
    expect(pattern(0).value).toBe("other");
  });

  it("keeps the same focused input while typing", () => {
    const { pattern } = mount([rule("a")]);
    const before = pattern(0);
    before.focus();
    input(before, "ab");
    expect(pattern(0)).toBe(before);
    expect(document.activeElement).toBe(before);
  });

  it("shows an unreadable rule as JSON and only lets it be removed", () => {
    const { helpers, find, pattern, root } = mount([{ pattern: "x" }, rule("a")]);
    expect(root.textContent).toContain('This rule is not readable and is ignored: {"pattern":"x"}');
    expect(pattern(0)).toBeNull();
    expect(find("0.enabled")).toBeNull();
    input(pattern(1), "ab");
    expect(helpers()).toEqual([{ pattern: "x" }, rule("ab")]);
    click(find("0.remove")!);
    expect(helpers()).toEqual([rule("ab")]);
  });

  it.each([[15, false, false], [16, true, false], [17, true, true]])(
    "with %i rules: add disabled %s, warning %s",
    (count, disabled, warns) => {
      const { find } = mount(rules(count));
      expect(find<HTMLButtonElement>("add")!.disabled).toBe(disabled);
      expect(find("tooMany")?.textContent ?? null).toBe(
        warns ? "More than 16 rules: none of them is applied. Remove some." : null,
      );
    },
  );
});

describe("ResponseCloseHelpersFields pattern check", () => {
  it.each([
    ["an invalid", { error: "unclosed group", broad: false },
      "This rule is ignored. unclosed group"],
    ["a broad", { error: null, broad: true },
      "Very broad pattern: it also matches ordinary programs, such as shells or interpreters. "
        + "The session could close while they still work."],
    ["a valid narrow", { error: null, broad: false }, null],
  ])("shows the result of %s pattern", async (_name, preview, text) => {
    const { fake, status } = mount([rule("some-pattern")]);
    fake.resolve(PREVIEW, preview);
    await vi.advanceTimersByTimeAsync(HELPER_CHECK_DEBOUNCE_MS - 1);
    expect(fake.callsFor(PREVIEW)).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(fake.callsFor(PREVIEW).map((call) => call.args)).toEqual([{ pattern: "some-pattern" }]);
    expect(status(0)).toBe(text);
  });

  it("does not check a blank pattern", async () => {
    const { fake, status } = mount([rule("  ")]);
    await waitForCheck();
    expect(fake.callsFor(PREVIEW)).toHaveLength(0);
    expect(status(0)).toBeNull();
  });

  it("drops the late answer for an older pattern", async () => {
    const { fake, pattern, status } = mount([rule("old(")]);
    let answerOld: (preview: unknown) => void = () => {};
    fake.onInvoke(PREVIEW, (args) => args.pattern === "old("
      ? new Promise((resolve) => { answerOld = resolve; })
      : { error: null, broad: false });
    await waitForCheck();
    input(pattern(0), "new");
    await waitForCheck();
    expect(fake.callsFor(PREVIEW)).toHaveLength(2);
    answerOld({ error: "unclosed group", broad: false });
    await vi.advanceTimersByTimeAsync(0);
    expect(status(0)).toBeNull();
  });

  it("says when the check itself fails", async () => {
    const { fake, status } = mount([rule("a")]);
    fake.reject(PREVIEW, "offline");
    await waitForCheck();
    expect(status(0)).toBe("Could not check this pattern: offline");
  });
});
