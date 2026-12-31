import { Component, For, Show, createSignal, onMount, onCleanup } from "solid-js";
import {
  onDiscoveryBranchUpdated, onCoordinatorClockUpdated, onCoordinatorAutoCloseChanged,
  onCoordinatorManualCloseChanged, onRemoteActivityUpdated,
} from "../../shared/ipc";
import { registerPanelSections } from "../room-reveal";
import { registerCoordinatorCloseModalHost } from "../stores/coordinator-close";
import { projectStore } from "../stores/project";
import { replicaVolatileStore } from "../stores/replica-volatile";
import { remoteActivityStore } from "../stores/remote-activity";
import { projectCollapseStore } from "../stores/project-collapse";
import { renderProject } from "./project-panel/project/Project";
import { renderProjectDialogs } from "./project-panel/dialogs/ProjectDialogs";
import {
  createProjectSessions,
  type PendingLaunch,
  type AgentNotice,
  type RestartPrompt,
} from "./project-panel/project/ProjectSessions";

export {
  PROJECT_PANEL_COLLAPSE_KEY_SEP,
  projectPanelCollapseKey,
  type ProjectPanelCollapseSection,
} from "../stores/project-collapse";
export { isTaskClean, RESTART_TIMEOUT_MS } from "./project-panel/rows/Identity";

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
  const [agentMatrixNotice, setAgentMatrixNotice] = createSignal<AgentNotice | null>(null);
  const [collapsedByKey, setCollapsedByKey] = createSignal<Record<string, boolean>>({});
  const isPanelCollapsed = (key: string, defaultCollapsed = false) =>
    collapsedByKey()[key] ?? defaultCollapsed;
  const togglePanelCollapsed = (key: string, defaultCollapsed = false) => {
    setCollapsedByKey((prev) => ({
      ...prev,
      [key]: !(prev[key] ?? defaultCollapsed),
    }));
  };

  onCleanup(registerPanelSections({ isPanelCollapsed, togglePanelCollapsed }));

  const isProjectPanelCollapsed = (projectPath: string) =>
    projectCollapseStore.isProjectCollapsed(projectPath);
  const toggleProjectPanelCollapsed = (projectPath: string) =>
    projectCollapseStore.toggleProjectCollapsed(projectPath);

  const [restartPrompt, setRestartPrompt] = createSignal<RestartPrompt | null>(null);
  const { refreshLoopTargetAlerts, projectActions, dialogActions } = createProjectSessions({
    setPendingLaunch, setAgentMatrixNotice, restartPrompt, setRestartPrompt,
  });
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
        {(proj) =>
          renderProject(
            proj,
            {
              isPanelCollapsed, togglePanelCollapsed, isProjectPanelCollapsed,
              toggleProjectPanelCollapsed,
            },
            projectActions
          )
        }
      </For>
      {renderProjectDialogs(
        {
          pendingLaunch, setPendingLaunch, agentMatrixNotice, setAgentMatrixNotice,
          restartPrompt, setRestartPrompt,
        },
        dialogActions
      )}
    </>
  );
};

export default ProjectPanel;
