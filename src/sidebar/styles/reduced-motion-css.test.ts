import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { declarations, declProps, declValue, scanSheet } from "./css-test-helpers";

// #6295: these movements stop when the system asks for less motion. jsdom never
// applies the sheets, so their bytes are the only place to pin the rules.
const REDUCED = "@media (prefers-reduced-motion: reduce)";

const SHEETS = {
  sidebar: new URL("./sidebar.css", import.meta.url),
  picker: new URL("./agent-picker-modal.css", import.meta.url),
};

/** Start and end of every block for less motion, braces balanced. */
function reducedSpans(css: string): Array<[number, number]> {
  const spans: Array<[number, number]> = [];
  for (let at = css.indexOf(REDUCED); at >= 0; at = css.indexOf(REDUCED, at + 1)) {
    let depth = 0;
    let end = css.indexOf("{", at);
    do {
      if (css[end] === "{") depth++;
      if (css[end] === "}") depth--;
      end++;
    } while (depth > 0 && end < css.length);
    spans.push([at, end]);
  }
  if (spans.length === 0) throw new Error("no block for less motion");
  return spans;
}

/** The rules of `selector` that set an animation, in the order of the sheet. */
function animationRules(sheet: URL, selector: string) {
  const spans = reducedSpans(readFileSync(sheet, "utf8"));
  return scanSheet(sheet)
    .filter((rule) => rule.selectors.includes(selector))
    .filter((rule) => declProps(rule.body).some((prop) => prop.startsWith("animation")))
    .map((rule) => ({
      body: rule.body,
      reduced: spans.some(([start, end]) => rule.index > start && rule.index < end),
    }));
}

describe("less motion in the sidebar and the agent picker (#6295)", () => {
  it.each([
    ["sidebar", ".layout-dropdown", "dropdown-in 150ms ease-out"],
    ["sidebar", ".webserver-dropdown", "dropdown-in 150ms ease-out"],
    ["sidebar", ".webserver-bind-panel", "dropdown-in 150ms ease-out"],
    [
      "sidebar",
      ".workgroup-group-rail-button.reorder-arming::after",
      "workgroup-group-reorder-hold 2s linear forwards",
    ],
    ["picker", ".agent-scope-error-banner", "agent-scope-error-in 180ms ease-out"],
  ] as const)("%s: %s moves, and is still if asked", (sheet, selector, animation) => {
    // The same selector, so the last rule wins: the still one must come second.
    const [moving, still, ...more] = animationRules(SHEETS[sheet], selector);
    expect(more).toEqual([]);
    expect(moving?.reduced).toBe(false);
    expect(declValue(moving!.body, "animation")).toBe(animation);
    expect(still?.reduced).toBe(true);
    expect(declarations(still!.body)).toEqual([["animation", "none"]]);
  });

  it("keeps the line of a held rail button, at its full width", () => {
    const selector = ".workgroup-group-rail-button.reorder-arming::after";
    const line = animationRules(SHEETS.sidebar, selector)[0]!.body;
    expect(declValue(line, "height")).toBe("2px");
    expect(declValue(line, "background")).toBe("var(--sidebar-accent)");
    expect([declValue(line, "left"), declValue(line, "right")]).toEqual(["0", "0"]);
    expect(declProps(line)).not.toContain("transform");
    expect(declProps(line)).not.toContain("opacity");
  });
});
