import { Accessor, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcWorkgroup } from "../../../../shared/types";
import { WindowAPI } from "../../../../shared/ipc";
import BlockedMenuIcon from "../../BlockedMenuIcon";
import { projectStore } from "../../../stores/project";
import { roomHasBlockedMenu } from "../../room-session";
import type { RowMenuPosition } from "../rows/Identity";

interface ProjectHeaderProps {
  closeOtherMenus: () => void;
  setCtxMenuPos: (pos: RowMenuPosition) => void;
  setShowCtxMenu: (value: boolean) => void;
  projectAutomationId: () => string;
  fileDifference: Accessor<number | null>;
  proj: { path: string; folderName: string; workgroups: AcWorkgroup[] };
  isProjectPanelCollapsed: (projectPath: string) => boolean;
  toggleProjectPanelCollapsed: (projectPath: string) => void;
  fileDifferenceLabel: () => string;
  showCtxMenu: Accessor<boolean>;
  ctxMenuPos: Accessor<RowMenuPosition>;
  setNewAgentTarget: (value: { projectPath: string }) => void;
  setNewTeamTarget: (value: { projectPath: string }) => void;
  hasTeams: () => boolean;
  setNewWorkgroupTarget: (value: { projectPath: string }) => void;
  hasLoopTargets: () => boolean;
  setNewLoopTarget: (value: { projectPath: string }) => void;
  runProjectAction: (action: (path: string) => Promise<void>) => Promise<void>;
  handleRemoveProject: () => void;
  cleanupCtx: () => void;
  listenForDismiss: (dismiss: (event?: Event) => void) => void;
}

export function renderProjectHeader({
  closeOtherMenus,
  setCtxMenuPos,
  setShowCtxMenu,
  projectAutomationId,
  fileDifference,
  proj,
  isProjectPanelCollapsed,
  toggleProjectPanelCollapsed,
  fileDifferenceLabel,
  showCtxMenu,
  ctxMenuPos,
  setNewAgentTarget,
  setNewTeamTarget,
  hasTeams,
  setNewWorkgroupTarget,
  hasLoopTargets,
  setNewLoopTarget,
  runProjectAction,
  handleRemoveProject,
  cleanupCtx,
  listenForDismiss,
}: ProjectHeaderProps) {
  const handleProjectContextMenu = (e: MouseEvent) => {
    if (e.target instanceof Element && e.target.closest(".project-filter-row")) return;
    e.preventDefault();
    e.stopPropagation();
    cleanupCtx();
    closeOtherMenus();
    setCtxMenuPos({ x: e.clientX, y: e.clientY });
    setShowCtxMenu(true);
    const dismiss = (ev?: Event) => {
      if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
      setShowCtxMenu(false);
      cleanupCtx();
    };
    listenForDismiss(dismiss);
  };

  return (
    <>
      <div
        class="project-header"
        data-ac-testid={`project.header.${projectAutomationId()}`}
        classList={{
          "project-header--has-indicator":
            fileDifference() !== 0 || proj.workgroups.some(roomHasBlockedMenu),
        }}
        title={proj.path}
        onContextMenu={handleProjectContextMenu}
      >
        <button
          data-ac-testid={`project.header.${projectAutomationId()}.toggle`}
          type="button"
          class="project-header-main"
          title={proj.path}
          aria-expanded={!isProjectPanelCollapsed(proj.path)}
          onClick={() => toggleProjectPanelCollapsed(proj.path)}
        >
          <span
            class="ac-discovery-chevron"
            classList={{ collapsed: isProjectPanelCollapsed(proj.path) }}
          >
            &#x25BE;
          </span>
          <span class="project-title">Project: {proj.folderName}</span>
        </button>
        {/* The last level that can hide the chip: collapsing the
            project panel removes every row and every subgroup header, so
            this badge is the one that must survive. Deliberately a SIBLING
            of .project-header-main, not a child: inside that <button> it
            would join the collapse toggle's hit area and its accessible
            name, and a screen reader would read the badge as part of
            "toggle this project". Out here it stays a status indicator. */}
        <Show when={proj.workgroups.some(roomHasBlockedMenu)}>
          <span
            class="ac-wg-header-blocked-menu"
            classList={{ "project-header-indicator--last": fileDifference() === 0 }}
            data-ac-testid={`project.header.${projectAutomationId()}.blockedMenu`}
            title="A session is waiting on an interactive menu"
            aria-label="A session is waiting on an interactive menu"
          >
            <BlockedMenuIcon class="ac-wg-header-blocked-menu-icon" />
          </span>
        </Show>
        <Show when={fileDifference() !== 0}>
          <span
            class="project-file-difference project-header-indicator--last"
            data-ac-testid={`project.fileDifference.${projectAutomationId()}`}
            title={fileDifferenceLabel()}
            aria-label={fileDifferenceLabel()}
          >
            {fileDifference() === null ? "—" : String(fileDifference())}
          </span>
        </Show>
      </div>

      {/* Project context menu */}
      {showCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu" role="none"
            style={{ left: `${ctxMenuPos().x}px`, top: `${ctxMenuPos().y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button class="session-context-option"
              data-ac-testid={`project.action.newAgent.${projectAutomationId()}.projectMenu`}
              onClick={() => {
                setShowCtxMenu(false);
                setNewAgentTarget({ projectPath: proj.path });
              }}
            >
              New Agent
            </button>
            <button class="session-context-option"
              data-ac-testid={`project.action.newTeam.${projectAutomationId()}.projectMenu`}
              onClick={() => {
                setShowCtxMenu(false);
                setNewTeamTarget({ projectPath: proj.path });
              }}
            >
              New Team
            </button>
            <button class="session-context-option"
              data-ac-testid={`project.action.newRoom.${projectAutomationId()}.projectMenu`}
              classList={{ "context-option-disabled": !hasTeams() }}
              disabled={!hasTeams()}
              onClick={() => {
                if (!hasTeams()) return;
                setShowCtxMenu(false);
                setNewWorkgroupTarget({ projectPath: proj.path });
              }}
            >
              New Room
            </button>
            <button
              class="session-context-option"
              classList={{ "context-option-disabled": !hasLoopTargets() }}
              disabled={!hasLoopTargets()}
              onClick={() => {
                if (!hasLoopTargets()) return;
                setShowCtxMenu(false);
                setNewLoopTarget({ projectPath: proj.path });
              }}
              data-ac-testid={`loop.action.new.${projectAutomationId()}.projectMenu`}
            >
              New Loop
            </button>
            <div class="context-separator" />
            <button
              class="session-context-option"
              onClick={() => void runProjectAction(WindowAPI.openInExplorer)}
              data-ac-testid={`project.action.openFolder.${projectAutomationId()}`}
            >
              Open Project Folder
            </button>
            <button
              class="session-context-option"
              onClick={() => void runProjectAction(projectStore.archiveProject)}
              data-ac-testid={`project.action.archive.${projectAutomationId()}`}
            >
              Archive Project
            </button>
            <div class="context-separator" />
            <button
              class="session-context-option context-option-danger"
              data-ac-testid={`project.action.remove.${projectAutomationId()}`}
              onClick={handleRemoveProject}
            >
              Remove Project
            </button>
          </div>
        </Portal>
      )}
    </>
  );
}
