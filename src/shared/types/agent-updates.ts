export interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  upgradeCommand: string;
}

/** Why a command's update sequence ended. `ok` stays for the legacy predicate;
 *  `outcome` is the only truthful classification (a cancelled command has `ok=false`). */
export type AgentUpdateOutcome = "succeeded" | "failed" | "cancelled";

/** What the post-update probe proved about the installed version. */
export type AgentUpdateChange = "changed" | "unchanged" | "unknown";

/** What `agent_update_cancel` did with the request. */
export type AgentUpdateCancelDisposition =
  | "requested"
  | "already_requested"
  | "already_terminal"
  | "not_in_pass";

export interface AgentUpdateResult {
  command: string;
  label: string;
  ok: boolean;
  outcome: AgentUpdateOutcome;
  error?: string | null;
  /** The pre-update probe, `null` when it never ran; the key is always present. */
  installBefore: InstallState | null;
  /** The post-update probe, `null` when it never ran; the key is always present. */
  installAfter: InstallState | null;
  change: AgentUpdateChange;
  /** The post-update probe's own diagnostic; omitted when the probe succeeded. */
  verificationError?: string;
}

/** A result as it may arrive from an older backend: the four newer keys may be absent.
 *  `normalizeAgentUpdateResult` (sidebar/agent-update.ts) turns one of these into the canonical
 *  shape before any store fold or notification classification. */
export type AgentUpdateResultWire = Omit<
  AgentUpdateResult,
  "outcome" | "installBefore" | "installAfter" | "change"
> &
  Partial<Pick<AgentUpdateResult, "outcome" | "installBefore" | "installAfter" | "change">>;

/** The response of `agent_update_cancel` for one command. */
export interface AgentUpdateCancelResponse {
  command: string;
  disposition: AgentUpdateCancelDisposition;
}

/** The response of `agent_updates_cancel_all`, partitioned over the pass. */
export interface AgentUpdateCancelAllResponse {
  requested: AgentUpdateCommandRef[];
  alreadyRequested: AgentUpdateCommandRef[];
  alreadyTerminal: AgentUpdateCommandRef[];
}

/** The full cancellation snapshot carried by `agent_update_cancellation_changed`. */
export interface AgentUpdateCancellationChanged {
  cancelRequested: AgentUpdateCommandRef[];
  cancelAllRequested: boolean;
}

export interface AgentUpdatePrompt {
  command: string;
  label: string;
}

/** A command in the startup update pass (start order); also the payload of `agent_update_prompt_closed`. */
export interface AgentUpdateCommandRef { command: string; label: string; }

export interface PacmanSkip extends AgentUpdateCommandRef { saved: boolean; }

export type InstallStatus = "checking" | "missing" | "installed" | "probeFailed" | "unprobed";

/** Resolved install state of one catalog command; `path`/`detail` absent when the backend has none.
 *  `seq` is the backend cache's commit counter (0 = `checking`); a higher `seq` is always the newer state. */
export interface InstallState {
  status: InstallStatus;
  version?: string | null;
  path?: string | null;
  detail?: string | null;
  seq: number;
}

/** One update-capable catalog entry (catalog order, duplicates kept). Configured/registered/live facts are FE-derived. */
export interface AgentUpdateOverviewRow {
  key: string;
  label: string;
  command: string;
  color: string;
  updateCommands: string[];
  install: InstallState;
}

export interface AgentInstallStateChanged {
  command: string;
  install: InstallState;
}

/** One agent of this boot's startup pass, in pass (catalog) order; also the payload of `agent_update_command_started`.
 *  `installBefore` is the pre-update probe result (absent until that probe ran; `seq` 0, never cached). */
export interface AgentUpdateNode {
  command: string;
  label: string;
  updateCommands: string[];
  installBefore?: InstallState | null;
}

export interface AgentUpdateStatus {
  pacmanSkips?: PacmanSkip[];
  inProgress: boolean;
  /** The currently displayed prompt (sequential phase: at most one);
   * restored from the snapshot by a late-mounting sidebar. */
  prompt: AgentUpdatePrompt | null;
  results: AgentUpdateResult[];
  /** Commands whose update sequence is running, in start order. */
  running: AgentUpdateCommandRef[];
  /** Policy recorded by the winning answer per prompted command this boot; absent on an older backend. */
  answered?: Record<string, boolean>;
  /** The pass nodes in pass order; absent on an older backend. */
  nodes?: AgentUpdateNode[];
  /** Commands whose update sequence finished and whose post-update probe is running, in pass order. */
  verifying: AgentUpdateCommandRef[];
  /** Commands whose cancellation the backend has accepted, in pass order. */
  cancelRequested: AgentUpdateCommandRef[];
  /** A batch cancellation was accepted for this pass. */
  cancelAllRequested: boolean;
}
