export interface SessionRepo {
  label: string;
  sourcePath: string;
  branch: string | null;
  dirty: boolean | null;
}

export type RepoBranchByPath = Record<string, string | null>;

export type RepoDirtyByPath = Record<string, boolean | null>;

/** Whether CI is running on this repo's exact HEAD. `unknown` is the
 *  majority case (no `gh`, feature off, or not yet swept) and is SILENT in the UI. */
export type { CiState } from "../generated/remote-activity";

/** Whether the repo's upstream base has moved ahead of HEAD. */
export type { StalenessState } from "../generated/remote-activity";

/** One `ac_remote_activity_updated` payload, exactly as Phase A emits it:
 *  four vectors of identical length, parallel by index. A misaligned payload is
 *  rejected by the store rather than zipped, because a misaligned zip paints the
 *  WRONG repo, which is worse than painting nothing. */
export type { RemoteActivityUpdate } from "../generated/remote-activity";

export type SessionCommunicationKind = "raiseHand" | "blockedMenu" | "coManaged";

export interface SessionCommunication {
  kind: SessionCommunicationKind;
  visible: boolean;
  updatedAt: string;
  message?: string | null;
}

export type SessionBackendKind = "localProcess" | "containerTransport";

export interface Session {
  id: string;
  name: string;
  shell: string;
  shellArgs: string[];
  backendKind?: SessionBackendKind;
  effectiveShellArgs: string[] | null;
  createdAt: string;
  workingDirectory: string;
  status: SessionStatus;
  waitingForInput: boolean;
  communication?: SessionCommunication | null;
  pendingReview: boolean;
  lastPrompt: string | null;
  agentId: string | null;
  agentLabel: string | null;
  gitRepos: SessionRepo[];
  workgroupTask: string | null;
  isCoordinator: boolean;
  isRootAgent: boolean;
  token: string;
  agentKind: CodingAgentKind | null;
  requestedProfile: string | null;
  effectiveProfile: string | null;
  profileFallbackChain: string[];
  profileFallbackApplied: boolean;
  profileOutdated?: boolean;
  /** Tier that matched the profile reference; absent and null are equal. */
  matchTier?: "hash" | "labelAndLetter" | "commandAndLetter" | null;
  /** Source letter when known and different. Not rendered by the UI. */
  originalProfileLetter?: string | null;
}

export type SessionStatus = "active" | "running" | "idle" | { exited: number };

export type SessionSelectionMode = "none" | "live" | "dormant";

export type SessionSelectionCause =
  | { source: "initialHydration"; userInitiated: false; mode: "none" }
  | { source: "sessionCreated"; userInitiated: boolean; mode: "live" }
  | { source: "userSwitch"; userInitiated: true; mode: "live" }
  | { source: "userSwitch"; userInitiated: true; mode: "dormant" }
  | { source: "manualClose"; userInitiated: true; mode: "live" }
  | { source: "manualClose"; userInitiated: true; mode: "none" }
  | { source: "autoClose"; userInitiated: false; mode: "none" }
  | { source: "restart"; userInitiated: boolean; mode: "live" }
  | { source: "restart"; userInitiated: boolean; mode: "none" }
  | { source: "restore"; userInitiated: false; mode: "live" }
  | { source: "restore"; userInitiated: false; mode: "dormant" }
  | { source: "restore"; userInitiated: false; mode: "none" }
  | { source: "detach"; userInitiated: true; mode: "live" }
  | { source: "detach"; userInitiated: true; mode: "none" }
  | { source: "attach"; userInitiated: true; mode: "live" }
  | { source: "attach"; userInitiated: true; mode: "dormant" }
  | { source: "spawnRollback"; userInitiated: false; mode: "none" }
  | { source: "resourceMonitor"; userInitiated: boolean; mode: "none" }
  | { source: "backgroundCleanup"; userInitiated: false; mode: "none" }
  | { source: "livenessReconcile"; userInitiated: false; mode: "dormant" }
  | { source: "livenessReconcile"; userInitiated: false; mode: "none" };

export type SessionSelectionSource = SessionSelectionCause["source"];

interface SessionSelectionOrder {
  epoch: string;
  revision: number;
}

type SessionSelectionBase = SessionSelectionOrder & SessionSelectionCause;

type SessionSelectionData =
  | {
      mode: "none";
      id: null;
      status: null;
      hasPty: false;
      detached: false;
      displayable: false;
    }
  | {
      mode: "live";
      id: string;
      status: "active";
      hasPty: true;
      detached: false;
      displayable: true;
    }
  | {
      mode: "dormant";
      id: string;
      status: { exited: number };
      hasPty: boolean;
      detached: false;
      displayable: false;
    };

/**
 * The authoritative central selection. The intersection deliberately rejects
 * impossible source/mode/user-intent and mode/liveness combinations at compile
 * time; untrusted transport values enter through decodeSessionSelection.
 */
export type SessionSelection = SessionSelectionBase & SessionSelectionData;

export type CodingAgentKind = "claude" | "codex" | "pi" | "antigravity" | "muse";

export interface SessionContextPayload {
  sessionId: string;
  percent: number | null;
}

/** An agent's weekly (7-day) coding-agent quota reading.
 *  `weeklyUsedPercent` is the USED percentage, 0..100, or null when unavailable.
 *  Mirrors `AgentQuotaPayload` (`pty/agent_quota/mod.rs`) field for field.
 *  The value is shared by every agent whose command matches.
 *  null is the ONLY unknown: never 0, never 100, never an absent key. */
export interface AgentQuotaPayload {
  agentId: string;
  weeklyUsedPercent: number | null;
}

/** The instant of the most recent busy->idle edge on `sessionId` that the
 *  backend judged an agent turn, RFC3339/UTC as it stored it. It is the backend's
 *  proxy for the agent having finished responding, not a proof of it: an armed
 *  session that submitted nothing still produces this event. */
export interface SessionAgentMessagePayload {
  sessionId: string;
  at: string;
}
