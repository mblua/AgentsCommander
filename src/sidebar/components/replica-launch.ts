import { SessionAPI, WindowAPI } from "../../shared/ipc";
import type { SessionRepoInput } from "../../shared/ipc";
import { isTauri } from "../../shared/platform";
import type { AcAgentReplica, AcWorkgroup } from "../../shared/types";
import type { AgentPickerScopeContext } from "./AgentPickerModal";
import { repoLabelFromPath } from "./replica-repo-badges";

export function buildGitRepos(replica: AcAgentReplica): SessionRepoInput[] {
  return (replica.repoPaths ?? []).map((p) => {
    return { label: repoLabelFromPath(p), sourcePath: p };
  });
}

export function replicaScopeContext(
  wg: AcWorkgroup,
  replica: AcAgentReplica
): AgentPickerScopeContext {
  return {
    workgroupPath: wg.path,
    workgroupName: wg.name,
    targetReplicaPath: replica.path,
    targetReplicaName: replica.name,
    currentCodingAgentId: replica.currentCodingAgentId ?? null,
    currentProfile: replica.currentProfile ?? null,
    // The persisted protection snapshot, so the picker's lock bar starts
    // from the stored state instead of waiting for its own first preview.
    savedPair: replica.savedPair,
    selectionState: replica.selectionState,
    selectionError: replica.selectionError,
  };
}

/** What a replica needs to start, besides its coding agent. */
export interface ReplicaLaunch {
  path: string;
  sessionName: string;
  gitRepos: SessionRepoInput[];
  resumeOnLaunch?: boolean;
}

/** Creates the session of a replica that has none, and shows its terminal. */
export async function launchReplica(
  pending: ReplicaLaunch,
  agentId: string,
  requestedProfile: string | null
): Promise<void> {
  const newSession = await SessionAPI.create({
    cwd: pending.path,
    sessionName: pending.sessionName,
    agentId,
    requestedProfile,
    gitRepos: pending.gitRepos,
    skipAutoResume: pending.resumeOnLaunch ? false : undefined,
  });
  await showSessionTerminal(newSession.id);
}

export async function showSessionTerminal(sessionId: string): Promise<void> {
  await SessionAPI.switch(sessionId);
  if (!isTauri) return;
  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  const detachedLabel = `terminal-${sessionId.replaceAll("-", "")}`;
  if (!(await WebviewWindow.getByLabel(detachedLabel))) {
    await WindowAPI.focusMain();
  }
}
