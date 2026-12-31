// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import {
  ANTIGRAVITY_INSTRUCTIONS_MAX_BYTES, defaultInstructionsMaxBytes,
} from "../../../shared/profile-utils";
import { InstructionsFields } from "./InstructionsFields";

let dispose: (() => void) | null = null;

afterEach(() => {
  dispose?.();
  dispose = null;
  document.body.replaceChildren();
});

function mount(command: string, maxBytes?: number) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const onMaxBytes = vi.fn();
  dispose = render(() => (
    <InstructionsFields
      command={command} filename={undefined} maxBytes={maxBytes}
      onFilename={() => {}} onMaxBytes={onMaxBytes} testid="row"
    />
  ), host);
  const input = host.querySelector<HTMLInputElement>(
    '[data-ac-testid="row.instructionsMaxBytes"]',
  )!;
  const type = (text: string) => {
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };
  return { input, onMaxBytes, type };
}

/** `instructions_max_bytes` of `ANTIGRAVITY_PROFILE` in `src-tauri/src/session/profile.rs`. */
function backendAntigravityLimit(): number {
  // Variable base: Vite rewrites the literal form under jsdom (SettingsModal.jev.test.tsx).
  const moduleUrl = import.meta.url;
  const source = readFileSync(
    new URL("../../../../src-tauri/src/session/profile.rs", moduleUrl), "utf8",
  );
  const body = /const ANTIGRAVITY_PROFILE: CodingAgentProfile = [^{]*\{([^}]*)\}/.exec(source);
  if (!body) throw new Error("profile.rs: ANTIGRAVITY_PROFILE not found");
  const limit = /instructions_max_bytes: Some\(([\d_]+)\)/.exec(body[1]);
  if (!limit) throw new Error("profile.rs: ANTIGRAVITY_PROFILE has no instructions_max_bytes");
  return Number(limit[1].replaceAll("_", ""));
}

describe("InstructionsFields maximum size", () => {
  it.each([["agy", "24000"], ["claude", "No limit"]])(
    "shows the default of %s as the placeholder",
    (command, placeholder) => {
      const { input } = mount(command);
      expect(input.value).toBe("");
      expect(input.placeholder).toBe(placeholder);
    },
  );

  it.each([["24,000", 24000], ["1.5", 15]])("keeps only the digits of %s", (text, value) => {
    const { input, onMaxBytes, type } = mount("agy");
    type(text);
    expect(onMaxBytes).toHaveBeenCalledExactlyOnceWith(value);
    expect(input.value).toBe(String(value));
  });

  it("clears the value when the field is emptied", () => {
    const { input, onMaxBytes, type } = mount("agy", 30000);
    expect(input.value).toBe("30000");
    type("");
    expect(onMaxBytes).toHaveBeenCalledExactlyOnceWith(undefined);
  });
});

describe("defaultInstructionsMaxBytes", () => {
  it.each(["agy", "/usr/bin/agy --model claude-x", "cmd /c agy", "antigravity"])(
    "is 24000 for %s",
    (command) => expect(defaultInstructionsMaxBytes(command)).toBe(24000),
  );

  it.each(["claude --model agy", "codex", "my-agent", ""])(
    "is null for '%s'",
    (command) => expect(defaultInstructionsMaxBytes(command)).toBeNull(),
  );

  it("equals the backend ANTIGRAVITY_PROFILE limit", () => {
    expect(ANTIGRAVITY_INSTRUCTIONS_MAX_BYTES).toBe(backendAntigravityLimit());
  });
});
