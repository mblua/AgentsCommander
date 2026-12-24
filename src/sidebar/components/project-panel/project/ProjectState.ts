import { createSignal } from "solid-js";
import type { AcWorkgroup, AcTeam, BlockerReport } from "../../../../shared/types";

export function createProjectState() {
  const [showCtxMenu, setShowCtxMenu] = createSignal(false);
  const [ctxMenuPos, setCtxMenuPos] = createSignal({ x: 0, y: 0 });
  const [teamCtxMenu, setTeamCtxMenu] = createSignal<{
    team: AcTeam;
    x: number;
    y: number;
  } | null>(null);
  const [deletingTeam, setDeletingTeam] = createSignal<AcTeam | null>(null);
  const [deleteError, setDeleteError] = createSignal("");
  const [deleteInProgress, setDeleteInProgress] = createSignal(false);
  const [wgCtxMenu, setWgCtxMenu] = createSignal<{
    wg: AcWorkgroup;
    x: number;
    y: number;
  } | null>(null);
  const [deletingWg, setDeletingWg] = createSignal<AcWorkgroup | null>(null);
  const [wgDeleteError, setWgDeleteError] = createSignal("");
  const [wgDeleteInProgress, setWgDeleteInProgress] = createSignal(false);
  const [wgDirtyRepos, setWgDirtyRepos] = createSignal(false);
  const [wgConfirmText, setWgConfirmText] = createSignal("");
  const [wgBlockers, setWgBlockers] = createSignal<BlockerReport | null>(null);
  const [wgRetryInProgress, setWgRetryInProgress] = createSignal(false);
  const [wgLastForceUsed, setWgLastForceUsed] = createSignal(false);
  let generation = 0;
  const retryGen = () => generation;
  const nextRetryGen = () => ++generation;
  const [groupCreateWgPath, setGroupCreateWgPath] = createSignal<string | null>(null);
  const [groupCreateName, setGroupCreateName] = createSignal("");
  const [groupMenuError, setGroupMenuError] = createSignal("");

  return {
    showCtxMenu, ctxMenuPos, setCtxMenuPos, teamCtxMenu, deleteError, deleteInProgress,
    wgCtxMenu, wgDeleteError, wgDeleteInProgress, wgDirtyRepos, wgConfirmText, wgBlockers,
    deletion: {
      deletingTeam, setDeletingTeam, setDeleteError, setDeleteInProgress, deletingWg,
      setDeletingWg, setWgDeleteError, setWgDeleteInProgress, setWgDirtyRepos,
      setWgConfirmText, setWgBlockers, wgRetryInProgress, setWgRetryInProgress,
      wgLastForceUsed, setWgLastForceUsed, retryGen, nextRetryGen,
    },
    menus: {
      setShowCtxMenu, setTeamCtxMenu, setWgCtxMenu, groupCreateWgPath, setGroupCreateWgPath,
      groupCreateName, setGroupCreateName, groupMenuError, setGroupMenuError,
    },
  };
}

export type DeletionState = ReturnType<typeof createProjectState>["deletion"];
export type MenuState = ReturnType<typeof createProjectState>["menus"];
