/** Shared fixtures for the AgentUpdateOverlay component tests. Test-only. */
import type {
  AgentUpdateCommandRef,
  AgentUpdateNode,
  AgentUpdatePrompt,
  AgentUpdateResult,
  AgentUpdateStatus,
  InstallState,
} from "../../shared/types";
import { agentUpdateStore } from "../agent-update";

export const [store, setAgentUpdateStore] = agentUpdateStore;

// Frozen: a Solid path write (`set("prompt", next)`) merges `next` INTO the object the store
// already holds; the store copies a frozen object, so the shared constant is never mutated.
export const PROMPT: AgentUpdatePrompt = Object.freeze({ command: "claude", label: "Claude" });

export function byTestId<T extends HTMLElement = HTMLElement>(testId: string): T {
  const element = document.querySelector<T>(`[data-ac-testid="${testId}"]`);
  if (!element) throw new Error(`Missing ${testId}`);
  return element;
}

export function query(testId: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-ac-testid="${testId}"]`);
}

export function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

/** One macrotask: every pending microtask (an answer and its snapshot read included) has run. */
export async function settle(): Promise<void> {
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}

export function installed(version: string, seq: number): InstallState {
  return { status: "installed", version, path: `C:\\bin\\${version}.cmd`, seq };
}

export function missing(seq: number): InstallState {
  return { status: "missing", detail: "'x' was not found on PATH", seq };
}

export function node(command: string, label: string, installBefore?: InstallState, updateCommands?: string[]): AgentUpdateNode {
  const base = { command, label, updateCommands: updateCommands ?? [`${command} update`] };
  return installBefore ? { ...base, installBefore } : base;
}

/** The canonical succeeded result: both probe keys present, no version claim. */
export function ok(command: string, label: string): AgentUpdateResult {
  return {
    command,
    label,
    ok: true,
    outcome: "succeeded",
    installBefore: null,
    installAfter: null,
    change: "unknown",
  };
}

export function failed(command: string, label: string, error: string): AgentUpdateResult {
  return { ...ok(command, label), ok: false, outcome: "failed", error };
}

/** `ok=false` and never a failure. */
export function cancelled(command: string, label: string): AgentUpdateResult {
  return { ...ok(command, label), ok: false, outcome: "cancelled" };
}

export function changed(command: string, label: string, before: string, after: string): AgentUpdateResult {
  return {
    ...ok(command, label),
    change: "changed",
    installBefore: installed(before, 0),
    installAfter: installed(after, 1),
  };
}

export function unchanged(command: string, label: string, version: string): AgentUpdateResult {
  return {
    ...ok(command, label),
    change: "unchanged",
    installBefore: installed(version, 0),
    installAfter: installed(version, 1),
  };
}

export function ref(command: string, label: string): AgentUpdateCommandRef {
  return { command, label };
}

export function status(overrides: Partial<AgentUpdateStatus> = {}): AgentUpdateStatus {
  return {
    inProgress: true,
    prompt: null,
    results: [],
    running: [],
    verifying: [],
    cancelRequested: [],
    cancelAllRequested: false,
    ...overrides,
  };
}

export function keydown(key: "Enter" | "Escape"): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  document.dispatchEvent(event);
  return event;
}

export function click(testId: string): void {
  byTestId(testId).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
}

export function nodeItems(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('[data-ac-testid^="agent-update.node."][data-ac-role="listitem"]')
  );
}
