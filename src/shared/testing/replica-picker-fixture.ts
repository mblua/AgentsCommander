import type {
  ApplyCodingAgentProfileSelectionRequest,
  ApplyCodingAgentProfileSelectionResult,
  ApplySelectionLockRemovalRequest,
  ApplySelectionLockRemovalResult,
  CodingAgentProfileResolution,
  PreviewCodingAgentProfileSelectionRequest,
  PreviewCodingAgentProfileSelectionResult,
  PreviewSelectionLockRemovalRequest,
  PreviewSelectionLockRemovalResult,
  ReplicaSelectionDefaultResult,
} from "../types";
import type { FakeTransport } from "./fake-transport";

const FINGERPRINT = "fp-selection";

/** Registers success replies for every command the replica picker sends. */
export function resolveReplicaPickerCommands(fake: FakeTransport, replicaPath: string): void {
  fake.resolve("resolve_coding_agent_profile", {
    requestedProfile: "A",
    effectiveProfile: "A",
    fallbackChain: ["A"],
    fallbackApplied: false,
    requestedProfileInput: null,
    instanceProfileOverride: null,
    originDefaultProfile: null,
    agentDefaultProfile: null,
    warnings: [],
  } satisfies CodingAgentProfileResolution);

  fake.onInvoke("preview_coding_agent_profile_selection", (args) => {
    const { scope } = args.request as PreviewCodingAgentProfileSelectionRequest;
    return {
      scope,
      targetCount: 1,
      liveSessionCount: 0,
      targetFingerprint: FINGERPRINT,
      requiresExplicitConfirmation: false,
      targets: [],
      warnings: [],
    } satisfies PreviewCodingAgentProfileSelectionResult;
  });

  fake.onInvoke("apply_coding_agent_profile_selection", (args) => {
    const { scope } = args.request as ApplyCodingAgentProfileSelectionRequest;
    return {
      scope,
      updatedCount: 1,
      restartedCount: 0,
      updatedReplicaPaths: [replicaPath],
      restartedSessionIds: [],
      destroyedButNotRecreatedSessionIds: [],
      targetFingerprint: FINGERPRINT,
      warnings: [],
      errors: [],
    } satisfies ApplyCodingAgentProfileSelectionResult;
  });

  fake.onInvoke("preview_selection_lock_removal", (args) => {
    const { scope } = args.request as PreviewSelectionLockRemovalRequest;
    return {
      scope,
      targetFingerprint: FINGERPRINT,
      candidateCount: 1,
      countsComplete: true,
      protectedCount: 0,
      alreadyUnlockedCount: 1,
      invalidCount: 0,
      targets: [],
      warnings: [],
    } satisfies PreviewSelectionLockRemovalResult;
  });

  fake.onInvoke("apply_selection_lock_removal", (args) => {
    const { scope } = args.request as ApplySelectionLockRemovalRequest;
    return {
      scope,
      targetFingerprint: FINGERPRINT,
      removedCount: 0,
      removedReplicaPaths: [],
      alreadyUnlockedPaths: [replicaPath],
      failedReplicaPaths: [],
      remainingProtectedCount: 0,
      candidateCount: 1,
      countsComplete: true,
      invalidCount: 0,
      errors: [],
      warnings: [],
    } satisfies ApplySelectionLockRemovalResult;
  });

  const selectionDefault: ReplicaSelectionDefaultResult = {
    targetReplicaPath: replicaPath,
    matrixPath: `${replicaPath}-matrix`,
    default: null,
    defaultFingerprint: FINGERPRINT,
    warnings: [],
  };
  fake.resolve("get_replica_selection_default", selectionDefault);
  fake.resolve("set_replica_selection_default", selectionDefault);
}
