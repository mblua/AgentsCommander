import { createSignal } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { AcDiscoveryAPI } from "../../shared/ipc";
import type { AcAgentReplica } from "../../shared/types";
import { normalizeProjectPathForCompare } from "./project-refresh";

/**
 * User overrides of the discovery `unleashed` flag, keyed by the
 * normalized replica path. An override is written only after the backend
 * accepted the toggle, so the menu label never runs ahead of the stored flag.
 * It also owns the open confirmation prompt and its busy state.
 */
export interface UnleashPrompt {
  sessionId: string;
  replicaPath: string;
  replicaName: string;
}

/** A start from a replica without a session. The object itself identifies the attempt. */
export interface UnleashInit {
  projectPath: string;
  roomPath: string;
  replicaPath: string;
  replicaName: string;
  stage: "confirm" | "picker";
}

const [overrides, setOverrides] = createStore<Record<string, boolean | undefined>>({});
const [prompt, setPrompt] = createSignal<UnleashPrompt | null>(null);
const [busy, setBusy] = createSignal(false);
const [init, setInit] = createSignal<UnleashInit | null>(null);
/** Normalized paths whose flag a sessionless start or Leash is changing. */
const changing = new Set<string>();

export const unleashedReplicasStore = {
  isUnleashed(replica: Pick<AcAgentReplica, "path" | "unleashed">): boolean {
    const override = overrides[normalizeProjectPathForCompare(replica.path)];
    return override ?? replica.unleashed === true;
  },

  async set(path: string, unleashed: boolean): Promise<void> {
    await AcDiscoveryAPI.setReplicaUnleashed(path, unleashed);
    setOverrides(normalizeProjectPathForCompare(path), unleashed);
  },

  prompt,
  openPrompt(p: UnleashPrompt): void {
    setPrompt(p);
  },
  closePrompt(): void {
    setPrompt(null);
  },
  busy,
  setBusy(b: boolean): void {
    setBusy(b);
  },

  init,
  openInit(i: UnleashInit): void {
    setInit(i);
  },
  closeInit(): void {
    setInit(null);
  },

  beginChange(path: string): boolean {
    const key = normalizeProjectPathForCompare(path);
    if (changing.has(key)) return false;
    changing.add(key);
    return true;
  },
  endChange(path: string): void {
    changing.delete(normalizeProjectPathForCompare(path));
  },

  resetForTests(): void {
    setOverrides(reconcile({}));
    setPrompt(null);
    setBusy(false);
    setInit(null);
    changing.clear();
  },
};
