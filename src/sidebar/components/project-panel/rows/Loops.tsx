import { Accessor, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcLoopSummary } from "../../../../shared/types";
import { sessionsStore } from "../../../stores/sessions";
import { automationIdPart } from "../../replica-repo-badges";
import { RowKeyProxy, onRowKey } from "../../RowKeyProxy";
import { type RowSection, type RowMenuPosition } from "./Identity";

interface LoopsRows extends RowSection {
  loopsCollapsedKey: string;
  filteredLoops: Accessor<AcLoopSummary[]>;
  loopStatusText: (loop: AcLoopSummary) => string;
  handleLoopContextMenu: (e: MouseEvent, loop: AcLoopSummary) => void;
  hasLoopTargets: Accessor<boolean>;
  setNewLoopTarget: (target: { projectPath: string }) => void;
  setEditingLoopTarget: (target: { projectPath: string; loopId: string }) => void;
  loopsHeaderCtxMenu: Accessor<RowMenuPosition | null>;
  setLoopsHeaderCtxMenu: (menu: RowMenuPosition | null) => void;
}

export function renderLoopsRows({
  proj,
  projectAutomationId,
  isPanelCollapsed,
  togglePanelCollapsed,
  filterActive,
  matchesFilterText,
  openRowMenu,
  loopsCollapsedKey,
  filteredLoops,
  loopStatusText,
  handleLoopContextMenu,
  hasLoopTargets,
  setNewLoopTarget,
  setEditingLoopTarget,
  loopsHeaderCtxMenu,
  setLoopsHeaderCtxMenu,
}: LoopsRows) {
  const handleLoopsHeaderContextMenu = (e: MouseEvent) =>
    openRowMenu(e, setLoopsHeaderCtxMenu, { x: e.clientX, y: e.clientY });

  const loopTestId = (loop: AcLoopSummary) =>
    `loop.row.${projectAutomationId()}.${automationIdPart(loop.id)}`;

  return (
    <>
      <Show
        when={
          sessionsStore.showCategories &&
          (!filterActive() || matchesFilterText("Loops") || filteredLoops().length > 0)
        }
      >
        <div class="ac-wg-group ac-loop-group">
          <div
            class="ac-wg-header ac-wg-header--collapsible"
            role="none"
            onClick={() => togglePanelCollapsed(loopsCollapsedKey)}
            onKeyDown={onRowKey(() => togglePanelCollapsed(loopsCollapsedKey))}
            onContextMenu={handleLoopsHeaderContextMenu}
            data-ac-testid={`project.loops.header.${projectAutomationId()}`}
          >
            <RowKeyProxy label="Toggle Loops" />
            <span
              class="ac-discovery-chevron"
              classList={{ collapsed: isPanelCollapsed(loopsCollapsedKey) }}
            >
              &#x25BE;
            </span>
            <div class="ac-wg-header-text">
              <span class="ac-wg-name">Loops</span>
            </div>
            <span class="ac-team-count">{filteredLoops().length}</span>
          </div>
          <Show when={!isPanelCollapsed(loopsCollapsedKey)}>
            <Show
              when={filteredLoops().length > 0}
              fallback={<div class="ac-empty-hint">No loops</div>}
            >
              <For each={filteredLoops()}>
                {(loop) => (
                  <div
                    class="ac-loop-row"
                    role="none"
                    classList={{
                      "ac-loop-row-disabled": !loop.enabled,
                      "ac-loop-row-pending": !!loop.pendingDueAt,
                      "ac-loop-row-missed": loop.lastResult?.kind === "missedWhileClosed",
                    }}
                    onClick={() =>
                      setEditingLoopTarget({ projectPath: proj.path, loopId: loop.id })
                    }
                    onKeyDown={onRowKey(() =>
                      setEditingLoopTarget({ projectPath: proj.path, loopId: loop.id }),
                    )}
                    onContextMenu={(e) => handleLoopContextMenu(e, loop)}
                    title={loop.promptPreview}
                    data-ac-testid={loopTestId(loop)}
                    data-ac-state={[
                      loop.enabled ? "enabled" : "loop-disabled",
                      loop.pendingDueAt ? "pending" : "",
                    ]
                      .filter(Boolean)
                      .join(" ")}
                  >
                    <RowKeyProxy label={`Edit loop ${loop.promptPreview}`} />
                    <div class="ac-loop-main">
                      <span class="ac-loop-name">{loop.name}</span>
                      <span class="ac-loop-target">{loop.workgroup}</span>
                    </div>
                    <div class="ac-loop-meta">
                      <span>{loop.expr}</span>
                      <Show when={loop.pendingDueAt}>
                        <span class="ac-discovery-badge pending">pending</span>
                      </Show>
                      <Show when={!loop.enabled}>
                        <span class="ac-discovery-badge disabled">disabled</span>
                      </Show>
                    </div>
                    <div class="ac-loop-status">{loopStatusText(loop)}</div>
                  </div>
                )}
              </For>
            </Show>
          </Show>
        </div>
      </Show>

      {/* Loops header context menu */}
      {loopsHeaderCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${loopsHeaderCtxMenu()!.x}px`, top: `${loopsHeaderCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              class="session-context-option"
              classList={{ "context-option-disabled": !hasLoopTargets() }}
              disabled={!hasLoopTargets()}
              onClick={() => {
                if (!hasLoopTargets()) return;
                setLoopsHeaderCtxMenu(null);
                setNewLoopTarget({ projectPath: proj.path });
              }}
              data-ac-testid={`loop.action.new.${projectAutomationId()}`}
            >
              New Loop
            </button>
          </div>
        </Portal>
      )}
    </>
  );
}
