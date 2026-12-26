import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

type PresentationModule = "session-status" | "replica-dot";

const IMPORT_RE = /^\s*(?:import|export)\b[^;]*?\bfrom\s*["']([^"']+)["']/gm;
const DYNAMIC_IMPORT_RE = /\bimport\s*\(\s*["']([^"']+)["']/g;
const SELF = "sidebar/watchdog/no-presentation-import.test.ts";
const SOURCES = Object.fromEntries(
  Object.keys(import.meta.glob("../../**/*.{ts,tsx}"))
    .map(key => [key, readFileSync(new URL(key, import.meta.url), "utf8")]),
);

const ALLOWED: Record<PresentationModule, string[]> = {
  "session-status": [
    "shared/session-activity.test.ts",
    "sidebar/components/project-panel/rows/Identity.tsx",
    "sidebar/components/RootAgentBanner.tsx",
    "sidebar/components/SessionItem.tsx",
    "sidebar/components/TemporaryRoomsPanel.tsx",
    "sidebar/components/replica-dot.ts",
    "sidebar/components/session-status.test.ts",
  ],
  "replica-dot": [
    "sidebar/components/project-panel/rows/Replica.tsx",
  ],
};

function rel(globKey: string): string {
  const normalized = globKey.replace(/\\/g, "/");
  if (normalized.startsWith("../../")) return normalized.slice("../../".length);
  if (normalized.startsWith("../")) return `sidebar/${normalized.slice("../".length)}`;
  if (normalized.startsWith("./")) return `sidebar/watchdog/${normalized.slice("./".length)}`;
  return normalized;
}

function presentationModule(specifier: string): PresentationModule | null {
  const normalized = specifier.replace(/\\/g, "/").replace(/\.(ts|tsx|js|jsx|mjs)$/, "");
  if (normalized.endsWith("session-status")) return "session-status";
  if (normalized.endsWith("replica-dot")) return "replica-dot";
  return null;
}

describe("presentation import boundary", () => {
  it("allows session-status and replica-dot only at render/test boundaries", () => {
    const actual: Record<PresentationModule, Set<string>> = {
      "session-status": new Set(),
      "replica-dot": new Set(),
    };

    for (const [file, source] of Object.entries(SOURCES)) {
      const relativeFile = rel(file);
      if (relativeFile === SELF) continue;
      for (const match of source.matchAll(IMPORT_RE)) {
        const module = presentationModule(match[1]);
        if (module) actual[module].add(relativeFile);
      }
      for (const match of source.matchAll(DYNAMIC_IMPORT_RE)) {
        const module = presentationModule(match[1]);
        if (module) actual[module].add(relativeFile);
      }
    }

    expect({
      "session-status": Array.from(actual["session-status"]).sort(),
      "replica-dot": Array.from(actual["replica-dot"]).sort(),
    }).toEqual({
      "session-status": ALLOWED["session-status"].slice().sort(),
      "replica-dot": ALLOWED["replica-dot"].slice().sort(),
    });
  });
});
