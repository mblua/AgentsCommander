import { type Accessor, createMemo, createSignal, onCleanup } from "solid-js";
import type { AcWorkgroup, AcAgentReplica, UnresolvedLoopTarget } from "../../../../shared/types";
import { SessionAPI, SettingsAPI, WindowAPI, LoopAPI } from "../../../../shared/ipc";
import { isTauri } from "../../../../shared/platform";
import { launchErrorMessage } from "../../../../shared/launch-errors";
import { projectStore } from "../../../stores/project";
import {
  effectiveAutoClosedAt,
  effectiveManuallyClosedAt,
} from "../../../stores/replica-volatile";
import { normalizeProjectPathForCompare } from "../../../stores/project-refresh";
import { sessionsStore } from "../../../stores/sessions";
import { toastStore } from "../../../../shared/stores/toasts";
import type { AgentPickerScopeContext } from "../../AgentPickerModal";
import {
  buildGitRepos, launchReplica, replicaScopeContext, showSessionTerminal, type ReplicaLaunch,
} from "../../replica-launch";
import { registerRoomOpener } from "../../../room-opener";
import { findReplicaSession as replicaSession, replicaSessionName } from "../../room-session";
import {
  deriveScopeContextFromSession, RESTART_TIMEOUT_MS, isSessionLive,
} from "../rows/Identity";

export interface PendingLaunch extends ReplicaLaunch {
  currentAgentId?: string;
  currentRequestedProfile?: string | null;
  scopeContext?: AgentPickerScopeContext;
}

export interface RestartPrompt {
  sessionId: string;
  replicaName: string;
  agentId: string;
  agentLabel: string;
  requestedProfile: string | null;
}

export interface AgentNotice {
  name: string;
  path: string;
}

interface SessionTargets {
  setPendingLaunch: (launch: PendingLaunch) => void;
  setAgentMatrixNotice: (notice: AgentNotice) => void;
  restartPrompt: Accessor<RestartPrompt | null>;
  setRestartPrompt: (prompt: RestartPrompt | null) => void;
}

