/** Shared fixtures for the agent-update store tests. Test-only. */
import type {
  AgentUpdateCommandRef,
  AgentUpdateNode,
  AgentUpdateResult,
  AgentUpdateResultWire,
  AgentUpdateStatus,
  InstallState,
} from "../shared/types";
import { agentUpdateStore, mergeSnapshot } from "./agent-update";

export const [store, setAgentUpdateStore] = agentUpdateStore;

export function node(command: string, installBefore?: InstallState): AgentUpdateNode {
  const label = command.charAt(0).toUpperCase() + command.slice(1);
  return installBefore
    ? { command, label, updateCommands: [`${command} update`], installBefore }
    : { command, label, updateCommands: [`${command} update`] };
}

export function label(command: string): string {
  return command.charAt(0).toUpperCase() + command.slice(1);
}

export function ref(command: string): AgentUpdateCommandRef {
  return { command, label: label(command) };
}

/** The canonical succeeded result of a current backend. */
export function ok(command: string): AgentUpdateResult {
  return {
    command,
    label: label(command),
    ok: true,
    outcome: "succeeded",
    installBefore: null,
    installAfter: null,
    change: "unknown",
  };
}

export function failed(command: string, error = "exit code 1"): AgentUpdateResult {
  return { ...ok(command), ok: false, outcome: "failed", error };
}

/** `ok=false` and NEVER a failure: this result must emit no `Auto-update failed` toast. */
export function cancelled(command: string): AgentUpdateResult {
  return { ...ok(command), ok: false, outcome: "cancelled" };
}

/** The older wire shape: no `outcome`, no probes, no `change`. */
export function legacyOk(command: string): AgentUpdateResultWire {
  return { command, label: label(command), ok: true };
}

export function legacyFailed(command: string, error = "exit code 1"): AgentUpdateResultWire {
  return { command, label: label(command), ok: false, error };
}

export function installed(version: string, seq: number): InstallState {
  return { status: "installed", version, path: `C:\\bin\\${version}.cmd`, seq };
}

export function status(overrides: Partial<AgentUpdateStatus> = {}): AgentUpdateStatus {
  return {
    inProgress: false,
    prompt: null,
    results: [],
    running: [],
    verifying: [],
    cancelRequested: [],
    cancelAllRequested: false,
    ...overrides,
  };
}

/** Apply a snapshot through the pure merge exactly as the wiring does. */
export function applySnapshot(snapshot: AgentUpdateStatus): void {
  setAgentUpdateStore(mergeSnapshot(store, snapshot));
}

/** One macrotask: every pending microtask (the getStatus chain included) has run. */
export async function settle(): Promise<void> {
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}
