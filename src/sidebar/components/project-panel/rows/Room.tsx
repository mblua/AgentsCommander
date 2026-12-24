import { Accessor, For, Show, createMemo } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcWorkgroup, AcAgentReplica } from "../../../../shared/types";
import { stripFrontmatter } from "../../../../shared/markdown";
import BlockedMenuIcon from "../../BlockedMenuIcon";
import { projectPanelCollapseKey } from "../../../stores/project-collapse";
import { sessionsStore } from "../../../stores/sessions";
import { automationIdPart } from "../../replica-repo-badges";
import { RowKeyProxy, onRowKey } from "../../RowKeyProxy";
import { replicaHasBlockedMenu, roomHasBlockedMenu, roomIsActive } from "../../room-session";
import type { createReplicaRenderer } from "./Replica";
import {
  isTaskClean,
  workgroupCollapseId,
  runningCoordinatorPeers,
  SidebarTaskLabel,
  type RowSection,
  type RowMenuPosition,
} from "./Identity";

interface RoomRows extends RowSection {
  coordinatorsCollapsedKey: string;
  selectedWorkgroupCollapsedKey: string;
  workgroupsCollapsedKey: string;
  filteredCoordinatorItems: Accessor<{ replica: AcAgentReplica; wg: AcWorkgroup }[]>;
  filteredReplicasForWorkgroup: (wg: AcWorkgroup, rowContext: string) => AcAgentReplica[];
  selectedWorkgroupVisible: Accessor<boolean>;
  selectedWorkgroup: Accessor<AcWorkgroup | null>;
  filteredWorkgroups: Accessor<AcWorkgroup[]>;
  handleWgContextMenu: (e: MouseEvent, wg: AcWorkgroup) => void;
  renderReplicaItem: ReturnType<typeof createReplicaRenderer>;
  hasTeams: Accessor<boolean>;
  setNewWorkgroupTarget: (target: { projectPath: string }) => void;
  workgroupsHeaderCtxMenu: Accessor<RowMenuPosition | null>;
  setWorkgroupsHeaderCtxMenu: (menu: RowMenuPosition | null) => void;
}

