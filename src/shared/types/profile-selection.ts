export type ProfileAssignmentScope = "replica" | "kind" | "workgroup";

/** Requested publication policy. Absent keeps the legacy ordinary
 *  semantics. */
export type AssignmentMode = "ordinary" | "assignAndLock";

/** Explicit review decision for a bulk assign-and-lock that found
 *  protected replicas. There is deliberately no default. */
export type ConflictDecision = "unlockedOnly" | "forceReviewed";

/** Strict protection state read by discovery. `invalid` is a diagnostic,
 *  never a permissive default. */
export type SelectionState = "unlocked" | "locked" | "invalid";

/** The complete stored protected pair; both fields are `null` when no
 *  complete pair is stored. */
export interface SavedPair {
  codingAgentId: string | null;
  requestedProfile: string | null;
}

/** The Matrix creation default (`tooling.replicaSelectionDefault`). */
export interface SelectionDefault {
  codingAgentId: string;
  requestedProfile: string;
  selectionLocked: boolean;
}

/** One explicit conflict outcome as offered by a preview; the client
 *  echoes this fingerprint for the decision it reviewed. */
export interface DecisionProjection {
  fingerprint: string;
  eligiblePaths: string[];
  eligibleCount: number;
  skippedLockedCount: number;
  liveSessionCount: number;
}

export interface ProfileAssignmentTarget {
  workgroupName: string;
  workgroupPath: string;
  replicaName: string;
  replicaPath: string;
  identityPath: string;
  originProject: string | null;
  liveSessionIds: string[];
  /** Complete stored pair or `null` when absent/invalid. An absent
   *  property is an older backend: unsupported/unknown, never proven
   *  unlocked. */
  savedPair?: SavedPair | null;
  /** Strict protection state; absent is unknown, never synthesized to
   *  `unlocked`. */
  selectionState?: SelectionState;
  /** Strict-read diagnostic when `selectionState` is invalid. */
  selectionError?: string | null;
}

export interface PreviewCodingAgentProfileSelectionRequest {
  targetReplicaPath: string;
  codingAgentId: string;
  profile: string;
  scope: ProfileAssignmentScope;
  restartSessions: boolean;
  /** Absent keeps the legacy ordinary semantics. */
  assignmentMode?: AssignmentMode;
}

export interface PreviewCodingAgentProfileSelectionResult {
  scope: ProfileAssignmentScope;
  targetCount: number;
  liveSessionCount: number;
  targetFingerprint: string;
  requiresExplicitConfirmation: boolean;
  targets: ProfileAssignmentTarget[];
  warnings: string[];
  /** False when scoped membership could not be established from the
   *  directory walk. Optional for older producers. */
  countsComplete?: boolean;
  candidateCount?: number;
  protectedCount?: number;
  invalidCount?: number;
  /** Valid protected candidates for a bulk assign-and-lock; zero for
   *  every other mode. */
  conflictCount?: number;
  /** Both reviewable outcomes; present only when a bulk
   *  assign-and-lock preview found protected candidates. */
  decisions?: {
    unlockedOnly: DecisionProjection;
    forceReviewed: DecisionProjection;
  } | null;
}

export interface ApplyCodingAgentProfileSelectionRequest {
  targetReplicaPath: string;
  codingAgentId: string;
  profile: string;
  scope: ProfileAssignmentScope;
  restartSessions: boolean;
  confirmedTargetFingerprint?: string | null;
  typedConfirmation?: string | null;
  /** Absent keeps the legacy ordinary semantics. */
  assignmentMode?: AssignmentMode;
  /** Required only for a bulk assign-and-lock that found protected
   *  candidates; rejected in every other mode/scope combination. */
  conflictDecision?: ConflictDecision | null;
}

export interface ProfileAssignmentError {
  code: string;
  message: string;
  sessionIds: string[];
  replicaPaths: string[];
}

/** Removal/default errors carry the same precise diagnostics as
 *  assignment errors. */
export type SelectionError = ProfileAssignmentError;

export interface ApplyCodingAgentProfileSelectionResult {
  scope: ProfileAssignmentScope;
  updatedCount: number;
  restartedCount: number;
  updatedReplicaPaths: string[];
  restartedSessionIds: string[];
  destroyedButNotRecreatedSessionIds: string[];
  targetFingerprint: string;
  warnings: string[];
  errors: ProfileAssignmentError[];
  /** False-to-true lock flips only. Optional for older producers. */
  newlyProtectedPaths?: string[];
  /** Valid protected replicas deliberately skipped by the policy. */
  skippedLockedPaths?: string[];
  /** Candidates whose strict protection state is invalid. */
  invalidPaths?: string[];
  /** Protected replicas left after the operation; `null` when the
   *  refresh cannot establish the total. */
  lockedAfterApplyCount?: number | null;
  /** True only when a reviewed force actually overwrote a protected
   *  target, never merely because a decision was selected. */
  forceApplied?: boolean;
}

// ── Selection-lock removal and Matrix default wire contract ────────────────

export interface PreviewSelectionLockRemovalRequest {
  targetReplicaPath: string;
  scope: ProfileAssignmentScope;
}

/** Why the scope walk could not count a replica or folder. */
export type ScopeFaultCode =
  | "configUnreadable" | "configNotJson" | "configNotObject"
  | "identityMissing" | "identityMismatch" | "locationInvalid"
  | "pathUnreadable" | "folderUnreadable";

export interface ScopeFault {
  code: ScopeFaultCode;
  replicaName: string;
  replicaPath: string;
}

export interface PreviewSelectionLockRemovalResult {
  scope: ProfileAssignmentScope;
  targetFingerprint: string;
  candidateCount: number;
  countsComplete: boolean;
  protectedCount: number;
  alreadyUnlockedCount: number;
  invalidCount: number;
  targets: ProfileAssignmentTarget[];
  warnings: string[];
  scopeFaults?: ScopeFault[];
}

export interface ApplySelectionLockRemovalRequest {
  targetReplicaPath: string;
  scope: ProfileAssignmentScope;
  confirmedTargetFingerprint: string;
}

export interface ApplySelectionLockRemovalResult {
  scope: ProfileAssignmentScope;
  targetFingerprint: string;
  removedCount: number;
  removedReplicaPaths: string[];
  alreadyUnlockedPaths: string[];
  failedReplicaPaths: string[];
  remainingProtectedCount: number | null;
  candidateCount: number;
  countsComplete: boolean;
  invalidCount: number;
  errors: SelectionError[];
  warnings: string[];
}

export interface GetReplicaSelectionDefaultRequest {
  targetReplicaPath: string;
}

export interface SetReplicaSelectionDefaultRequest {
  targetReplicaPath: string;
  codingAgentId: string;
  requestedProfile: string;
  selectionLocked: boolean;
  confirmedDefaultFingerprint: string;
}

export interface ReplicaSelectionDefaultResult {
  targetReplicaPath: string;
  matrixPath: string;
  default: SelectionDefault | null;
  defaultFingerprint: string;
  warnings: string[];
}
