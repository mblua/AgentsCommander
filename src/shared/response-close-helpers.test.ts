import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  MAX_HELPER_PATTERN_BYTES,
  MAX_RESPONSE_CLOSE_HELPERS,
  isResponseCloseHelper,
} from "./response-close-helpers";

/** Value of `const <name>: usize = <n>;` in a file under `src-tauri/src/`. */
function rustLimit(file: string, name: string): number {
  // Variable base: Vite rewrites the literal form under jsdom (SettingsModal.jev.test.tsx).
  const moduleUrl = import.meta.url;
  const source = readFileSync(new URL(`../../src-tauri/src/${file}`, moduleUrl), "utf8");
  const found = new RegExp(`const ${name}: usize = ([\\d_]+);`).exec(source);
  if (!found) throw new Error(`${file}: ${name} not found`);
  return Number(found[1].replaceAll("_", ""));
}

describe("response-close helper limits", () => {
  it("match the Rust constants", () => {
    expect(MAX_RESPONSE_CLOSE_HELPERS).toBe(
      rustLimit("config/settings/agent/response_close_helper.rs", "MAX_RESPONSE_CLOSE_HELPERS"),
    );
    expect(MAX_HELPER_PATTERN_BYTES).toBe(
      rustLimit("pty/response_close/helper_pattern.rs", "MAX_HELPER_PATTERN_BYTES"),
    );
  });
});

describe("isResponseCloseHelper", () => {
  it.each([true, false])("accepts a rule with enabled %s", (enabled) => {
    expect(isResponseCloseHelper({ pattern: "mcp-.*", enabled })).toBe(true);
  });

  it.each([
    undefined,
    null,
    7,
    "a",
    [],
    ["a", true],
    {},
    { pattern: "a" },
    { enabled: true },
    { pattern: 7, enabled: true },
    { pattern: "a", enabled: "true" },
    { pattern: "a", enabled: null },
    { pattern: "a", enabled: true, scope: "all" },
  ])("rejects %j", (entry) => {
    expect(isResponseCloseHelper(entry)).toBe(false);
  });
});
