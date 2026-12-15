import {
  Component,
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onMount,
  onCleanup,
} from "solid-js";
import { Portal } from "solid-js/web";
import type {
  AcWorkgroup,
  AcAgentReplica,
  AcTeam,
  AcLoopSummary,
  Session,
  BlockerReport,
  UnresolvedLoopTarget,
} from "../../shared/types";
import {
  ProjectAPI,
  SessionAPI,
  WindowAPI,
  EntityAPI,
  LoopAPI,
  onDiscoveryBranchUpdated,
  onCoordinatorClockUpdated,
  onCoordinatorAutoCloseChanged,
  onCoordinatorManualCloseChanged,
  onRemoteActivityUpdated,
} from "../../shared/ipc";
import type { SessionRepoInput } from "../../shared/ipc";
import {
  pendingCoordinatorClose,
  setPendingCoordinatorClose,
  confirmPendingCoordinatorClose,
  registerCoordinatorCloseModalHost,
} from "../stores/coordinator-close";
import { isTauri } from "../../shared/platform";
import { stripFrontmatter } from "../../shared/markdown";
import { launchErrorMessage } from "../../shared/launch-errors";
import { projectStore } from "../stores/project";
import { joinSearchText, sidebarFilter } from "../stores/sidebar-filter";
import {
  effectiveAutoClosedAt,
  effectiveManuallyClosedAt,
  replicaVolatileStore,
} from "../stores/replica-volatile";
import { remoteActivityStore } from "../stores/remote-activity";
import { normalizeProjectPathForCompare } from "../stores/project-refresh";
import { projectCollapseStore, projectPanelCollapseKey } from "../stores/project-collapse";
export {
  PROJECT_PANEL_COLLAPSE_KEY_SEP,
  projectPanelCollapseKey,
  type ProjectPanelCollapseSection,
} from "../stores/project-collapse";
import { sessionsStore } from "../stores/sessions";
import { settingsStore } from "../../shared/stores/settings";
import { toastStore } from "../../shared/stores/toasts";
import {
  isWgReplicaPath,
  sessionProfileBadge,
  shouldOfferRestartAfterAssign,
} from "../../shared/profile-utils";
import type { SessionContextExtraAction } from "./SessionItem";
import NewEntityAgentModal from "./NewEntityAgentModal";
import NewTeamModal from "./NewTeamModal";
import NewWorkgroupModal from "./NewWorkgroupModal";
import NewLoopModal from "./NewLoopModal";
import EditLoopModal from "./EditLoopModal";
import LoopTargetMissingModal from "./LoopTargetMissingModal";
import AgentPickerModal, { type AgentPickerScopeContext } from "./AgentPickerModal";
import RestartPromptModal from "./RestartPromptModal";
import AgentMatrixNoticeModal from "./AgentMatrixNoticeModal";
import { UnleashPromptHost } from "./ReplicaSessionActions";
import { UnleashInitHost } from "./UnleashInit";
import { buildGitRepos, replicaScopeContext, showSessionTerminal } from "./replica-launch";
import EditTeamModal from "./EditTeamModal";
import { automationIdPart, formatReplicaRepoBadgeLabel } from "./replica-repo-badges";
import {
  configuredReplicaRepoBadgesLive,
  findReplicaSession as replicaSession,
  replicaSessionName,
} from "./room-session";
import {
  compileWorkgroupGroups,
  groupMatchesWorkgroup,
  isUngroupedWorkgroup,
  nonStopMatchesWorkgroup,
  workgroupGroupsStore,
} from "../stores/workgroup-groups";
import {
  agentDisplayName,
  teamMemberDisplayLabel,
  sessionEffectiveStatusSearchText,
  deriveScopeContextFromSession,
  RESTART_TIMEOUT_MS,
  replicaRepoMenuEntries,
  isSessionLive,
  TrashIcon,
  coordinatorItemKey,
  getActiveReplicasForWg,
  runningCoordinatorPeers,
} from "./project-panel/rows/Identity";
export { isTaskClean, RESTART_TIMEOUT_MS } from "./project-panel/rows/Identity";
import { createReplicaRenderer } from "./project-panel/rows/Replica";
import { renderRoomRows } from "./project-panel/rows/Room";
import { renderLoopsRows } from "./project-panel/rows/Loops";
import { renderAgentsRows } from "./project-panel/rows/Agents";
import { renderTeamsRows, renderTeamMenu } from "./project-panel/rows/Teams";
import { createMenuPosition } from "./project-panel/menus/MenuPosition";
import { createRepositoryMenu } from "./project-panel/menus/RepositoryMenu";
import { createReplicaActions } from "./project-panel/menus/ReplicaActions";
import { createTaskTitle } from "./project-panel/header/TaskTitle";
import { createGroupMenu } from "./project-panel/menus/GroupMenu";
import { renderProjectHeader } from "./project-panel/header/ProjectHeader";
import { renderRoomDialogs } from "./project-panel/dialogs/RoomDialogs";
import { renderReplicaMenu } from "./project-panel/menus/ReplicaMenu";
import { renderTeamDialogs } from "./project-panel/dialogs/TeamDialogs";

interface PendingLaunch {
  path: string;
  sessionName: string;
  gitRepos: SessionRepoInput[];
  currentAgentId?: string;
  currentRequestedProfile?: string | null;
  scopeContext?: AgentPickerScopeContext;
  resumeOnLaunch?: boolean;
}

