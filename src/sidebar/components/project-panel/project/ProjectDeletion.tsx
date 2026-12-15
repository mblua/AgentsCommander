import { type Accessor, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { AcLoopSummary, BlockerReport } from "../../../../shared/types";
import { EntityAPI } from "../../../../shared/ipc";
import { projectStore } from "../../../stores/project";
import type { SessionContextExtraAction } from "../../SessionItem";
import { automationIdPart } from "../../replica-repo-badges";
import { TrashIcon, getActiveReplicasForWg } from "../rows/Identity";
import type { DeletionState } from "./ProjectState";

interface LoopDeletion {
  deletingLoop: Accessor<AcLoopSummary | null>;
  currentLoopDeleteInProgress: Accessor<boolean>;
  setLoopDeleteError: (message: string) => void;
  setDeletingLoop: (loop: AcLoopSummary | null) => void;
}

export function createProjectDeletion(
  proj: { path: string },
  {
    deletingTeam, setDeletingTeam, setDeleteError, setDeleteInProgress, deletingWg,
    setDeletingWg, setWgDeleteError, setWgDeleteInProgress, setWgDirtyRepos, setWgConfirmText,
    setWgBlockers, wgRetryInProgress, setWgRetryInProgress, wgLastForceUsed,
    setWgLastForceUsed, retryGen, nextRetryGen,
  }: DeletionState,
  { deletingLoop, currentLoopDeleteInProgress, setLoopDeleteError, setDeletingLoop }: LoopDeletion
) {
  const [deletingAgent, setDeletingAgent] = createSignal<{ name: string; path: string } | null>(
    null
  );
  const [agentDeleteError, setAgentDeleteError] = createSignal("");
  const [agentDeleteInProgress, setAgentDeleteInProgress] = createSignal(false);
  const closeAgentDeleteModal = () => {
    setAgentDeleteError("");
    setAgentDeleteInProgress(false);
    setDeletingAgent(null);
  };
  const agentDeleteAction = (agent: {
    name: string;
    path: string;
  }): SessionContextExtraAction => ({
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
    nextRetryGen();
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
    if (myGen !== retryGen()) return;
    console.error("delete_workgroup failed:", e);
    const msg =
      typeof e === "string"
        ? e
        : ((e as Error | null | undefined)?.message ?? "Failed to delete room");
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
        setWgDeleteError(
          "Room is locked, but the blocker report could not be parsed. Try again."
        );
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
    const msg =
      typeof e === "string"
        ? e
        : ((e as Error | null | undefined)?.message ?? "Failed to delete room");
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
        setWgDeleteError(
          "Room is still locked, but the blocker report could not be parsed. Try again."
        );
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
      if (myGen !== retryGen()) return;
      await projectStore.reloadProject(proj.path);
      if (myGen !== retryGen()) return;
      closeWgDeleteModal();
    } catch (e: unknown) {
      if (myGen !== retryGen()) return;
      applyWgRetryFailure(e);
    }
  };
  const activeReplicas = createMemo(() => {
    const wg = deletingWg();
    return wg ? getActiveReplicasForWg(wg) : [];
  });

  return {
    deletingAgent, setDeletingAgent, agentDeleteError, setAgentDeleteError,
    agentDeleteInProgress, setAgentDeleteInProgress, closeAgentDeleteModal, agentDeleteAction,
    closeWgDeleteModal, closeTeamDeleteModal, closeLoopDeleteModal, applyWgDeleteFailure,
    retryWgDelete, activeReplicas,
  };
}