export function createProjectSessions({
  setPendingLaunch, setAgentMatrixNotice, restartPrompt, setRestartPrompt,
}: SessionTargets) {
  const [editingTeamTarget, setEditingTeamTarget] = createSignal<{
    projectPath: string;
    teamName: string;
  } | null>(null);
  const closeEditTeamModal = () => setEditingTeamTarget(null);
  const [restarting, setRestarting] = createSignal(false);
  const [restartError, setRestartError] = createSignal("");
  const applyRestartPrompt = async () => {
    const prompt = restartPrompt();
    if (!prompt || restarting()) return;
    setRestarting(true);
    setRestartError("");
    let timeoutTimer: number | undefined;
    try {
      await Promise.race([
        SessionAPI.restart(prompt.sessionId, {
          agentId: prompt.agentId,
          requestedProfile: prompt.requestedProfile,
        }),
        new Promise<never>((_, reject) => {
          timeoutTimer = window.setTimeout(
            () => reject(new Error("Command timeout: restart_session")),
            RESTART_TIMEOUT_MS
          );
        }),
      ]);
      setRestartPrompt(null);
    } catch (e) {
      console.error("Failed to restart session:", e);
      setRestartError(launchErrorMessage(e));
    } finally {
      window.clearTimeout(timeoutTimer);
      setRestarting(false);
    }
  };
  const dismissRestartPrompt = () => {
    if (restarting()) return;
    setRestartError("");
    setRestartPrompt(null);
  };

  const [newAgentTarget, setNewAgentTarget] = createSignal<{ projectPath: string } | null>(null);
  const [newTeamTarget, setNewTeamTarget] = createSignal<{ projectPath: string } | null>(null);
  const [newWorkgroupTarget, setNewWorkgroupTarget] = createSignal<{
    projectPath: string;
  } | null>(null);
  const [newLoopTarget, setNewLoopTarget] = createSignal<{
    projectPath: string;
    initial?: { roomPath: string; workgroup: string; coordinatorName: string };
  } | null>(null);
  const [editingLoopTarget, setEditingLoopTarget] = createSignal<{
    projectPath: string;
    loopId: string;
  } | null>(null);
  // Loops whose configured room cannot be resolved, loaded once per
  // mount. In-memory and per-session: dismissing does not persist.
  const [loopTargetAlerts, setLoopTargetAlerts] = createSignal<UnresolvedLoopTarget[]>([]);
  const [loopTargetOpenErrors, setLoopTargetOpenErrors] = createSignal<Record<string, string>>(
    {}
  );
  const [loopTargetBusyLoopId, setLoopTargetBusyLoopId] = createSignal<string | null>(null);
  const [replicaCodingAgentTarget, setReplicaCodingAgentTarget] = createSignal<{
    sessionId: string;
    sessionName: string;
  } | null>(null);
  const [inactiveCodingAgentTarget, setInactiveCodingAgentTarget] = createSignal<{
    projectPath: string;
    wgPath: string;
    replicaPath: string;
  } | null>(null);

  const findProjectByPath = (projectPath: string | null | undefined) => {
    if (!projectPath) return undefined;
    const normalized = normalizeProjectPathForCompare(projectPath);
    return projectStore.projects.find(
      (p) => normalizeProjectPathForCompare(p.path) === normalized
    );
  };

  const refreshLoopTargetAlerts = async () => {
    try {
      setLoopTargetAlerts(await LoopAPI.listUnresolvedTargets());
    } catch (error) {
      console.warn("[ProjectPanel] failed to check Loop targets:", error);
      setLoopTargetAlerts([]);
      setLoopTargetOpenErrors({});
    }
  };

  const alertLoopIsLoaded = (alert: UnresolvedLoopTarget) =>
    findProjectByPath(alert.projectPath)?.loops.some((l) => l.id === alert.loopId) === true;
  const setAlertOpenError = (loopId: string, message: string) =>
    setLoopTargetOpenErrors((prev) => ({ ...prev, [loopId]: message }));

  /** Bumped whenever the notice is dismissed, so an open attempt that is still
   *  in flight cannot write its failure into the cleared error map: a later
   *  refresh would surface that write as a stale error row. */
  let loopTargetNoticeGeneration = 0;
  const dismissLoopTargetNotice = () => {
    loopTargetNoticeGeneration += 1;
    setLoopTargetAlerts([]);
    setLoopTargetOpenErrors({});
  };

  const openLoopConfigFromAlert = async (alert: UnresolvedLoopTarget) => {
    const generation = loopTargetNoticeGeneration;
    const setOpenErrorIfNotDismissed = (message: string) => {
      if (loopTargetNoticeGeneration !== generation) return;
      setAlertOpenError(alert.loopId, message);
    };
    setAlertOpenError(alert.loopId, "");
    setLoopTargetBusyLoopId(alert.loopId);
    try {
      if (!alertLoopIsLoaded(alert)) await projectStore.reloadProject(alert.projectPath);
      if (!alertLoopIsLoaded(alert)) {
        console.warn(
          "[ProjectPanel] Loop",
          alert.loopId,
          "is not loaded for project",
          alert.projectPath,
          "; keeping the Loop target notice open"
        );
        setOpenErrorIfNotDismissed(
          "This Loop's project is not open in the sidebar, so its " +
            "configuration cannot be opened from here. Open the project, then try again."
        );
        return;
      }
      setEditingLoopTarget({ projectPath: alert.projectPath, loopId: alert.loopId });
      setLoopTargetAlerts([]);
      setLoopTargetOpenErrors({});
    } catch (error) {
      console.warn(
        "[ProjectPanel] failed to open the Loop configuration from the notice:",
        error
      );
      setOpenErrorIfNotDismissed(
        "Could not open this Loop's configuration. See the log for details."
      );
    } finally {
      setLoopTargetBusyLoopId(null);
    }
  };

  /** Disable the Loop from the notice (config is synced: every machine). */
  const disableLoopFromAlert = async (alert: UnresolvedLoopTarget) => {
    const generation = loopTargetNoticeGeneration;
    setAlertOpenError(alert.loopId, "");
    setLoopTargetBusyLoopId(alert.loopId);
    try {
      await LoopAPI.setEnabled(alert.projectPath, alert.loopId, false);
      if (loopTargetNoticeGeneration !== generation) return;
      setLoopTargetAlerts((prev) =>
        prev.filter((a) => !(a.loopId === alert.loopId && a.projectPath === alert.projectPath))
      );
    } catch (error) {
      console.warn("[ProjectPanel] failed to disable the Loop from the notice:", error);
      if (loopTargetNoticeGeneration !== generation) return;
      setAlertOpenError(alert.loopId, `Could not disable this Loop: ${String(error)}`);
    } finally {
      setLoopTargetBusyLoopId(null);
    }
  };

  const inactiveCodingAgentResolved = createMemo(() => {
    const target = inactiveCodingAgentTarget();
    if (!target) return null;
    const proj = findProjectByPath(target.projectPath);
    const wg = proj?.workgroups.find((w) => w.path === target.wgPath);
    const replica = wg?.agents.find((r) => r.path === target.replicaPath);
    return proj && wg && replica ? { proj, wg, replica } : null;
  });

  /** The discovery replica behind the LIVE-session picker, resolved by the
   *  session's working directory, so its lock bar reads the same persisted
   *  snapshot as the gray rows. Not found means unknown, never assumed. */
  const livePickerReplica = createMemo(() => {
    const target = replicaCodingAgentTarget();
    if (!target) return null;
    const replicaPath = sessionsStore.sessions.find(
      (s) => s.id === target.sessionId
    )?.workingDirectory;
    if (!replicaPath) return null;
    const normalized = normalizeProjectPathForCompare(replicaPath);
    for (const proj of projectStore.projects) {
      for (const wg of proj.workgroups) {
        const replica = wg.agents.find(
          (r) => normalizeProjectPathForCompare(r.path) === normalized
        );
        if (replica) return replica;
      }
    }
    return null;
  });
  const livePickerScopeContext = createMemo<AgentPickerScopeContext | undefined>(() => {
    const target = replicaCodingAgentTarget();
    if (!target) return undefined;
    const session = sessionsStore.sessions.find((s) => s.id === target.sessionId);
    const base = deriveScopeContextFromSession(session, target.sessionName);
    if (!base) return undefined;
    const replica = livePickerReplica();
    return replica
      ? {
          ...base,
          savedPair: replica.savedPair,
          selectionState: replica.selectionState,
          selectionError: replica.selectionError,
        }
      : base;
  });

  const editingLoopResolved = createMemo(() => {
    const target = editingLoopTarget();
    if (!target) return null;
    const proj = findProjectByPath(target.projectPath);
    const loop = proj?.loops.find((l) => l.id === target.loopId);
    return proj && loop ? { proj, loop } : null;
  });

  const restartReplicaSessionCore = async (
    sessionId: string,
    agentId?: string,
    requestedProfile?: string | null
  ) => {
    let timeoutTimer: number | undefined;
    try {
      await Promise.race([
        SessionAPI.restart(sessionId, agentId ? { agentId, requestedProfile } : undefined),
        new Promise<never>((_, reject) => {
          timeoutTimer = window.setTimeout(
            () => reject(new Error("Command timeout: restart_session")),
            RESTART_TIMEOUT_MS
          );
        }),
      ]);
    } catch (e) {
      console.error("Failed to restart session:", e); // keep for logs
      toastStore.error(launchErrorMessage(e));
    } finally {
      window.clearTimeout(timeoutTimer);
    }
  };

  const pendingLaunchOf = (replica: AcAgentReplica, wg: AcWorkgroup): PendingLaunch => ({
    path: replica.path,
    sessionName: replicaSessionName(wg, replica),
    gitRepos: buildGitRepos(replica),
    currentAgentId: replica.currentCodingAgentId ?? replica.preferredAgentId,
    currentRequestedProfile: replica.currentProfile ?? null,
    scopeContext: replicaScopeContext(wg, replica),
    resumeOnLaunch: !!(effectiveAutoClosedAt(replica) || effectiveManuallyClosedAt(replica)),
  });

  /** Returns the id of the session it woke; undefined when it woke none. */
  const handleReplicaClick = async (
    replica: AcAgentReplica,
    wg: AcWorkgroup
  ): Promise<string | undefined> => {
    const existing = replicaSession(wg, replica);
    if (existing) {
      if (!isSessionLive(existing)) {
        try {
          const woken = await SessionAPI.restart(existing.id, { skipAutoResume: false });
          if (isTauri) {
            await WindowAPI.focusMain();
          }
          return woken.id;
        } catch (e) {
          console.error("Failed to wake session:", e);
          toastStore.error(launchErrorMessage(e));
        }
        return undefined;
      }
      await showSessionTerminal(existing.id);
      return undefined;
    }

    setPendingLaunch(pendingLaunchOf(replica, wg));
    return undefined;
  };

  /** A deleted coding agent stays in the replica until the project is discovered again. */
  const isConfigured = async (agentId: string) =>
    (await SettingsAPI.get()).agents.some((agent) => agent.id === agentId);

  /** The row's click, except that a saved coding agent skips the picker. */
  const openOrchestrator = async (wg: AcWorkgroup) => {
    const replica = wg.agents.find((agent) => agent.isCoordinator);
    if (!replica) throw new Error(`${wg.name} has no orchestrator.`);
    const pending = pendingLaunchOf(replica, wg);
    const agentId = pending.currentAgentId;
    if (!replicaSession(wg, replica) && agentId && (await isConfigured(agentId))) {
      // Another client can open the room while the settings are read.
      if (!replicaSession(wg, replica)) {
        await launchReplica(pending, agentId, pending.currentRequestedProfile ?? null);
        return;
      }
    }
    const wokenId = await handleReplicaClick(replica, wg);
    if (wokenId) await showSessionTerminal(wokenId);
  };
  onCleanup(registerRoomOpener("project", openOrchestrator));

  /** An Agent Matrix row is not launchable: a left click only explains it. */
  const handleAgentClick = (agent: { name: string; path: string }) => {
    setAgentMatrixNotice({ name: agent.name, path: agent.path });
  };

  return {
    refreshLoopTargetAlerts,
    projectActions: {
      setNewAgentTarget, setNewTeamTarget, setNewWorkgroupTarget, setNewLoopTarget,
      setEditingLoopTarget, setEditingTeamTarget, setReplicaCodingAgentTarget,
      setInactiveCodingAgentTarget, restartReplicaSessionCore, handleReplicaClick,
      handleAgentClick,
    },
    dialogActions: {
      editingTeamTarget, closeEditTeamModal, restarting, restartError, setRestartError,
      applyRestartPrompt, dismissRestartPrompt, newAgentTarget, setNewAgentTarget,
      newTeamTarget, setNewTeamTarget, newWorkgroupTarget, setNewWorkgroupTarget,
      newLoopTarget, setNewLoopTarget, loopTargetAlerts, loopTargetOpenErrors,
      loopTargetBusyLoopId, openLoopConfigFromAlert, disableLoopFromAlert,
      dismissLoopTargetNotice, editingLoopResolved, setEditingLoopTarget,
      refreshLoopTargetAlerts, replicaCodingAgentTarget, setReplicaCodingAgentTarget,
      livePickerScopeContext, restartReplicaSessionCore, inactiveCodingAgentResolved,
      setInactiveCodingAgentTarget, findProjectByPath,
    },
  };
}

export type ProjectActions = ReturnType<typeof createProjectSessions>["projectActions"];
export type DialogActions = ReturnType<typeof createProjectSessions>["dialogActions"];
