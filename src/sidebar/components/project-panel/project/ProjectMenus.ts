import { createSignal } from "solid-js";
import type {
  AcWorkgroup, AcAgentReplica, AcTeam, AcLoopSummary, Session,
} from "../../../../shared/types";
import { WindowAPI, LoopAPI } from "../../../../shared/ipc";
import { projectStore } from "../../../stores/project";
import { toastStore } from "../../../../shared/stores/toasts";
import { replicaRepoMenuEntries, isSessionLive, type RowMenuPosition } from "../rows/Identity";
import { findReplicaSession } from "../../room-session";
import { createMenuPosition } from "../menus/MenuPosition";
import { createRepositoryMenu } from "../menus/RepositoryMenu";
import { createReplicaActions } from "../menus/ReplicaActions";
import { createTaskTitle } from "../header/TaskTitle";
import { createGroupMenu } from "../menus/GroupMenu";
import type { MenuState } from "./ProjectState";
import type { GroupFilters } from "./ProjectFilters";
import type { ProjectActions } from "./ProjectSessions";

export function createProjectMenuState() {
  const [agentCtxMenu, setAgentCtxMenu] = createSignal<{
    agent: { name: string; path: string; preferredAgentId?: string };
    x: number;
    y: number;
  } | null>(null);
  const [agentsHeaderCtxMenu, setAgentsHeaderCtxMenu] = createSignal<RowMenuPosition | null>(null);
  const [workgroupsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu] =
    createSignal<RowMenuPosition | null>(null);
  const [loopCtxMenu, setLoopCtxMenu] = createSignal<{
    loop: AcLoopSummary;
    x: number;
    y: number;
  } | null>(null);
  const [loopsHeaderCtxMenu, setLoopsHeaderCtxMenu] = createSignal<RowMenuPosition | null>(null);
  const [loopActionInProgress, setLoopActionInProgress] = createSignal<string | null>(null);
  const [deletingLoop, setDeletingLoop] = createSignal<AcLoopSummary | null>(null);
  const [loopDeleteError, setLoopDeleteError] = createSignal("");
  const currentLoopDeleteInProgress = () => {
    const loop = deletingLoop();
    return !!loop && loopActionInProgress() === `${loop.id}:delete`;
  };
  const [teamsHeaderCtxMenu, setTeamsHeaderCtxMenu] = createSignal<RowMenuPosition | null>(null);

  return {
    agentCtxMenu, agentsHeaderCtxMenu, workgroupsHeaderCtxMenu, loopCtxMenu,
    loopsHeaderCtxMenu, teamsHeaderCtxMenu, deletingLoop, loopDeleteError,
    currentLoopDeleteInProgress,
    controls: {
      setAgentCtxMenu, setAgentsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu, setLoopCtxMenu,
      setLoopsHeaderCtxMenu, setTeamsHeaderCtxMenu, loopActionInProgress,
      setLoopActionInProgress, setLoopDeleteError, setDeletingLoop,
    },
  };
}

export function createProjectMenus(
  proj: { path: string },
  {
    setShowCtxMenu, setTeamCtxMenu, setWgCtxMenu, groupCreateWgPath, setGroupCreateWgPath,
    groupCreateName, setGroupCreateName, groupMenuError, setGroupMenuError,
  }: MenuState,
  {
    setAgentCtxMenu, setAgentsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu, setLoopCtxMenu,
    setLoopsHeaderCtxMenu, setTeamsHeaderCtxMenu, loopActionInProgress,
    setLoopActionInProgress, setLoopDeleteError, setDeletingLoop,
  }: ReturnType<typeof createProjectMenuState>["controls"],
  { compiledGroups, groupsConfig }: GroupFilters,
  {
    setNewLoopTarget,
    restartReplicaSessionCore,
  }: Pick<ProjectActions, "setNewLoopTarget" | "restartReplicaSessionCore">
) {
  const {
    cleanupCtx, listenForDismiss, setReplicaCtxMenu, setReplicaMenuOrigin, resetGroupMenuState,
    closeRepoFlyout, closeReplicaCtxMenu, repositoryPosition, groupPosition, actionPosition,
    titlePosition, replicaPosition,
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

  const { resolveWorkgroupSessionId, renderAddToGroupItem } = createGroupMenu({
    compiledGroups, setGroupMenuError, proj, groupsConfig, groupCreateName, groupMenuError,
    groupCreateWgPath, setGroupCreateWgPath, setGroupCreateName, setNewLoopTarget,
    position: groupPosition,
  });

  const { resetTitleEditState, ...title } = createTaskTitle({
    resolveWorkgroupSessionId,
    position: titlePosition,
  });

  const { startCoManagedMenu, ...actions } = createReplicaActions({
    restartReplicaSessionCore,
    position: actionPosition,
  });

  const { resolveRepoRemotes, renderRepoMenuEntries } = createRepositoryMenu({
    openRepoFolder,
    position: repositoryPosition,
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

  const handleReplicaContextMenu = (
    e: MouseEvent,
    session: Session,
    wg: AcWorkgroup,
    replica: AcAgentReplica
  ) => {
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

  const handleReplicaInactiveContextMenu = (
    e: MouseEvent,
    wg: AcWorkgroup,
    replica: AcAgentReplica
  ) => {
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

  /** The menu of an agent's row, which depends on whether it has a session. */
  const openReplicaMenu = (e: MouseEvent, wg: AcWorkgroup, replica: AcAgentReplica) => {
    const session = findReplicaSession(wg, replica);
    if (session) handleReplicaContextMenu(e, session, wg, replica);
    else handleReplicaInactiveContextMenu(e, wg, replica);
  };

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

  return {
    cleanupCtx, listenForDismiss, replicaPosition, openMatrixFolder, openReplicaFolder,
    renderAddToGroupItem, title, actions, renderRepoMenuEntries, closeOtherMenus, deleteLoop,
    handleLoopContextMenu, handleRemoveProject, runProjectAction, handleTeamContextMenu,
    handleWgContextMenu, openReplicaMenu, openRowMenu,
  };
}