const ProjectPanel: Component = () => {
  let unlistenBranch: (() => void) | null = null;
  let unlistenClock: (() => void) | null = null;
  let unlistenAutoClose: (() => void) | null = null;
  let unlistenManualClose: (() => void) | null = null;
  let unlistenRemoteActivity: (() => void) | null = null;
  onCleanup(registerCoordinatorCloseModalHost());
  onMount(async () => {
    unlistenBranch = await onDiscoveryBranchUpdated((data) => {
      replicaVolatileStore.applyDiscoveryBranchUpdate(
        data.replicaPath,
        data.branch,
        data.repoPaths,
        data.repoBranches,
        data.repoDirty
      );
    });
    unlistenClock = await onCoordinatorClockUpdated((data) => {
      replicaVolatileStore.setLastUserMessageAt(data.replicaPath, data.lastUserMessageAt);
    });
    unlistenAutoClose = await onCoordinatorAutoCloseChanged((data) => {
      replicaVolatileStore.setAutoClosedAt(data.replicaPath, data.autoClosedAt);
    });
    unlistenManualClose = await onCoordinatorManualCloseChanged((data) => {
      replicaVolatileStore.setManuallyClosedAt(data.replicaPath, data.manuallyClosedAt);
    });
    // The fifth listener, same shape as the four above. A registration
    // failure is caught ONCE per mount (a remount is new information) and leaves
    // the handle null, so the chip degrades to today's UI instead of failing the
    // mount. Section 7's last row is that degradation.
    try {
      unlistenRemoteActivity = await onRemoteActivityUpdated((data) => {
        remoteActivityStore.applyRemoteActivityUpdate(data);
      });
    } catch (error) {
      console.warn("[ProjectPanel] failed to register the remote-activity listener:", error);
    }
    void refreshLoopTargetAlerts();
  });
  onCleanup(() => {
    unlistenBranch?.();
    unlistenClock?.();
    unlistenAutoClose?.();
    unlistenManualClose?.();
    unlistenRemoteActivity?.();
  });

  const [pendingLaunch, setPendingLaunch] = createSignal<PendingLaunch | null>(null);
  const [agentMatrixNotice, setAgentMatrixNotice] = createSignal<{ name: string; path: string } | null>(null);
  const [collapsedByKey, setCollapsedByKey] = createSignal<Record<string, boolean>>({});
  const isPanelCollapsed = (key: string, defaultCollapsed = false) =>
    collapsedByKey()[key] ?? defaultCollapsed;
  const togglePanelCollapsed = (key: string, defaultCollapsed = false) => {
    setCollapsedByKey((prev) => ({
      ...prev,
      [key]: !(prev[key] ?? defaultCollapsed),
    }));
  };

  const isProjectPanelCollapsed = (projectPath: string) =>
    projectCollapseStore.isProjectCollapsed(projectPath);
  const toggleProjectPanelCollapsed = (projectPath: string) =>
    projectCollapseStore.toggleProjectCollapsed(projectPath);

  const [restartPrompt, setRestartPrompt] = createSignal<{
    sessionId: string;
    replicaName: string;
    agentId: string;
    agentLabel: string;
    requestedProfile: string | null;
  } | null>(null);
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
            RESTART_TIMEOUT_MS,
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
  const [newWorkgroupTarget, setNewWorkgroupTarget] = createSignal<{ projectPath: string } | null>(null);
  const [newLoopTarget, setNewLoopTarget] = createSignal<{
    projectPath: string;
    initial?: { roomPath: string; workgroup: string; coordinatorName: string };
  } | null>(null);
  const [editingLoopTarget, setEditingLoopTarget] = createSignal<{ projectPath: string; loopId: string } | null>(null);
  // Loops whose configured room cannot be resolved, loaded once per
  // mount. In-memory and per-session: dismissing does not persist.
  const [loopTargetAlerts, setLoopTargetAlerts] = createSignal<UnresolvedLoopTarget[]>([]);
  const [loopTargetOpenErrors, setLoopTargetOpenErrors] = createSignal<Record<string, string>>({});
  const [loopTargetBusyLoopId, setLoopTargetBusyLoopId] = createSignal<string | null>(null);
  const [replicaCodingAgentTarget, setReplicaCodingAgentTarget] = createSignal<{ sessionId: string; sessionName: string } | null>(null);
  const [inactiveCodingAgentTarget, setInactiveCodingAgentTarget] = createSignal<{ projectPath: string; wgPath: string; replicaPath: string } | null>(null);

  const findProjectByPath = (projectPath: string | null | undefined) => {
    if (!projectPath) return undefined;
    const normalized = normalizeProjectPathForCompare(projectPath);
    return projectStore.projects.find(
      (p) => normalizeProjectPathForCompare(p.path) === normalized,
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
          "This Loop's project is not open in the sidebar, so its configuration cannot be opened from here. Open the project, then try again."
        );
        return;
      }
      setEditingLoopTarget({ projectPath: alert.projectPath, loopId: alert.loopId });
      setLoopTargetAlerts([]);
      setLoopTargetOpenErrors({});
    } catch (error) {
      console.warn("[ProjectPanel] failed to open the Loop configuration from the notice:", error);
      setOpenErrorIfNotDismissed("Could not open this Loop's configuration. See the log for details.");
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
      (s) => s.id === target.sessionId,
    )?.workingDirectory;
    if (!replicaPath) return null;
    const normalized = normalizeProjectPathForCompare(replicaPath);
    for (const proj of projectStore.projects) {
      for (const wg of proj.workgroups) {
        const replica = wg.agents.find(
          (r) => normalizeProjectPathForCompare(r.path) === normalized,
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
    requestedProfile?: string | null,
  ) => {
    let timeoutTimer: number | undefined;
    try {
      await Promise.race([
        SessionAPI.restart(
          sessionId,
          agentId ? { agentId, requestedProfile } : undefined,
        ),
        new Promise<never>((_, reject) => {
          timeoutTimer = window.setTimeout(
            () => reject(new Error("Command timeout: restart_session")),
            RESTART_TIMEOUT_MS,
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

  const handleReplicaClick = async (replica: AcAgentReplica, wg: AcWorkgroup) => {
    const existing = replicaSession(wg, replica);
    if (existing) {
      if (!isSessionLive(existing)) {
        try {
          await SessionAPI.restart(existing.id, { skipAutoResume: false });
          if (isTauri) {
            await WindowAPI.focusMain();
          }
        } catch (e) {
          console.error("Failed to wake session:", e);
          toastStore.error(launchErrorMessage(e));
        }
        return;
      }
      await showSessionTerminal(existing.id);
      return;
    }

    const gitRepos = buildGitRepos(replica);
    const resumeOnLaunch = !!(
      effectiveAutoClosedAt(replica) || effectiveManuallyClosedAt(replica)
    );
    setPendingLaunch({
      path: replica.path,
      sessionName: replicaSessionName(wg, replica),
      gitRepos,
      currentAgentId: replica.currentCodingAgentId ?? replica.preferredAgentId,
      currentRequestedProfile: replica.currentProfile ?? null,
      scopeContext: replicaScopeContext(wg, replica),
      resumeOnLaunch,
    });
  };

  /** An Agent Matrix row is not launchable: a left click only explains it. */
  const handleAgentClick = (agent: { name: string; path: string }) => {
    setAgentMatrixNotice({ name: agent.name, path: agent.path });
  };

  const projectLoadState = () => {
    if (projectStore.isLoading) return "loading";
    return projectStore.lastLoadError ? "error" : "empty";
  };

  return (
    <>
    {/* Empty-tree status: visible to the user (deferred Round-1 G11 chip) and
        to UI-automation. `data-ac-state` + `data-ac-detail` make a swallowed
        boot/load failure observable without devtools — loading (stuck) vs
        error (with message) vs empty (did initFromSettings run? how many paths?). */}
    <Show when={projectStore.projects.length === 0}>
      <div
        class="project-load-status"
        data-ac-testid="project.loadStatus"
        data-ac-role="status"
        data-ac-state={projectLoadState()}
        data-ac-detail={
          `init:${projectStore.initState.attempted ? projectStore.initState.pathCount : "no"}` +
          ` err:${projectStore.lastLoadError ?? "none"}`
        }
      >
        <Show
          when={projectStore.isLoading}
          fallback={
            <Show
              when={projectStore.lastLoadError}
              fallback={<span class="ac-empty-hint">No projects loaded</span>}
            >
              <span class="ac-empty-hint">
                Failed to load project: {projectStore.lastLoadError}
              </span>
            </Show>
          }
        >
          <span class="ac-empty-hint">Loading projects…</span>
        </Show>
      </div>
    </Show>
    <For each={projectStore.projects}>
      {(proj) => {
        const [fileDifference, setFileDifference] = createSignal<number | null>(null);
        const projectPath = proj.path;
        let fileDifferenceBusy = false;
        let fileDifferenceDisposed = false;
        let fileDifferenceTimer: ReturnType<typeof setTimeout> | undefined;
        const readFileDifference = async () => {
          if (fileDifferenceBusy || fileDifferenceDisposed) return;
          fileDifferenceBusy = true;
          try {
            const result = await ProjectAPI.fileDifference(projectPath);
            const count = result?.count;
            if (!fileDifferenceDisposed) {
              setFileDifference(typeof count === "number" && Number.isSafeInteger(count) && count >= 0 ? count : null);
            }
          } catch {
            if (!fileDifferenceDisposed) setFileDifference(null);
          } finally {
            fileDifferenceBusy = false;
            if (!fileDifferenceDisposed) fileDifferenceTimer = setTimeout(readFileDifference, 15000);
          }
        };
        onCleanup(() => {
          fileDifferenceDisposed = true;
          clearTimeout(fileDifferenceTimer);
        });
        void readFileDifference();
        const fileDifferenceLabel = () => fileDifference() === null
          ? "File difference from origin/main unavailable"
          : String(fileDifference()) + " files differ from origin/main, including untracked files";

        const [showCtxMenu, setShowCtxMenu] = createSignal(false);
        const [ctxMenuPos, setCtxMenuPos] = createSignal({ x: 0, y: 0 });
        const [teamCtxMenu, setTeamCtxMenu] = createSignal<{ team: AcTeam; x: number; y: number } | null>(null);
        const [deletingTeam, setDeletingTeam] = createSignal<AcTeam | null>(null);
        const [deleteError, setDeleteError] = createSignal("");
        const [deleteInProgress, setDeleteInProgress] = createSignal(false);
        const [wgCtxMenu, setWgCtxMenu] = createSignal<{ wg: AcWorkgroup; x: number; y: number } | null>(null);
        const [deletingWg, setDeletingWg] = createSignal<AcWorkgroup | null>(null);
        const [wgDeleteError, setWgDeleteError] = createSignal("");
        const [wgDeleteInProgress, setWgDeleteInProgress] = createSignal(false);
        const [wgDirtyRepos, setWgDirtyRepos] = createSignal(false);
        const [wgConfirmText, setWgConfirmText] = createSignal("");
        const [wgBlockers, setWgBlockers] = createSignal<BlockerReport | null>(null);
        const [wgRetryInProgress, setWgRetryInProgress] = createSignal(false);
        const [wgLastForceUsed, setWgLastForceUsed] = createSignal(false);
        let retryGen = 0;
        const nextRetryGen = () => ++retryGen;
        const [groupCreateWgPath, setGroupCreateWgPath] = createSignal<string | null>(null);
        const [groupCreateName, setGroupCreateName] = createSignal("");
        const [groupMenuError, setGroupMenuError] = createSignal("");

        const [agentCtxMenu, setAgentCtxMenu] = createSignal<{ agent: { name: string; path: string; preferredAgentId?: string }; x: number; y: number } | null>(null);
        const [agentsHeaderCtxMenu, setAgentsHeaderCtxMenu] = createSignal<{ x: number; y: number } | null>(null);
        const [workgroupsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu] = createSignal<{ x: number; y: number } | null>(null);
        const [loopCtxMenu, setLoopCtxMenu] = createSignal<{ loop: AcLoopSummary; x: number; y: number } | null>(null);
        const [loopsHeaderCtxMenu, setLoopsHeaderCtxMenu] = createSignal<{ x: number; y: number } | null>(null);
        const [loopActionInProgress, setLoopActionInProgress] = createSignal<string | null>(null);
        const [deletingLoop, setDeletingLoop] = createSignal<AcLoopSummary | null>(null);
        const [loopDeleteError, setLoopDeleteError] = createSignal("");
        const currentLoopDeleteInProgress = () => {
          const loop = deletingLoop();
          return !!loop && loopActionInProgress() === `${loop.id}:delete`;
        };
        const [teamsHeaderCtxMenu, setTeamsHeaderCtxMenu] = createSignal<{ x: number; y: number } | null>(null);
        const [deletingAgent, setDeletingAgent] = createSignal<{ name: string; path: string } | null>(null);
        const [agentDeleteError, setAgentDeleteError] = createSignal("");
        const [agentDeleteInProgress, setAgentDeleteInProgress] = createSignal(false);
        const closeAgentDeleteModal = () => {
          setAgentDeleteError("");
          setAgentDeleteInProgress(false);
          setDeletingAgent(null);
        };
        const agentDeleteAction = (agent: { name: string; path: string }): SessionContextExtraAction => ({
          label: "Delete",
          class: "context-option-danger",
          icon: <TrashIcon />,
          testId: `agent.action.delete.${automationIdPart(agent.path)}`,
          onSelect: () => setDeletingAgent({ name: agent.name, path: agent.path }),
        });
        const closeWgDeleteModal = () => {
          setWgDeleteError("");
          setWgDirtyRepos(false);
          setWgConfirmText("");
          setWgDeleteInProgress(false);
          setWgBlockers(null);
          setWgRetryInProgress(false);
          setWgLastForceUsed(false);
          retryGen++;
          setDeletingWg(null);
        };
        const closeTeamDeleteModal = () => {
          setDeleteError("");
          setDeleteInProgress(false);
          setDeletingTeam(null);
        };
        const closeLoopDeleteModal = () => {
          if (currentLoopDeleteInProgress()) return;
          setLoopDeleteError("");
          setDeletingLoop(null);
        };
        createEffect(() => {
          if (!deletingAgent() && !deletingWg() && !deletingTeam() && !deletingLoop()) return;
          const handleDeleteModalKeyDown = (e: KeyboardEvent) => {
            if (e.key !== "Escape") return;
            if (deletingAgent()) {
              closeAgentDeleteModal();
              return;
            }
            if (deletingWg()) {
              closeWgDeleteModal();
              return;
            }
            if (deletingLoop()) {
              closeLoopDeleteModal();
              return;
            }
            closeTeamDeleteModal();
          };
          document.addEventListener("keydown", handleDeleteModalKeyDown);
          onCleanup(() => document.removeEventListener("keydown", handleDeleteModalKeyDown));
        });
        const applyWgDeleteFailure = (e: unknown, forceDelete: boolean, myGen: number) => {
          if (myGen !== retryGen) return;
          console.error("delete_workgroup failed:", e);
          const msg = typeof e === "string" ? e : (e as Error | null | undefined)?.message ?? "Failed to delete room";
          if (msg.startsWith("BLOCKERS:")) {
            try {
              const report = JSON.parse(msg.slice("BLOCKERS:".length)) as BlockerReport;
              setWgBlockers(report);
              setWgDirtyRepos(false);
              setWgConfirmText("");
              setWgDeleteError("");
              setWgDeleteInProgress(false);
              return;
            } catch (parseErr) {
              console.error("Failed to parse BLOCKERS: payload:", parseErr);
              setWgDeleteError("Room is locked, but the blocker report could not be parsed. Try again.");
              setWgDeleteInProgress(false);
              return;
            }
          }
          if (!forceDelete && msg.startsWith("DIRTY_REPOS:")) {
            setWgDeleteError(msg.slice("DIRTY_REPOS:".length));
            setWgDirtyRepos(true);
            setWgConfirmText("");
            setWgDeleteInProgress(false);
            return;
          }
          setWgDeleteError(msg);
          setWgDeleteInProgress(false);
        };
        const applyWgRetryFailure = (e: unknown) => {
          const msg = typeof e === "string" ? e : (e as Error | null | undefined)?.message ?? "Failed to delete room";
          if (msg.startsWith("BLOCKERS:")) {
            try {
              const report = JSON.parse(msg.slice("BLOCKERS:".length)) as BlockerReport;
              setWgBlockers(report);
              setWgDirtyRepos(false);
              setWgConfirmText("");
              setWgDeleteError("");
              setWgRetryInProgress(false);
              return;
            } catch (parseErr) {
              console.error("Failed to parse BLOCKERS: payload on retry:", parseErr);
              setWgBlockers(null);
              setWgDeleteError("Room is still locked, but the blocker report could not be parsed. Try again.");
              setWgRetryInProgress(false);
              return;
            }
          }
          if (msg.startsWith("DIRTY_REPOS:")) {
            setWgBlockers(null);
            setWgDeleteError(msg.slice("DIRTY_REPOS:".length));
            setWgDirtyRepos(true);
            setWgConfirmText("");
            setWgRetryInProgress(false);
            return;
          }
          setWgBlockers(null);
          setWgDeleteError(msg);
          setWgRetryInProgress(false);
        };
        const retryWgDelete = async () => {
          if (wgRetryInProgress()) return;
          const wg = deletingWg();
          if (!wg) return;
          setWgRetryInProgress(true);
          const myGen = nextRetryGen();
          const force = wgLastForceUsed();
          try {
            await EntityAPI.deleteWorkgroup(proj.path, wg.name, force);
            if (myGen !== retryGen) return;
            await projectStore.reloadProject(proj.path);
            if (myGen !== retryGen) return;
            closeWgDeleteModal();
          } catch (e: unknown) {
            if (myGen !== retryGen) return;
            applyWgRetryFailure(e);
          }
        };
        const activeReplicas = createMemo(() => {
          const wg = deletingWg();
          return wg ? getActiveReplicasForWg(wg) : [];
        });
        const filterActive = sidebarFilter.active;
        const matchesFilterText = sidebarFilter.matches;
        const sessionSearchText = (session: Session | undefined) => {
          if (!session) return "";
          return joinSearchText(
            session.name,
            session.agentLabel,
            sessionEffectiveStatusSearchText(
              session,
              sessionsStore.comanagedBySessionId[session.id] ?? false
            )
          );
        };
        const sessionRepoSearchText = (session: Session | undefined) => {
          if (!session || !session.isCoordinator || session.id.startsWith("inactive-")) return "";
          return session.gitRepos.map((repo) => formatReplicaRepoBadgeLabel(repo)).join(" ");
        };
        const liveAgentLabel = (session: Session | undefined) => {
          if (!session) return null;
          if (session.agentLabel) return session.agentLabel;
          if (!session.agentId) return null;
          return settingsStore.current?.agents?.find((a) => a.id === session.agentId)?.label ?? null;
        };
        const resolveReplicaAgentLabel = (
          session: Session | undefined,
          replica: AcAgentReplica
        ): string | null => {
          if (session) return liveAgentLabel(session);
          const agentId = replica.currentCodingAgentId ?? replica.preferredAgentId;
          if (!agentId) return null;
          return settingsStore.current?.agents?.find((a) => a.id === agentId)?.label ?? null;
        };
        const resolveReplicaAgentId = (
          session: Session | undefined,
          replica: AcAgentReplica
        ): string | null => {
          if (session) return session.agentId ?? null;
          return replica.currentCodingAgentId ?? replica.preferredAgentId ?? null;
        };
        const resolveReplicaProfileBadge = (
          session: Session | undefined,
          replica: AcAgentReplica
        ): string | null => {
          if (session) return sessionProfileBadge(session);
          return replica.currentProfile ?? null;
        };
        const replicaSearchText = (
          replica: AcAgentReplica,
          wg: AcWorkgroup,
          extraBadge?: string,
          taskTitle?: string | null
        ) => {
          const session = replicaSession(wg, replica);
          const repos = session && session.gitRepos.length > 0
            ? session.gitRepos
            : configuredReplicaRepoBadgesLive(replica, wg);
          return joinSearchText(
            taskTitle,
            stripFrontmatter(taskTitle ?? ""),
            replica.originProject ? `${replica.name}@${replica.originProject}` : replica.name,
            replica.isCoordinator
              ? repos.map((repo) => formatReplicaRepoBadgeLabel(repo)).join(" ")
              : null,
            resolveReplicaAgentLabel(session, replica),
            resolveReplicaProfileBadge(session, replica),
            replica.isCoordinator ? "orchestrator" : null,
            extraBadge,
            sessionSearchText(session)
          );
        };
        const replicaMatches = (
          replica: AcAgentReplica,
          wg: AcWorkgroup,
          extraBadge?: string,
          taskTitle?: string | null
        ) => matchesFilterText(replicaSearchText(replica, wg, extraBadge, taskTitle));
        const workgroupOwnMatches = (wg: AcWorkgroup, sectionLabel?: string) =>
          matchesFilterText(sectionLabel, wg.name, wg.taskTitle, stripFrontmatter(wg.taskTitle ?? ""));
        const workgroupMatches = (wg: AcWorkgroup, sectionLabel?: string) =>
          workgroupOwnMatches(wg, sectionLabel) ||
          wg.agents.some((replica) => replicaMatches(replica, wg));
        const filteredReplicasForWorkgroup = (wg: AcWorkgroup, rowContext: string) => {
          let sectionLabel: string | undefined;
          if (rowContext === "selected") sectionLabel = "Selected Room";
          else if (rowContext === "workgroups") sectionLabel = "Rooms";
          if (!filterActive() || matchesFilterText(sectionLabel) || workgroupOwnMatches(wg, sectionLabel)) {
            return wg.agents;
          }
          return wg.agents.filter((replica) => replicaMatches(replica, wg));
        };
        const agentMatches = (agent: { name: string; path: string; preferredAgentId?: string }) => {
          const session = sessionsStore.findSessionByName(agent.name);
          const repoText = sessionRepoSearchText(session);
          const codingAgentLabel = liveAgentLabel(session);
          // The profile badge is passed unconditionally. This call used to
          // gate it on `!!codingAgentLabel || repoText !== ""`, a second copy of the
          // meta-strip gate SessionItem.tsx used to carry. That gate is gone,
          // so every session row now carries this badge's data, and the filter has
          // to find it. Do not re-add a gate here: replicaSearchText above never had
          // one, and a voice transient hiding the strip is not a rule about the data.
          return matchesFilterText(
            agentDisplayName(agent.name),
            sessionSearchText(session),
            codingAgentLabel,
            repoText,
            session ? sessionProfileBadge(session) : null
          );
        };
        const teamMemberMatches = (team: AcTeam, agentName: string) =>
          matchesFilterText(teamMemberDisplayLabel(agentName), agentName === team.coordinator ? "orchestrator" : null);
        const teamOwnMatches = (team: AcTeam) => matchesFilterText(team.name);
        const teamMatches = (team: AcTeam) =>
          teamOwnMatches(team) || team.agents.some((agentName) => teamMemberMatches(team, agentName));
        const filteredTeamMembers = (team: AcTeam) => {
          if (!filterActive() || matchesFilterText("Teams") || teamOwnMatches(team)) return team.agents;
          return team.agents.filter((agentName) => teamMemberMatches(team, agentName));
        };
        const groupsConfig = () => workgroupGroupsStore.config(proj.path);
        const selectedGroup = () => workgroupGroupsStore.selection(proj.path);
        const compiledGroups = createMemo(() => compileWorkgroupGroups(groupsConfig().groups));
        const groupPredicate = (wg: AcWorkgroup) => {
          const selected = selectedGroup();
          if (selected.kind === "all") return true;
          if (selected.kind === "ungrouped")
            return isUngroupedWorkgroup(compiledGroups(), groupsConfig().nonStop, wg);
          if (selected.kind === "nonstop") {
            const ns = groupsConfig().nonStop;
            return !!ns && nonStopMatchesWorkgroup(ns, wg);
          }
          return groupMatchesWorkgroup(compiledGroups(), selected.id, wg);
        };
        const groupVisibleWorkgroups = createMemo(() => proj.workgroups.filter(groupPredicate));
        const filteredWorkgroups = createMemo(() => {
          const base = groupVisibleWorkgroups();
          if (!filterActive() || matchesFilterText("Rooms")) return base;
          return base.filter((wg) => workgroupMatches(wg, "Rooms"));
        });
        const filteredAgents = createMemo(() => {
          if (!filterActive() || matchesFilterText("Agents")) return proj.agents;
          return proj.agents.filter((agent) => agentMatches(agent));
        });
        const filteredTeams = createMemo(() => {
          if (!filterActive() || matchesFilterText("Teams")) return proj.teams;
          return proj.teams.filter((team) => teamMatches(team));
        });
        const selectedWorkgroupVisible = () => {
          const wg = selectedWorkgroup();
          if (!wg || !groupPredicate(wg)) return false;
          return !filterActive() || matchesFilterText("Selected Room") || workgroupMatches(wg, "Selected Room");
        };
        const loopStatusText = (loop: AcLoopSummary) =>
          loop.lastResult?.message ?? (loop.nextDueAt ? `Next: ${new Date(loop.nextDueAt).toLocaleString()}` : "No runs yet");
        const loopSearchText = (loop: AcLoopSummary) =>
          joinSearchText(
            loop.name,
            loop.workgroup,
            loop.expr,
            loopStatusText(loop),
            loop.enabled ? null : "disabled",
            loop.pendingDueAt ? "pending" : null
          );
        const loopMatches = (loop: AcLoopSummary) => matchesFilterText(loopSearchText(loop));
        const filteredLoops = createMemo(() => {
          if (!filterActive() || matchesFilterText("Loops")) return proj.loops;
          return proj.loops.filter((loop) => loopMatches(loop));
        });

        const {
          cleanupCtx, listenForDismiss, setReplicaCtxMenu, setReplicaMenuOrigin,
          resetGroupMenuState, closeRepoFlyout, closeReplicaCtxMenu, repositoryPosition,
          groupPosition, actionPosition, titlePosition, replicaPosition,
        } = createMenuPosition({
          groupMenuError, proj, setGroupCreateWgPath, setGroupCreateName, setGroupMenuError,
        });

        const openMatrixFolder = async (path: string) => {
          setAgentCtxMenu(null);
          closeReplicaCtxMenu();
          try {
            await WindowAPI.openInExplorer(path);
          } catch (e) {
            console.error("Failed to open Matrix folder:", e);
          }
        };
        const openReplicaFolder = async (path: string) => {
          closeReplicaCtxMenu();
          try {
            await WindowAPI.openInExplorer(path);
          } catch (e) {
            console.error("Failed to open Replica folder:", e);
          }
        };
        const openRepoFolder = async (path: string) => {
          closeReplicaCtxMenu();
          try {
            await WindowAPI.openInExplorer(path);
          } catch (e) {
            console.error("Failed to open repo folder:", e);
          }
        };

        const {
          resolveWorkgroupSessionId, renderAddToGroupItem,
        } = createGroupMenu({
          compiledGroups, setGroupMenuError, proj, groupsConfig, groupCreateName,
          groupMenuError, groupCreateWgPath, setGroupCreateWgPath,
          setGroupCreateName, setNewLoopTarget, position: groupPosition,
        });

        const { resetTitleEditState, ...title } = createTaskTitle({
          resolveWorkgroupSessionId, position: titlePosition,
        });

        const { startCoManagedMenu, ...actions } = createReplicaActions({
          restartReplicaSessionCore, position: actionPosition,
        });

        const {
          resolveRepoRemotes, renderRepoMenuEntries,
        } = createRepositoryMenu({
          openRepoFolder, position: repositoryPosition,
        });

        const closeOtherMenus = () => {
          setTeamCtxMenu(null);
          setWgCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          setReplicaCtxMenu(null);
        };

        const hasTeams = () => proj.teams.length > 0;
        const projectAutomationId = () => automationIdPart(proj.path);
        const coordinatorsCollapsedKey = projectPanelCollapseKey(proj.path, "coordinators");
        const selectedWorkgroupCollapsedKey = projectPanelCollapseKey(proj.path, "selected-workgroup");
        const workgroupsCollapsedKey = projectPanelCollapseKey(proj.path, "workgroups");
        const loopsCollapsedKey = projectPanelCollapseKey(proj.path, "loops");
        const agentsCollapsedKey = projectPanelCollapseKey(proj.path, "agents");
        const teamsCollapsedKey = projectPanelCollapseKey(proj.path, "teams");
        const hasLoopTargets = () =>
          proj.workgroups.some((wg) => wg.agents.some((agent) => agent.isCoordinator));
        const coordinatorPairCache = new Map<string, { replica: AcAgentReplica; wg: AcWorkgroup }>();
        const naturalCoordinatorItems = createMemo(() => {
          const result: { replica: AcAgentReplica; wg: AcWorkgroup }[] = [];
          for (const wg of groupVisibleWorkgroups()) {
            for (const replica of wg.agents) {
              if (replica.isCoordinator) {
                const key = coordinatorItemKey({ replica, wg });
                const cached = coordinatorPairCache.get(key);
                if (cached && cached.replica === replica && cached.wg === wg) {
                  result.push(cached);
                } else {
                  const pair = { replica, wg };
                  coordinatorPairCache.set(key, pair);
                  result.push(pair);
                }
              }
            }
          }
          if (sessionsStore.coordSortByActivity) {
            const activityMap = sessionsStore.lastActivityBySessionId;
            const tsFor = (item: { replica: AcAgentReplica; wg: AcWorkgroup }): number => {
              const session = replicaSession(item.wg, item.replica);
              if (!session) return 0;
              return activityMap[session.id] ?? 0;
            };
            result.sort((a, b) => tsFor(b) - tsFor(a));
          }
          return result;
        });
        const coordinatorItems = createMemo(() => {
          const naturalItems = naturalCoordinatorItems();
          if (!sessionsStore.coordSortByActivity) {
            sessionsStore.recordCoordinatorVisibleOrder(proj.path, naturalItems.map(coordinatorItemKey));
            return naturalItems;
          }

          const naturalByKey = new Map(naturalItems.map((item) => [coordinatorItemKey(item), item]));
          const visibleKeys = sessionsStore.coordinatorVisibleOrder(proj.path, naturalItems.map(coordinatorItemKey));
          const visibleItems = visibleKeys
            .map((key) => naturalByKey.get(key))
            .filter((item): item is { replica: AcAgentReplica; wg: AcWorkgroup } => item !== undefined);
          sessionsStore.recordCoordinatorVisibleOrder(proj.path, visibleKeys);
          return visibleItems;
        });
        const selectedCoordinatorItem = createMemo(() =>
          coordinatorItems().find((item) => replicaSession(item.wg, item.replica)?.id === sessionsStore.activeId) ?? null
        );
        const selectedWorkgroup = createMemo<AcWorkgroup | null>((prev) => {
          const coord = selectedCoordinatorItem();
          if (coord) return coord.wg;
          for (const wg of proj.workgroups) {
            for (const replica of wg.agents) {
              if (replicaSession(wg, replica)?.id === sessionsStore.activeId) {
                return wg;
              }
            }
          }
          if (!prev) return null;
          return proj.workgroups.find(w => w.name === prev.name) ?? null;
        });

        const filteredCoordinatorItems = createMemo(() => {
          const items = coordinatorItems();
          if (!filterActive()) return items;
          return items.filter((item) =>
            workgroupOwnMatches(item.wg) ||
            replicaMatches(item.replica, item.wg, item.wg.name, item.wg.taskTitle) ||
            // "RUNNING" is deliberately part of this match text even though the chip
            // no longer renders the word, so the filter keeps answering
            // "which teams have someone working right now".
            matchesFilterText(runningCoordinatorPeers(item.wg, item.replica).map((peer) => `${peer.name} RUNNING`).join(" "))
          );
        });

        const runLoopAction = async (
          loop: AcLoopSummary,
          action: "run" | "toggle" | "delete",
          task: () => Promise<AcLoopSummary | null>
        ) => {
          const actionKey = `${loop.id}:${action}`;
          if (loopActionInProgress()) return;
          setLoopActionInProgress(actionKey);
          try {
            const updatedLoop = await task();
            if (updatedLoop) {
              projectStore.upsertLoop(proj.path, updatedLoop);
            }
            await projectStore.reloadProject(proj.path);
          } catch (e) {
            console.error(`Loop ${action} failed:`, e);
          } finally {
            setLoopActionInProgress(null);
          }
        };

        const deleteLoop = async (loop: AcLoopSummary) => {
          const actionKey = `${loop.id}:delete`;
          if (loopActionInProgress()) return;
          setLoopActionInProgress(actionKey);
          setLoopDeleteError("");
          try {
            await LoopAPI.delete(proj.path, loop.id);
            projectStore.removeLoop(proj.path, loop.id);
            await projectStore.reloadProject(proj.path);
            setDeletingLoop(null);
          } catch (e: unknown) {
            console.error("delete_loop failed:", e);
            let message = "Failed to delete Loop";
            if (typeof e === "string") message = e;
            else if (e instanceof Error) message = e.message;
            setLoopDeleteError(message);
          } finally {
            setLoopActionInProgress(null);
          }
        };

        const handleLoopContextMenu = (e: MouseEvent, loop: AcLoopSummary) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setTeamCtxMenu(null);
          setWgCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          setReplicaCtxMenu(null);
          setLoopCtxMenu({ loop, x: e.clientX, y: e.clientY });
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            setLoopCtxMenu(null);
            cleanupCtx();
          };
          listenForDismiss(dismiss);
        };

        const handleRemoveProject = () => {
          setShowCtxMenu(false);
          void projectStore.removeProject(proj.path);
        };

        const runProjectAction = async (action: (path: string) => Promise<void>) => {
          setShowCtxMenu(false);
          try {
            await action(proj.path);
          } catch (error) {
            toastStore.error(typeof error === "string" ? error : String(error));
          }
        };

        const handleTeamContextMenu = (e: MouseEvent, team: AcTeam) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setWgCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          setReplicaCtxMenu(null);
          setTeamCtxMenu({ team, x: e.clientX, y: e.clientY });
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            setTeamCtxMenu(null);
            cleanupCtx();
          };
          listenForDismiss(dismiss);
        };

        const handleWgContextMenu = (e: MouseEvent, wg: AcWorkgroup) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setTeamCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          setReplicaCtxMenu(null);
          setWgCtxMenu({ wg, x: e.clientX, y: e.clientY });
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            setWgCtxMenu(null);
            cleanupCtx();
          };
          listenForDismiss(dismiss);
        };

        const handleReplicaContextMenu = (e: MouseEvent, session: Session, wg: AcWorkgroup, replica: AcAgentReplica) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setTeamCtxMenu(null);
          setWgCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          resetGroupMenuState();
          resetTitleEditState(); // Opening any menu closes any in-flight editor
          closeRepoFlyout(); // The A->B switch never nulls replicaCtxMenu()
          setReplicaMenuOrigin({ el: e.currentTarget as HTMLElement });
          setReplicaCtxMenu({
            kind: "active",
            sessionId: session.id,
            sessionName: session.name,
            wg,
            replica,
            exited: !isSessionLive(session),
            x: e.clientX,
            y: e.clientY,
          });
          startCoManagedMenu(wg, replica, session.id);
          resolveRepoRemotes(replicaRepoMenuEntries(wg, replica)); // #943 - one call per repo path
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            closeReplicaCtxMenu();
          };
          listenForDismiss(dismiss, e);
        };

        const handleReplicaInactiveContextMenu = (e: MouseEvent, wg: AcWorkgroup, replica: AcAgentReplica) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setTeamCtxMenu(null);
          setWgCtxMenu(null);
          setAgentCtxMenu(null);
          setAgentsHeaderCtxMenu(null);
          setWorkgroupsHeaderCtxMenu(null);
          setLoopCtxMenu(null);
          setLoopsHeaderCtxMenu(null);
          setTeamsHeaderCtxMenu(null);
          resetGroupMenuState();
          resetTitleEditState(); // Opening any menu closes any in-flight editor
          closeRepoFlyout(); // The A->B switch never nulls replicaCtxMenu()
          setReplicaMenuOrigin({ el: e.currentTarget as HTMLElement });
          setReplicaCtxMenu({ kind: "inactive", wg, replica, x: e.clientX, y: e.clientY });
          startCoManagedMenu(wg, replica, null);
          resolveRepoRemotes(replicaRepoMenuEntries(wg, replica)); // #943 - one call per repo path
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            closeReplicaCtxMenu();
          };
          listenForDismiss(dismiss, e);
        };

        const renderReplicaItem = createReplicaRenderer({
          proj, resolveReplicaAgentLabel, resolveReplicaAgentId, resolveReplicaProfileBadge,
          handleReplicaClick, handleReplicaContextMenu, handleReplicaInactiveContextMenu,
          restartReplicaSession: actions.restartReplicaSession,
        });

        // The project owns the one dismiss listener shared by all its row menus.
        const openRowMenu = <T,>(e: MouseEvent, setMenu: (value: T | null) => void, value: T) => {
          e.preventDefault();
          e.stopPropagation();
          cleanupCtx();
          setShowCtxMenu(false);
          setTeamCtxMenu(null);
          setWgCtxMenu(null);
          if (setMenu !== setAgentCtxMenu) setAgentCtxMenu(null);
          if (setMenu !== setAgentsHeaderCtxMenu) setAgentsHeaderCtxMenu(null);
          if (setMenu !== setWorkgroupsHeaderCtxMenu) setWorkgroupsHeaderCtxMenu(null);
          if (setMenu === setLoopsHeaderCtxMenu) setLoopCtxMenu(null);
          if (setMenu !== setTeamsHeaderCtxMenu) setTeamsHeaderCtxMenu(null);
          setReplicaCtxMenu(null);
          if (setMenu !== setLoopsHeaderCtxMenu) {
            setLoopCtxMenu(null);
            setLoopsHeaderCtxMenu(null);
          }
          setMenu(value);
          const dismiss = (ev?: Event) => {
            if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
            setMenu(null);
            cleanupCtx();
          };
          listenForDismiss(dismiss);
        };

        const rowSection = {
          proj, projectAutomationId, isPanelCollapsed, togglePanelCollapsed,
          filterActive, matchesFilterText, openRowMenu,
        };

        return (
          <div class="project-panel">
            {renderProjectHeader({
              closeOtherMenus, setCtxMenuPos, setShowCtxMenu, projectAutomationId,
              fileDifference, proj, isProjectPanelCollapsed, toggleProjectPanelCollapsed,
              fileDifferenceLabel, showCtxMenu, ctxMenuPos, setNewAgentTarget, setNewTeamTarget,
              hasTeams, setNewWorkgroupTarget, hasLoopTargets, setNewLoopTarget,
              runProjectAction, handleRemoveProject, cleanupCtx, listenForDismiss,
            })}
            {/* Entity-creation + edit-loop modals moved out of this row to
                the stable ProjectPanel scope (after the projects <For>) so a
                background refresh that re-creates the row no longer disposes an
                open modal. See the hoisted render blocks below. */}

            <Show when={!isProjectPanelCollapsed(proj.path)}>
              <div class="project-content">
                {renderRoomRows({
                  ...rowSection,
                  coordinatorsCollapsedKey, selectedWorkgroupCollapsedKey, workgroupsCollapsedKey,
                  filteredCoordinatorItems, filteredReplicasForWorkgroup,
                  selectedWorkgroupVisible, selectedWorkgroup, filteredWorkgroups,
                  handleWgContextMenu, renderReplicaItem, hasTeams, setNewWorkgroupTarget,
                  workgroupsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu,
                })}
                {renderLoopsRows({
                  ...rowSection,
                  loopsCollapsedKey, filteredLoops, loopStatusText, handleLoopContextMenu,
                  hasLoopTargets, setNewLoopTarget, setEditingLoopTarget, loopsHeaderCtxMenu,
                  setLoopsHeaderCtxMenu,
                })}
                {renderAgentsRows({
                  ...rowSection,
                  agentsCollapsedKey, filteredAgents, handleAgentClick, agentDeleteAction,
                  agentCtxMenu, setAgentCtxMenu, openMatrixFolder, setNewAgentTarget,
                  deletingAgent, setDeletingAgent, closeAgentDeleteModal, agentDeleteInProgress,
                  setAgentDeleteInProgress, agentDeleteError, setAgentDeleteError,
                  agentsHeaderCtxMenu, setAgentsHeaderCtxMenu,
                })}
                {renderTeamsRows({
                  ...rowSection,
                  teamsCollapsedKey, filteredTeams, filteredTeamMembers, handleTeamContextMenu,
                  setNewTeamTarget, teamsHeaderCtxMenu, setTeamsHeaderCtxMenu,
                })}
              </div>
            </Show>

            {renderTeamMenu({
              proj, projectAutomationId, teamCtxMenu, setTeamCtxMenu,
              setEditingTeamTarget, setDeletingTeam,
            })}

            {renderRoomDialogs({
              wgCtxMenu, setDeletingWg, setWgCtxMenu, loopCtxMenu, loopActionInProgress,
              setLoopCtxMenu, runLoopAction, proj, projectAutomationId, setEditingLoopTarget,
              setLoopDeleteError, setDeletingLoop, deletingLoop, loopDeleteError,
              closeLoopDeleteModal, currentLoopDeleteInProgress, deleteLoop, cleanupCtx,
            })}
            {renderReplicaMenu({
              setReplicaCodingAgentTarget, openReplicaFolder, openMatrixFolder,
              restartReplicaSessionCore, setInactiveCodingAgentTarget, proj,
              renderAddToGroupItem, renderRepoMenuEntries, position: replicaPosition,
              actions, title,
            })}
            {renderTeamDialogs({
              deletingWg, activeReplicas, wgDeleteError, wgDirtyRepos, wgConfirmText,
              setWgConfirmText, wgBlockers, wgRetryInProgress, wgDeleteInProgress,
              retryWgDelete, closeWgDeleteModal, setWgDeleteInProgress, nextRetryGen,
              retryGen: () => retryGen,
              setWgLastForceUsed, proj, applyWgDeleteFailure, deletingTeam, deleteError,
              projectAutomationId, closeTeamDeleteModal, deleteInProgress, setDeleteInProgress,
              setDeleteError,
            })}
          </div>
        );
      }}
    </For>

    {/* Entity-creation / edit-loop modals + coding-agent pickers hoisted
        out of the projects <For> so a background discovery refresh (which
        replaces row objects and disposes their local signals) cannot tear them
        down mid-interaction. Each resolves its live project / loop / session
        data from the stable identity carried in its target signal. Mirrors the
        editingTeamTarget / pendingLaunch precedent below. */}
    {/* Gated on findProjectByPath (like the New Workgroup / New Loop / Edit Loop
        blocks below) — not just the raw target signal — so the modal auto-closes
        if its project is removed, matching the old row-disposal behavior and
        keeping all five entity-creation modals consistent. */}
    <Show when={findProjectByPath(newAgentTarget()?.projectPath)}>
      {(proj) => (
        <Portal>
          <NewEntityAgentModal
            projectPath={proj().path}
            onClose={() => setNewAgentTarget(null)}
          />
        </Portal>
      )}
    </Show>
    <Show when={findProjectByPath(newTeamTarget()?.projectPath)}>
      {(proj) => (
        <Portal>
          <NewTeamModal
            projectPath={proj().path}
            onClose={() => setNewTeamTarget(null)}
          />
        </Portal>
      )}
    </Show>
    <Show when={findProjectByPath(newWorkgroupTarget()?.projectPath)}>
      {(proj) => (
        <Portal>
          <NewWorkgroupModal
            projectPath={proj().path}
            teams={proj().teams}
            onClose={() => setNewWorkgroupTarget(null)}
          />
        </Portal>
      )}
    </Show>
    <Show when={findProjectByPath(newLoopTarget()?.projectPath)}>
      {(proj) => (
        <Portal>
          <NewLoopModal
            projectPath={proj().path}
            workgroups={proj().workgroups}
            initial={newLoopTarget()?.initial}
            onClose={() => setNewLoopTarget(null)}
          />
        </Portal>
      )}
    </Show>
    <Show when={loopTargetAlerts().length > 0}>
      <Portal>
        <LoopTargetMissingModal
          alerts={loopTargetAlerts()}
          openErrors={loopTargetOpenErrors()}
          busyLoopId={loopTargetBusyLoopId()}
          onOpenConfig={(alert) => void openLoopConfigFromAlert(alert)}
          onDisable={(alert) => void disableLoopFromAlert(alert)}
          onDismiss={dismissLoopTargetNotice}
        />
      </Portal>
    </Show>
    <Show when={editingLoopResolved()}>
      {(resolved) => (
        <Portal>
          <EditLoopModal
            projectPath={resolved().proj.path}
            workgroups={resolved().proj.workgroups}
            loop={resolved().loop}
            onClose={() => {
              setEditingLoopTarget(null);
              void refreshLoopTargetAlerts();
            }}
          />
        </Portal>
      )}
    </Show>
    {/* Coding Agent picker for a live (green/red) replica session. Resolves all
        session data live by stable sessionId, so a refresh updates it in place. */}
    {replicaCodingAgentTarget() && (
      <Portal>
        <AgentPickerModal
          sessionName={replicaCodingAgentTarget()!.sessionName}
          agentPath={sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)?.workingDirectory}
          currentAgentId={sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)?.agentId}
          explicitCurrentAgentId={sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)?.agentId}
          currentRequestedProfile={sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)?.requestedProfile}
          scopeContext={livePickerScopeContext()}
          disableRedundantReplicaAssign
          targetProfileOutdated={sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)?.profileOutdated}
          onSelect={async (selection) => {
            const target = replicaCodingAgentTarget();
            setReplicaCodingAgentTarget(null);
            if (!target) return;
            const session = sessionsStore.sessions.find((s) => s.id === target.sessionId);
            if (!isWgReplicaPath(session?.workingDirectory)) {
              await restartReplicaSessionCore(
                target.sessionId,
                selection.agent.id,
                selection.requestedProfile,
              );
              return;
            }
            if (shouldOfferRestartAfterAssign(selection, session)) {
              const slash = target.sessionName.lastIndexOf("/");
              setRestartError("");
              setRestartPrompt({
                sessionId: target.sessionId,
                replicaName: slash >= 0 ? target.sessionName.slice(slash + 1) : target.sessionName,
                agentId: selection.agent.id,
                agentLabel: selection.agent.label,
                requestedProfile: selection.requestedProfile,
              });
            }
          }}
          onClose={() => setReplicaCodingAgentTarget(null)}
        />
      </Portal>
    )}
    {/* Coding Agent picker for a gray/red (not-running) replica — pick what
        launches before first launch / relaunch, without starting the agent
        (#545). For a WG replica the picker writes the selection through the
        backend. #710: the live wg/replica are re-resolved by path so a refresh
        keeps the picker open with fresh data. */}
    <Show when={inactiveCodingAgentResolved()}>
      {(resolved) => (
        <Portal>
          <AgentPickerModal
            sessionName={replicaSessionName(resolved().wg, resolved().replica)}
            agentPath={resolved().replica.path}
            currentAgentId={resolved().replica.currentCodingAgentId ?? resolved().replica.preferredAgentId}
            explicitCurrentAgentId={resolved().replica.currentCodingAgentId ?? null}
            currentRequestedProfile={resolved().replica.currentProfile ?? null}
            scopeContext={replicaScopeContext(resolved().wg, resolved().replica)}
            disableRedundantReplicaAssign
            onSelect={async () => {
              const projectPath = resolved().proj.path;
              setInactiveCodingAgentTarget(null);
              await projectStore.reloadProject(projectPath);
            }}
            onClose={() => setInactiveCodingAgentTarget(null)}
          />
        </Portal>
      )}
    </Show>

    {/* Hoisted out of the project row so project refreshes that replace
        row objects do not dispose the edit modal or its unsaved local state. */}
    {editingTeamTarget() && (
      <Portal>
        <EditTeamModal
          projectPath={editingTeamTarget()!.projectPath}
          teamName={editingTeamTarget()!.teamName}
          onClose={closeEditTeamModal}
        />
      </Portal>
    )}

    {/* Coordinator manual-close confirmation. Hoisted to the stable
        ProjectPanel root (outside the projects <For>, like pendingLaunch) so a
        background discovery refresh that re-creates each <For> row cannot tear it
        down mid-decision. Driven by the module-level pendingCoordinatorClose
        signal set by requestCoordinatorClose(ById) when the team is busy. */}
    {pendingCoordinatorClose() && (
      <Portal>
        <div class="modal-overlay" data-ac-testid="coordinatorClose.modal">
          <div class="agent-modal" style={{ "max-width": "380px" }}>
            <div class="agent-modal-header">
              <span class="agent-modal-title">Close orchestrator?</span>
            </div>
            <div class="new-agent-form">
              <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                <strong>{pendingCoordinatorClose()!.workingCount}</strong> team agent
                {pendingCoordinatorClose()!.workingCount === 1 ? " is" : "s are"} still working.
                Closing <strong>{pendingCoordinatorClose()!.name}</strong> will also close the team.
              </p>
            </div>
            <div class="new-agent-footer">
              <button
                class="new-agent-cancel-btn"
                data-ac-testid="coordinatorClose.cancel"
                onClick={() => setPendingCoordinatorClose(null)}
              >
                Cancel
              </button>
              <button
                class="new-agent-create-btn"
                style={{ "background": "var(--danger, #c0392b)" }}
                data-ac-testid="coordinatorClose.confirm"
                onClick={() => void confirmPendingCoordinatorClose()}
              >
                Close team
              </button>
            </div>
          </div>
        </div>
      </Portal>
    )}

    {/* Agent picker for agents/replicas without a preferredAgentId */}
    {pendingLaunch() && (
      <Portal>
        <AgentPickerModal
          sessionName={pendingLaunch()!.sessionName}
          agentPath={pendingLaunch()!.path}
          currentAgentId={pendingLaunch()!.currentAgentId}
          currentRequestedProfile={pendingLaunch()!.currentRequestedProfile}
          scopeContext={pendingLaunch()!.scopeContext}
          onSelect={async (selection) => {
            const pending = pendingLaunch()!;
            const newSession = await SessionAPI.create({
              cwd: pending.path,
              sessionName: pending.sessionName,
              agentId: selection.agent.id,
              requestedProfile: selection.requestedProfile,
              gitRepos: pending.gitRepos,
              skipAutoResume: pending.resumeOnLaunch ? false : undefined,
            });
            await showSessionTerminal(newSession.id);
            setPendingLaunch(null);
          }}
          onClose={() => setPendingLaunch(null)}
        />
      </Portal>
    )}

    {/* An Agent Matrix row is not launchable. Rendered at the stable
        ProjectPanel root (outside the projects <For>, like pendingLaunch and the
        restart prompt) so a discovery refresh that re-creates the row cannot
        unmount the notice mid-read. */}
    {agentMatrixNotice() && (
      <Portal>
        <AgentMatrixNoticeModal
          name={agentMatrixNotice()!.name}
          path={agentMatrixNotice()!.path}
          onClose={() => setAgentMatrixNotice(null)}
        />
      </Portal>
    )}
    <UnleashPromptHost restart={restartReplicaSessionCore} />
    <UnleashInitHost />

    {/* Post-assign "Restart now?" prompt, rendered here at the stable
        ProjectPanel root (outside the projects <For>) so a background discovery
        refresh that replaces project references, re-creating each <For> row,
        cannot unmount it mid-decision. It closes only on Later / Restart now /
        overlay click. */}
    {restartPrompt() && (
      <Portal>
        <RestartPromptModal
          agentLabel={restartPrompt()!.agentLabel}
          replicaName={restartPrompt()!.replicaName}
          error={restartError()}
          busy={restarting()}
          onRestart={applyRestartPrompt}
          onLater={dismissRestartPrompt}
        />
      </Portal>
    )}
    </>
  );
};

export default ProjectPanel;