export function renderRoomRows({
  proj,
  projectAutomationId,
  isPanelCollapsed,
  togglePanelCollapsed,
  filterActive,
  matchesFilterText,
  openRowMenu,
  coordinatorsCollapsedKey,
  selectedWorkgroupCollapsedKey,
  workgroupsCollapsedKey,
  filteredCoordinatorItems,
  filteredReplicasForWorkgroup,
  selectedWorkgroupVisible,
  selectedWorkgroup,
  filteredWorkgroups,
  handleWgContextMenu,
  renderReplicaItem,
  hasTeams,
  setNewWorkgroupTarget,
  workgroupsHeaderCtxMenu,
  setWorkgroupsHeaderCtxMenu,
}: RoomRows) {
  const renderWorkgroupSubgroup = (wg: AcWorkgroup, rowContext: string) => {
    const wgCollapsedKey = projectPanelCollapseKey(
      proj.path,
      "workgroup",
      workgroupCollapseId(wg, rowContext),
    );
    const wgCollapsed = () => isPanelCollapsed(wgCollapsedKey);
    return (
      <div class="ac-wg-subgroup" classList={{ working: roomIsActive(proj.path, wg) }}>
        <div
          class="ac-wg-header ac-wg-header--collapsible"
          title={wg.path}
          role="none"
          onClick={() => togglePanelCollapsed(wgCollapsedKey)}
          onKeyDown={onRowKey(() => togglePanelCollapsed(wgCollapsedKey))}
          onContextMenu={(e) => handleWgContextMenu(e, wg)}
        >
          <RowKeyProxy label={`Toggle ${wg.name}`} />
          <span class="ac-discovery-chevron" classList={{ collapsed: wgCollapsed() }}>
            &#x25BE;
          </span>
          <div class="ac-wg-header-text">
            {/* Collapsing this subgroup hides the per-row chip, so
              the header has to carry the state itself. Presence only, no
              count, and it does not check wgCollapsed(): redundant while
              expanded is deliberate, and it is what makes the regex
              filter safe for free. */}
            <Show when={roomHasBlockedMenu(wg)}>
              <span
                class="ac-wg-header-blocked-menu"
                data-ac-testid={
                  `workgroup.header.blockedMenu.${automationIdPart(rowContext)}` +
                  `.${automationIdPart(wg.path)}`
                }
                title="A session is waiting on an interactive menu"
                aria-label="A session is waiting on an interactive menu"
              >
                <BlockedMenuIcon class="ac-wg-header-blocked-menu-icon" />
              </span>
            </Show>
            <span class="ac-wg-name">{wg.name}</span>
            <Show when={wg.taskTitle?.trim() || stripFrontmatter(wg.taskTitle ?? "").trim()}>
              {(text) => (
                <SidebarTaskLabel
                  class="ac-wg-task"
                  text={text()}
                  testId={
                    `workgroup.taskTitle.${projectAutomationId()}.${automationIdPart(rowContext)}`
                    + `.${automationIdPart(wg.name)}`
                  }
                  state={isTaskClean(wg.taskTitle) ? "clean" : "task"}
                />
              )}
            </Show>
          </div>
        </div>
        <Show when={!wgCollapsed()}>
          <For each={filteredReplicasForWorkgroup(wg, rowContext)}>
            {(replica) =>
              renderReplicaItem(replica, wg, undefined, undefined, undefined, rowContext)
            }
          </For>
        </Show>
      </div>
    );
  };

  const handleWorkgroupsHeaderContextMenu = (e: MouseEvent) =>
    openRowMenu(e, setWorkgroupsHeaderCtxMenu, { x: e.clientX, y: e.clientY });
  return (
    <>
      {/* Coordinators — own collapsible section; shown by styles that enable it via CSS */}
      {(() => {
        return (
          <Show when={filteredCoordinatorItems().length > 0}>
            <div class="coord-quick-access-group">
              <div
                class="ac-wg-header ac-wg-header--collapsible"
                role="none"
                onClick={() => togglePanelCollapsed(coordinatorsCollapsedKey)}
                onKeyDown={onRowKey(() => togglePanelCollapsed(coordinatorsCollapsedKey))}
              >
                <RowKeyProxy label="Toggle Orchestrators" />
                <span
                  class="ac-discovery-chevron"
                  classList={{ collapsed: isPanelCollapsed(coordinatorsCollapsedKey) }}
                >
                  &#x25BE;
                </span>
                <div class="ac-wg-header-text">
                  {/* Same rollup for the orchestrators quick
                group. This one reads the per-replica helper, not
                the workgroup-level one: the section is a flat
                list of coordinator rows drawn from many
                workgroups, so a sibling worker's blocked menu
                must not light it. */}
                  <Show
                    when={filteredCoordinatorItems().some((item) =>
                      replicaHasBlockedMenu(item.wg, item.replica),
                    )}
                  >
                    <span
                      class="ac-wg-header-blocked-menu"
                      data-ac-testid={`coordinators.header.${projectAutomationId()}.blockedMenu`}
                      title="A session is waiting on an interactive menu"
                      aria-label="A session is waiting on an interactive menu"
                    >
                      <BlockedMenuIcon class="ac-wg-header-blocked-menu-icon" />
                    </span>
                  </Show>
                  <span class="ac-wg-name">Orchestrators</span>
                </div>
                <span class="ac-team-count">{filteredCoordinatorItems().length}</span>
              </div>
              <Show when={!isPanelCollapsed(coordinatorsCollapsedKey)}>
                <div class="coord-quick-access">
                  <For each={filteredCoordinatorItems()}>
                    {(item) => {
                      const runningPeers = createMemo(() =>
                        runningCoordinatorPeers(item.wg, item.replica),
                      );
                      return renderReplicaItem(
                        item.replica, item.wg, item.wg.name, runningPeers,
                        item.wg.taskTitle, "quick");
                    }}
                  </For>
                </div>
              </Show>
            </div>
          </Show>
        );
      })()}
      {/* Selected Workgroup */}
      {(() => {
        return (
          <Show
            when={
              (sessionsStore.showCategories || sessionsStore.alwaysShowSelectedWorkgroup) &&
              selectedWorkgroupVisible()
            }
          >
            <div class="ac-wg-group">
              <div
                class="ac-wg-header ac-wg-header--collapsible"
                role="none"
                onClick={() => togglePanelCollapsed(selectedWorkgroupCollapsedKey)}
                onKeyDown={onRowKey(() => togglePanelCollapsed(selectedWorkgroupCollapsedKey))}
              >
                <RowKeyProxy label="Toggle Selected Room" />
                <span
                  class="ac-discovery-chevron"
                  classList={{ collapsed: isPanelCollapsed(selectedWorkgroupCollapsedKey) }}
                >
                  &#x25BE;
                </span>
                <div class="ac-wg-header-text">
                  <span class="ac-wg-name">Selected Room</span>
                </div>
                <span class="ac-team-count">{selectedWorkgroup() ? 1 : 0}</span>
              </div>
              <Show when={!isPanelCollapsed(selectedWorkgroupCollapsedKey)}>
                <Show
                  when={selectedWorkgroup()}
                  fallback={<div class="ac-empty-hint">No selected room</div>}
                >
                  <For each={[selectedWorkgroup()!]}>
                    {(wg) => renderWorkgroupSubgroup(wg, "selected")}
                  </For>
                </Show>
              </Show>
            </div>
          </Show>
        );
      })()}
      {/* Workgroups */}
      <Show
        when={
          sessionsStore.showCategories &&
          (!filterActive() || matchesFilterText("Rooms") || filteredWorkgroups().length > 0)
        }
      >
        <div class="ac-wg-group">
          <div
            class="ac-wg-header ac-wg-header--collapsible"
            role="none"
            onClick={() => togglePanelCollapsed(workgroupsCollapsedKey)}
            onKeyDown={onRowKey(() => togglePanelCollapsed(workgroupsCollapsedKey))}
            onContextMenu={handleWorkgroupsHeaderContextMenu}
          >
            <RowKeyProxy label="Toggle Rooms" />
            <span
              class="ac-discovery-chevron"
              classList={{ collapsed: isPanelCollapsed(workgroupsCollapsedKey) }}
            >
              &#x25BE;
            </span>
            <div class="ac-wg-header-text">
              <span class="ac-wg-name">Rooms</span>
            </div>
            <span class="ac-team-count">{filteredWorkgroups().length}</span>
          </div>
          <Show when={!isPanelCollapsed(workgroupsCollapsedKey)}>
            <Show
              when={filteredWorkgroups().length > 0}
              fallback={<div class="ac-empty-hint">No rooms</div>}
            >
              <For each={filteredWorkgroups()}>
                {(wg) => renderWorkgroupSubgroup(wg, "workgroups")}
              </For>
            </Show>
          </Show>
        </div>
      </Show>

      {/* Workgroups header context menu */}
      {workgroupsHeaderCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{
              left: `${workgroupsHeaderCtxMenu()!.x}px`,
              top: `${workgroupsHeaderCtxMenu()!.y}px`,
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={`project.action.newRoom.${projectAutomationId()}.roomsHeader`}
              class="session-context-option"
              classList={{ "context-option-disabled": !hasTeams() }}
              disabled={!hasTeams()}
              onClick={() => {
                if (!hasTeams()) return;
                setWorkgroupsHeaderCtxMenu(null);
                setNewWorkgroupTarget({ projectPath: proj.path });
              }}
            >
              New Room
            </button>
          </div>
        </Portal>
      )}
    </>
  );
}
