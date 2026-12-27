import { Show, createSignal, onCleanup } from "solid-js";
import { ProjectAPI } from "../../../../shared/ipc";
import { automationIdPart } from "../../replica-repo-badges";
import { createReplicaRenderer } from "../rows/Replica";
import { renderRoomRows } from "../rows/Room";
import { renderLoopsRows } from "../rows/Loops";
import { renderAgentsRows } from "../rows/Agents";
import { renderTeamsRows, renderTeamMenu } from "../rows/Teams";
import { renderProjectHeader } from "../header/ProjectHeader";
import { renderRoomDialogs } from "../dialogs/RoomDialogs";
import { renderReplicaMenu } from "../menus/ReplicaMenu";
import { renderTeamDialogs } from "../dialogs/TeamDialogs";
import { registerRoomMenu } from "../../../room-opener";
import type { ProjectState } from "../../../stores/project";
import type { ProjectActions } from "./ProjectSessions";
import { createProjectState } from "./ProjectState";
import { createProjectDeletion } from "./ProjectDeletion";
import { createProjectFilters } from "./ProjectFilters";
import { createProjectGroups } from "./ProjectGroups";
import { createProjectMenus, createProjectMenuState } from "./ProjectMenus";

interface ProjectCollapse {
  isPanelCollapsed: (key: string, defaultCollapsed?: boolean) => boolean;
  togglePanelCollapsed: (key: string, defaultCollapsed?: boolean) => void;
  isProjectPanelCollapsed: (path: string) => boolean;
  toggleProjectPanelCollapsed: (path: string) => void;
}

