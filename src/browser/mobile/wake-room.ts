import { SessionAPI, SettingsAPI } from "../../shared/ipc";
import type { SettingsWithTempRoom, TempRoomInfo } from "../../shared/temp-rooms";
import type { AcAgentReplica, AcWorkgroup, Session } from "../../shared/types";
import { buildGitRepos } from "../../sidebar/components/replica-launch";
import { replicaSessionName } from "../../sidebar/components/room-session-source";
import {
  effectiveAutoClosedAt,
  effectiveManuallyClosedAt,
} from "../../sidebar/stores/replica-volatile";

export interface MobileWakeTarget {
  isRootAgent?: boolean;
  isTempRoom?: boolean;
  existingSessionId?: string | null;
  room?: AcWorkgroup | null;
  replica?: AcAgentReplica | null;
  tempRoom?: TempRoomInfo | null;
}

const MISSING_REPLICA_AGENT_ERROR =
  "No configured coding agent is assigned to this room. " +
  "Assign one in desktop AgentsCommander first.";

const MISSING_TEMP_ROOM_AGENT_ERROR =
  "No configured coding agent is available for Temporary Rooms. " +
  "Configure one in desktop Settings first.";

const INVALID_WAKE_TARGET_ERROR =
  "Cannot wake this room because its target details are incomplete.";

/** Explicitly wakes a dormant or exited mobile target without mutating desktop focus. */
export async function wakeMobileTarget(target: MobileWakeTarget): Promise<Session> {
  if (target.isRootAgent) {
    return SessionAPI.createRootAgent({ activateAfter: false });
  }

  if (target.existingSessionId) {
    return SessionAPI.restart(target.existingSessionId, {
      skipAutoResume: false,
      activateAfter: false,
    });
  }

  if (target.isTempRoom) {
    const temp = target.tempRoom ?? target.room;
    if (!temp) {
      throw new Error(INVALID_WAKE_TARGET_ERROR);
    }
    const settings: SettingsWithTempRoom = await SettingsAPI.get();
    const saved = settings.tempRoomAgent;
    if (!saved?.agentId || !settings.agents.some((agent) => agent.id === saved.agentId)) {
      throw new Error(MISSING_TEMP_ROOM_AGENT_ERROR);
    }
    return SessionAPI.create({
      cwd: temp.path,
      sessionName: temp.name,
      agentId: saved.agentId,
      requestedProfile: saved.requestedProfile ?? null,
      activateAfter: false,
    });
  }

  if (target.room && target.replica) {
    const settings: SettingsWithTempRoom = await SettingsAPI.get();
    const candidateId =
      target.replica.currentCodingAgentId ?? target.replica.preferredAgentId ?? null;
    const matched = candidateId
      ? settings.agents.find((agent) => agent.id === candidateId)
      : undefined;
    if (!matched) {
      throw new Error(MISSING_REPLICA_AGENT_ERROR);
    }
    const resumeOnLaunch = !!(
      effectiveAutoClosedAt(target.replica) || effectiveManuallyClosedAt(target.replica)
    );
    return SessionAPI.create({
      cwd: target.replica.path,
      sessionName: replicaSessionName(target.room, target.replica),
      agentId: matched.id,
      requestedProfile: target.replica.currentProfile ?? null,
      gitRepos: buildGitRepos(target.replica),
      skipAutoResume: resumeOnLaunch ? false : undefined,
      activateAfter: false,
    });
  }

  throw new Error(INVALID_WAKE_TARGET_ERROR);
}
