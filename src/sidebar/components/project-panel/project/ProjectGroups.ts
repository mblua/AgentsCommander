import { type Accessor, createMemo } from "solid-js";
import type { AcWorkgroup, AcAgentReplica, AcLoopSummary } from "../../../../shared/types";
import { projectStore, type ProjectState } from "../../../stores/project";
import { projectPanelCollapseKey } from "../../../stores/project-collapse";
import { sessionsStore } from "../../../stores/sessions";
import { findReplicaSession as replicaSession } from "../../room-session";
import { coordinatorItemKey, runningCoordinatorPeers } from "../rows/Identity";
import type { CoordinatorFilters } from "./ProjectFilters";

export function createProjectGroups(
  proj: ProjectState,
  {
    groupVisibleWorkgroups, filterActive, matchesFilterText, workgroupOwnMatches,
    replicaMatches,
  }: CoordinatorFilters,
  loopActionInProgress: Accessor<string | null>,
  setLoopActionInProgress: (action: string | null) => void
) {
  const hasTeams = () => proj.teams.length > 0;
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
      sessionsStore.recordCoordinatorVisibleOrder(
        proj.path,
        naturalItems.map(coordinatorItemKey)
      );
      return naturalItems;
    }

    const naturalByKey = new Map(naturalItems.map((item) => [coordinatorItemKey(item), item]));
    const visibleKeys = sessionsStore.coordinatorVisibleOrder(
      proj.path,
      naturalItems.map(coordinatorItemKey)
    );
    const visibleItems = visibleKeys
      .map((key) => naturalByKey.get(key))
      .filter((item): item is { replica: AcAgentReplica; wg: AcWorkgroup } => item !== undefined);
    sessionsStore.recordCoordinatorVisibleOrder(proj.path, visibleKeys);
    return visibleItems;
  });
  const selectedCoordinatorItem = createMemo(
    () =>
      coordinatorItems().find(
        (item) => replicaSession(item.wg, item.replica)?.id === sessionsStore.activeId
      ) ?? null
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
    return proj.workgroups.find((w) => w.name === prev.name) ?? null;
  });

  const filteredCoordinatorItems = createMemo(() => {
    const items = coordinatorItems();
    if (!filterActive()) return items;
    return items.filter(
      (item) =>
        workgroupOwnMatches(item.wg) ||
        replicaMatches(item.replica, item.wg, item.wg.name, item.wg.taskTitle) ||
        // "RUNNING" is deliberately part of this match text even though the chip
        // no longer renders the word, so the filter keeps answering
        // "which teams have someone working right now".
        matchesFilterText(
          runningCoordinatorPeers(item.wg, item.replica)
            .map((peer) => `${peer.name} RUNNING`)
            .join(" ")
        )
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

  return {
    hasTeams, coordinatorsCollapsedKey, selectedWorkgroupCollapsedKey, workgroupsCollapsedKey,
    loopsCollapsedKey, agentsCollapsedKey, teamsCollapsedKey, hasLoopTargets,
    selectedWorkgroup, filteredCoordinatorItems, runLoopAction,
  };
}