export function renderProject(
  proj: ProjectState,
  {
    isPanelCollapsed, togglePanelCollapsed, isProjectPanelCollapsed,
    toggleProjectPanelCollapsed,
  }: ProjectCollapse,
  {
    setNewAgentTarget, setNewTeamTarget, setNewWorkgroupTarget, setNewLoopTarget,
    setEditingLoopTarget, setEditingTeamTarget, setReplicaCodingAgentTarget,
    setInactiveCodingAgentTarget, restartReplicaSessionCore, handleReplicaClick,
    handleAgentClick,
  }: ProjectActions
) {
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
        setFileDifference(
          typeof count === "number" && Number.isSafeInteger(count) && count >= 0 ? count : null
        );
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
  const fileDifferenceLabel = () =>
    fileDifference() === null
      ? "File difference from origin/main unavailable"
      : String(fileDifference()) + " files differ from origin/main, including untracked files";

  const {
    showCtxMenu, ctxMenuPos, setCtxMenuPos, teamCtxMenu, deleteError, deleteInProgress,
    wgCtxMenu, wgDeleteError, wgDeleteInProgress, wgDirtyRepos, wgConfirmText, wgBlockers,
    deletion, menus,
  } = createProjectState();
  const {
    deletingTeam, setDeletingTeam, setDeleteError, setDeleteInProgress, deletingWg,
    setDeletingWg, setWgDeleteInProgress, setWgConfirmText, wgRetryInProgress,
    setWgLastForceUsed, retryGen, nextRetryGen,
  } = deletion;
  const { setShowCtxMenu, setTeamCtxMenu, setWgCtxMenu } = menus;
  const {
    agentCtxMenu, agentsHeaderCtxMenu, workgroupsHeaderCtxMenu, loopCtxMenu,
    loopsHeaderCtxMenu, teamsHeaderCtxMenu, deletingLoop, loopDeleteError,
    currentLoopDeleteInProgress, controls,
  } = createProjectMenuState();
  const {
    setAgentCtxMenu, setAgentsHeaderCtxMenu, setWorkgroupsHeaderCtxMenu, setLoopCtxMenu,
    setLoopsHeaderCtxMenu, setTeamsHeaderCtxMenu, loopActionInProgress,
    setLoopActionInProgress, setLoopDeleteError, setDeletingLoop,
  } = controls;

  const {
    deletingAgent, setDeletingAgent, agentDeleteError, setAgentDeleteError,
    agentDeleteInProgress, setAgentDeleteInProgress, closeAgentDeleteModal, agentDeleteAction,
    closeWgDeleteModal, closeTeamDeleteModal, closeLoopDeleteModal, applyWgDeleteFailure,
    retryWgDelete, activeReplicas,
  } = createProjectDeletion(proj, deletion, {
    deletingLoop, currentLoopDeleteInProgress, setLoopDeleteError, setDeletingLoop,
  });
  const {
    resolveReplicaAgentLabel, resolveReplicaAgentId, resolveReplicaProfileBadge,
    filteredReplicasForWorkgroup, filteredTeamMembers, filteredWorkgroups, filteredAgents,
    filteredTeams, selectedWorkgroupVisible, filteredLoops, loopStatusText, coordinators,
    groups,
  } = createProjectFilters(proj);
  const { filterActive, matchesFilterText } = coordinators;
  const {
    cleanupCtx, listenForDismiss, replicaPosition, openMatrixFolder, openReplicaFolder,
    renderAddToGroupItem, title, actions, renderRepoMenuEntries, closeOtherMenus, deleteLoop,
    handleLoopContextMenu, handleRemoveProject, runProjectAction, handleTeamContextMenu,
    handleWgContextMenu, openReplicaMenu, openRowMenu,
  } = createProjectMenus(proj, menus, controls, groups, {
    setNewLoopTarget,
    restartReplicaSessionCore,
  });
  onCleanup(registerRoomMenu(proj.path, (event, wg) => {
    const orchestrator = wg.agents.find((agent) => agent.isCoordinator);
    if (orchestrator) openReplicaMenu(event, wg, orchestrator);
  }));
  const projectAutomationId = () => automationIdPart(proj.path);

  const {
    hasTeams, coordinatorsCollapsedKey, selectedWorkgroupCollapsedKey, workgroupsCollapsedKey,
    loopsCollapsedKey, agentsCollapsedKey, teamsCollapsedKey, hasLoopTargets,
    selectedWorkgroup, filteredCoordinatorItems, runLoopAction,
  } = createProjectGroups(proj, coordinators, loopActionInProgress, setLoopActionInProgress);

  const renderReplicaItem = createReplicaRenderer({
    proj, resolveReplicaAgentLabel, resolveReplicaAgentId, resolveReplicaProfileBadge,
    handleReplicaClick, openReplicaMenu, restartReplicaSession: actions.restartReplicaSession,
  });

  const rowSection = {
    proj, projectAutomationId, isPanelCollapsed, togglePanelCollapsed, filterActive,
    matchesFilterText, openRowMenu,
  };

  return (
    <div class="project-panel">
      {renderProjectHeader({
        closeOtherMenus, setCtxMenuPos, setShowCtxMenu, projectAutomationId, fileDifference,
        proj, isProjectPanelCollapsed, toggleProjectPanelCollapsed, fileDifferenceLabel,
        showCtxMenu, ctxMenuPos, setNewAgentTarget, setNewTeamTarget, hasTeams,
        setNewWorkgroupTarget, hasLoopTargets, setNewLoopTarget, runProjectAction,
        handleRemoveProject, cleanupCtx, listenForDismiss,
      })}
      {/* Entity-creation + edit-loop modals moved out of this row to
          the stable ProjectPanel scope (after the projects <For>) so a
          background refresh that re-creates the row no longer disposes an
          open modal. See ProjectDialogs. */}

      <Show when={!isProjectPanelCollapsed(proj.path)}>
        <div class="project-content">
          {renderRoomRows({
            ...rowSection,
            coordinatorsCollapsedKey, selectedWorkgroupCollapsedKey, workgroupsCollapsedKey,
            filteredCoordinatorItems, filteredReplicasForWorkgroup,
            selectedWorkgroupVisible: () => selectedWorkgroupVisible(selectedWorkgroup()),
            selectedWorkgroup, filteredWorkgroups, handleWgContextMenu, renderReplicaItem,
            hasTeams, setNewWorkgroupTarget, workgroupsHeaderCtxMenu,
            setWorkgroupsHeaderCtxMenu,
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
            agentCtxMenu, setAgentCtxMenu, openMatrixFolder, setNewAgentTarget, deletingAgent,
            setDeletingAgent, closeAgentDeleteModal, agentDeleteInProgress,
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
        proj, projectAutomationId, teamCtxMenu, setTeamCtxMenu, setEditingTeamTarget,
        setDeletingTeam,
      })}

      {renderRoomDialogs({
        wgCtxMenu, setDeletingWg, setWgCtxMenu, loopCtxMenu, loopActionInProgress,
        setLoopCtxMenu, runLoopAction, proj, projectAutomationId, setEditingLoopTarget,
        setLoopDeleteError, setDeletingLoop, deletingLoop, loopDeleteError,
        closeLoopDeleteModal, currentLoopDeleteInProgress, deleteLoop, cleanupCtx,
      })}
      {renderReplicaMenu({
        setReplicaCodingAgentTarget, openReplicaFolder, openMatrixFolder,
        restartReplicaSessionCore, setInactiveCodingAgentTarget, proj, renderAddToGroupItem,
        renderRepoMenuEntries,
        position: replicaPosition,
        actions,
        title,
      })}
      {renderTeamDialogs({
        deletingWg, activeReplicas, wgDeleteError, wgDirtyRepos, wgConfirmText,
        setWgConfirmText, wgBlockers, wgRetryInProgress, wgDeleteInProgress, retryWgDelete,
        closeWgDeleteModal, setWgDeleteInProgress, nextRetryGen, retryGen, setWgLastForceUsed,
        proj, applyWgDeleteFailure, deletingTeam, deleteError, projectAutomationId,
        closeTeamDeleteModal, deleteInProgress, setDeleteInProgress, setDeleteError,
      })}
    </div>
  );
}
