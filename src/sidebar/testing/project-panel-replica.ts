import type { AgentConfig, CodingAgentProfileResolution } from "../../shared/types";

export function q<T extends HTMLElement = HTMLElement>(testId: string): T | null {
  return document.body.querySelector<T>(`[data-ac-testid="${testId}"]`);
}

export function codexAgent(): AgentConfig {
  return {
    id: "codex",
    label: "Codex",
    command: "codex",
    color: "#10b981",
    envs: [],
    isolatedHome: false,
  };
}

export function claudeAgent(): AgentConfig {
  return {
    id: "claude",
    label: "Claude Code",
    command: "claude",
    color: "#d97706",
    envs: [],
    isolatedHome: false,
  };
}

export function resolution(): CodingAgentProfileResolution {
  return {
    requestedProfile: "A",
    effectiveProfile: "A",
    fallbackChain: ["A"],
    fallbackApplied: false,
    requestedProfileInput: null,
    instanceProfileOverride: null,
    originDefaultProfile: null,
    agentDefaultProfile: null,
    warnings: [],
  };
}

/** Replica-menu items now lead with an icon (Restart Session and Coding
 *  Agent joined the folder/broom items), so match on the label with any leading
 *  icon stripped - the same normalization menuButtonLabels uses in
 *  ProjectPanel.context-menu.test.tsx. */
function menuLabel(text: string): string {
  return text.trim().replace(/^[^A-Za-z0-9]+/, "").trim();
}

export function findButtonByText(label: string): HTMLButtonElement {
  const match = Array.from(document.body.querySelectorAll("button")).find(
    (b) => menuLabel(b.textContent ?? "") === menuLabel(label),
  );
  if (!(match instanceof HTMLButtonElement)) throw new Error(`Button not found: ${label}`);
  return match;
}
