import type { ProfileAssignmentScope, ProfileAssignmentError, SelectionDefault } from "../types";

/** @deprecated v1 compatibility: the legacy per-agent default/instance
 *  scope. Superseded by {@link ProfileAssignmentScope}. */
export type ProfileSelectionScope = "default" | "instance";

export interface CodingAgentProfileSelectionUpdatedPayload {
  scope: ProfileAssignmentScope | ProfileSelectionScope | string;
  agentPath?: string;
  codingAgentId?: string;
  profile?: string | null;
  updatedCount?: number;
  restartedCount?: number;
  targetFingerprint?: string;
  errors?: ProfileAssignmentError[];
  /** Which operation produced this event; absent on legacy payloads. */
  operation?: "assign" | "assignAndLock" | "unlock" | "default";
  affectedPaths?: string[];
  removedCount?: number;
  newlyProtectedCount?: number;
  skippedLockedCount?: number;
  /** The published Matrix default on an `operation: "default"` event. */
  default?: SelectionDefault | null;
}
