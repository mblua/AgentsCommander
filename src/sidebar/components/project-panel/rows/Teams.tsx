import { Accessor, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcTeam } from "../../../../shared/types";
import { projectPanelCollapseKey } from "../../../stores/project-collapse";
import { sessionsStore } from "../../../stores/sessions";
import { automationIdPart } from "../../replica-repo-badges";
import { RowKeyProxy, onRowKey } from "../../RowKeyProxy";
import { teamMemberDisplayLabel, type RowSection, type RowMenuPosition } from "./Identity";

interface TeamsRows extends RowSection {
  teamsCollapsedKey: string;
  filteredTeams: Accessor<AcTeam[]>;
  filteredTeamMembers: (team: AcTeam) => string[];
  handleTeamContextMenu: (e: MouseEvent, team: AcTeam) => void;
  setNewTeamTarget: (target: { projectPath: string }) => void;
  teamsHeaderCtxMenu: Accessor<RowMenuPosition | null>;
  setTeamsHeaderCtxMenu: (menu: RowMenuPosition | null) => void;
}

export function renderTeamsRows({
  proj,
  projectAutomationId,
  isPanelCollapsed,
  togglePanelCollapsed,
  filterActive,
  matchesFilterText,
  openRowMenu,
  teamsCollapsedKey,
  filteredTeams,
  filteredTeamMembers,
  handleTeamContextMenu,
  setNewTeamTarget,
  teamsHeaderCtxMenu,
  setTeamsHeaderCtxMenu,
}: TeamsRows) {
  const handleTeamsHeaderContextMenu = (e: MouseEvent) =>
    openRowMenu(e, setTeamsHeaderCtxMenu, { x: e.clientX, y: e.clientY });

  return (
    <>
      <Show
        when={
          sessionsStore.showCategories &&
          (!filterActive() || matchesFilterText("Teams") || filteredTeams().length > 0)
        }
      >
        <div class="ac-wg-group">
          <div
            class="ac-wg-header ac-wg-header--collapsible"
            role="none"
            onClick={() => togglePanelCollapsed(teamsCollapsedKey)}
            onKeyDown={onRowKey(() => togglePanelCollapsed(teamsCollapsedKey))}
            onContextMenu={handleTeamsHeaderContextMenu}
          >
            <RowKeyProxy label="Toggle Teams" />
            <span
              class="ac-discovery-chevron"
              classList={{ collapsed: isPanelCollapsed(teamsCollapsedKey) }}
            >
              &#x25BE;
            </span>
            <div class="ac-wg-header-text">
              <span class="ac-wg-name">Teams</span>
            </div>
          </div>
          <Show when={!isPanelCollapsed(teamsCollapsedKey)}>
            <Show
              when={filteredTeams().length > 0}
              fallback={<div class="ac-empty-hint">No teams</div>}
            >
              <For each={filteredTeams()}>
                {(team) => {
                  const teamCollapsedKey = projectPanelCollapseKey(proj.path, "team", team.name);
                  const teamCollapsed = () => isPanelCollapsed(teamCollapsedKey, true);
                  const visibleTeamMembers = () => filteredTeamMembers(team);
                  const teamIdPart = () =>
                    `${projectAutomationId()}.${automationIdPart(team.name)}`;
                  return (
                    <div class="ac-team-group">
                      <div
                        class="ac-team-header"
                        data-ac-role="row"
                        role="none"
                        data-ac-testid={`team.header.${teamIdPart()}`}
                        data-ac-state={teamCollapsed() ? "collapsed" : "expanded"}
                        onClick={() => togglePanelCollapsed(teamCollapsedKey, true)}
                        onKeyDown={onRowKey(() => togglePanelCollapsed(teamCollapsedKey, true))}
                        onContextMenu={(e) => handleTeamContextMenu(e, team)}
                      >
                        <RowKeyProxy label={`Toggle ${team.name}`} />
                        <span
                          class="ac-discovery-chevron"
                          classList={{ collapsed: teamCollapsed() }}
                        >
                          &#x25BE;
                        </span>
                        <span class="ac-team-name">{team.name}</span>
                        <span class="ac-team-count">{visibleTeamMembers().length}</span>
                      </div>
                      <Show when={!teamCollapsed()}>
                        <div class="ac-team-members">
                          <For each={visibleTeamMembers()}>
                            {(agentName) => (
                              <div
                                class="ac-team-member"
                                data-ac-role="row"
                                title={agentName}
                                data-ac-testid={
                                  `team.member.${teamIdPart()}` +
                                  `.${automationIdPart(agentName)}`
                                }
                                data-ac-detail={teamMemberDisplayLabel(agentName)}
                              >
                                <span class="ac-team-member-name">
                                  {teamMemberDisplayLabel(agentName)}
                                </span>
                                <Show when={agentName === team.coordinator}>
                                  <span class="ac-discovery-badge coord">orchestrator</span>
                                </Show>
                              </div>
                            )}
                          </For>
                        </div>
                      </Show>
                    </div>
                  );
                }}
              </For>
            </Show>
          </Show>
        </div>
      </Show>

      {/* Teams header context menu */}
      {teamsHeaderCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${teamsHeaderCtxMenu()!.x}px`, top: `${teamsHeaderCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={`project.action.newTeam.${projectAutomationId()}.teamsHeader`}
              class="session-context-option"
              onClick={() => {
                setTeamsHeaderCtxMenu(null);
                setNewTeamTarget({ projectPath: proj.path });
              }}
            >
              New Team
            </button>
          </div>
        </Portal>
      )}
    </>
  );
}

interface TeamMenu {
  proj: { path: string };
  projectAutomationId: Accessor<string>;
  teamCtxMenu: Accessor<{ team: AcTeam; x: number; y: number } | null>;
  setTeamCtxMenu: (menu: null) => void;
  setEditingTeamTarget: (target: { projectPath: string; teamName: string }) => void;
  setDeletingTeam: (team: AcTeam) => void;
}
export function renderTeamMenu({
  proj,
  projectAutomationId,
  teamCtxMenu,
  setTeamCtxMenu,
  setEditingTeamTarget,
  setDeletingTeam,
}: TeamMenu) {
  return (
    <>
      {/* Team context menu */}
      {teamCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${teamCtxMenu()!.x}px`, top: `${teamCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={
                `team.action.edit.${projectAutomationId()}` +
                `.${automationIdPart(teamCtxMenu()!.team.name)}`
              }
              class="session-context-option"
              onClick={() => {
                const menu = teamCtxMenu();
                if (menu) {
                  setEditingTeamTarget({
                    projectPath: proj.path,
                    teamName: menu.team.name,
                  });
                }
                setTeamCtxMenu(null);
              }}
            >
              Edit Team
            </button>
            <button
              data-ac-testid={
                `team.action.delete.${projectAutomationId()}` +
                `.${automationIdPart(teamCtxMenu()!.team.name)}`
              }
              class="session-context-option context-option-danger"
              onClick={() => {
                const menu = teamCtxMenu();
                if (menu) setDeletingTeam(menu.team);
                setTeamCtxMenu(null);
              }}
            >
              Delete Team
            </button>
          </div>
        </Portal>
      )}
    </>
  );
}
