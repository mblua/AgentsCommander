import { Accessor, createEffect, createMemo, createSignal, on, onCleanup, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcWorkgroup } from "../../../../shared/types";
import { WindowAPI } from "../../../../shared/ipc";
import { useQuestionBoardCounts } from "../../../../shared/question-board-counts";
import BlockedMenuIcon from "../../BlockedMenuIcon";
import { projectStore } from "../../../stores/project";
import { projectKey, QuestionCount } from "../../ReplicaBadges";
import { roomHasBlockedMenu } from "../../room-session";
import {
  getProjectColor,
  onProjectColorReconnect,
  onProjectColorUpdated,
  pendingProjectColor,
  projectColorStyle,
  setProjectColor,
  type ProjectColor as Color,
} from "../../../../shared/project-color";
import { ProjectColor } from "./ProjectColor";
import { CONTEXT_MENU_VIEWPORT_MARGIN, type RowMenuPosition } from "../rows/Identity";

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
  const [color, setColor] = createSignal<Color | null>(null);
  const [failed, setFailed] = createSignal(false);
  const pending = createMemo(() => pendingProjectColor(proj.path));
  const questionCounts = useQuestionBoardCounts();
  const questionsKey = createMemo(() => projectKey(proj.path));
  const questions = createMemo(() => questionCounts().projects.get(questionsKey() ?? ""));

  createEffect(on(() => proj.path, (path) => {
    let disposed = false;
    let ready = false;
    let generation = 0;
    const stops: (() => void)[] = [];
    setColor(null);
    setFailed(false);

    const refresh = async () => {
      if (disposed || !ready) return;
      const current = ++generation;
      try {
        const value = await getProjectColor(path);
        if (!disposed && current === generation) setColor(value);
      } catch {
        // Keep the last confirmed value, or the neutral initial label.
      }
    };
    const subscribe = async (registration: Promise<() => void>) => {
      try {
        const stop = await registration;
        if (disposed) stop();
        else stops.push(stop);
      } catch {
        // A missing subscription must not prevent the initial read.
      }
    };
    onCleanup(() => {
      disposed = true;
      for (const stop of stops) stop();
    });
    void Promise.all([
      subscribe(onProjectColorUpdated((updated) => {
        if (updated === path) void refresh();
      })),
      subscribe(onProjectColorReconnect(refresh)),
    ]).then(() => {
      ready = true;
      void refresh();
    });

    // Observe even a save started by the row that discovery just replaced.
    createEffect(on(pending, (save) => {
      if (!save) return;
      setFailed(false);
      const started = ++generation;
      void save.then(
        (value) => {
          if (!disposed && started === generation) setColor(value);
          void refresh();
        },
        () => {
          if (!disposed) setFailed(true);
          void refresh();
        },
      );
    }));
  }));

  let toggle!: HTMLButtonElement;
  let menu: HTMLDivElement | undefined;
  const reclamp = () => {
    if (!menu?.isConnected) return;
    const { width, height } = menu.getBoundingClientRect();
    const { x, y } = ctxMenuPos();
    const margin = CONTEXT_MENU_VIEWPORT_MARGIN;
    menu.style.left = Math.max(margin, Math.min(x, window.innerWidth - width - margin)) + "px";
    menu.style.top = Math.max(margin, Math.min(y, window.innerHeight - height - margin)) + "px";
  };
  const mountMenu = (element: HTMLDivElement) => {
    menu = element;
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(reclamp) : null;
    observer?.observe(element);
    window.addEventListener("resize", reclamp);
    onCleanup(() => {
      observer?.disconnect();
      window.removeEventListener("resize", reclamp);
      menu = undefined;
    });
  };
  const closeMenu = (restoreFocus: boolean) => {
    setShowCtxMenu(false);
    cleanupCtx();
    if (restoreFocus) toggle.focus();
  };
  const openMenu = (x: number, y: number) => {
    cleanupCtx();
    closeOtherMenus();
    setCtxMenuPos({ x, y });
    setShowCtxMenu(true);
    queueMicrotask(() => {
      reclamp();
      menu?.querySelector("button")?.focus({ preventScroll: true });
    });
    const dismiss = (ev?: Event) => {
      if (ev instanceof KeyboardEvent && ev.key !== "Escape") return;
      closeMenu(ev instanceof KeyboardEvent);
    };
    listenForDismiss(dismiss);
  };
  const handleProjectContextMenu = (e: MouseEvent) => {
    if (e.target instanceof Element && e.target.closest(".project-filter-row")) return;
    e.preventDefault();
    e.stopPropagation();
    openMenu(e.clientX, e.clientY);
  };

  return (
    <>
      <div
        class="project-header"
        data-ac-testid={`project.header.${projectAutomationId()}`}
        classList={{
          "project-header--has-indicator":
            fileDifference() !== 0 || !!questions() || proj.workgroups.some(roomHasBlockedMenu),
        }}
        title={proj.path}
        onContextMenu={handleProjectContextMenu}
      >
        <button
          data-ac-testid={`project.header.${projectAutomationId()}.toggle`}
          type="button"
          ref={toggle}
          class="project-header-main"
          onKeyDown={(event) => {
            if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
            event.preventDefault();
            event.stopPropagation();
            const rect = toggle.getBoundingClientRect();
            openMenu(rect.left, rect.bottom);
          }}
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
          <span class="project-title">
            <span style={projectColorStyle(color())}>Project</span>: {proj.folderName}
          </span>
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
            classList={{
              "project-header-indicator--last": fileDifference() === 0 && !questions(),
            }}
            data-ac-testid={`project.header.${projectAutomationId()}.blockedMenu`}
            title="A session is waiting on an interactive menu"
            aria-label="A session is waiting on an interactive menu"
          >
            <BlockedMenuIcon class="ac-wg-header-blocked-menu-icon" />
          </span>
        </Show>
        <Show when={questions()}>
          {(current) => (
            <QuestionCount
              scope="project"
              count={current().count}
              blocking={current().blocking}
              target={{ project: proj.folderName }}
              testId={`project.header.${projectAutomationId()}.questions`}
              lastIndicator={fileDifference() === 0}
            />
          )}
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
            ref={mountMenu}
            style={{ "min-width": "min(180px, calc(100vw - 16px))" }}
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
            <ProjectColor
              id={`project.action.color.${projectAutomationId()}`}
              color={color()}
              pending={!!pending()}
              failed={failed()}
              choose={(value) => void setProjectColor(proj.path, value)}
              close={() => closeMenu(true)}
              reclamp={reclamp}
            />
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
