import { describe, expect, it } from "vitest";
import { declValue, scanSheet, soleRuleBody } from "./css-test-helpers";

// jsdom applies no stylesheet, so this test reads the CSS file itself.
const RULES = scanSheet(new URL("./sidebar.css", import.meta.url));
const badge = (): string => soleRuleBody(RULES, '.toolbar-gear-btn[data-ac-state="alert"]::after');

describe("sound alert badge", () => {
  it("draws the warning sign", () => {
    expect(declValue(badge(), "content")).toBe(String.raw`"\26A0"`);
  });

  it("uses the warning color", () => {
    expect(declValue(badge(), "color")).toBe("var(--sidebar-warning, #e0a83a)");
  });
});
