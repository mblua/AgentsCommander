import { Accessor, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { BlockerReport } from "../../../../shared/types";
import { EntityAPI } from "../../../../shared/ipc";
import { projectStore } from "../../../stores/project";
import { sessionsStore } from "../../../stores/sessions";
import { toastStore } from "../../../../shared/stores/toasts";
import SessionItem, { type SessionContextExtraAction } from "../../SessionItem";
import { automationIdPart } from "../../replica-repo-badges";
import { RowKeyProxy, onRowKey } from "../../RowKeyProxy";
import {
  MatrixFolderIcon,
  TrashIcon,
  AGENT_DELETE_PARTIAL_REMOVAL_PREFIX,
  formatAgentDeletePartialRemovalWarning,
  formatAgentDeleteBlockerError,
  type RowSection,
  type RowMenuPosition,
} from "./Identity";

type Agent = { name: string; path: string; preferredAgentId?: string };
type AgentMenu = RowMenuPosition & { agent: Agent };

interface AgentsRows extends RowSection {
  agentsCollapsedKey: string;
  filteredAgents: Accessor<Agent[]>;
  handleAgentClick: (agent: Agent) => void;
  agentDeleteAction: (agent: Agent) => SessionContextExtraAction;
  agentCtxMenu: Accessor<AgentMenu | null>;
  setAgentCtxMenu: (menu: AgentMenu | null) => void;
  openMatrixFolder: (path: string) => void;
  setNewAgentTarget: (target: { projectPath: string }) => void;
  deletingAgent: Accessor<Agent | null>;
  setDeletingAgent: (agent: Agent) => void;
  closeAgentDeleteModal: () => void;
  agentDeleteInProgress: Accessor<boolean>;
  setAgentDeleteInProgress: (busy: boolean) => void;
  agentDeleteError: Accessor<string>;
  setAgentDeleteError: (msg: string) => void;
  agentsHeaderCtxMenu: Accessor<RowMenuPosition | null>;
  setAgentsHeaderCtxMenu: (menu: RowMenuPosition | null) => void;
}

export function renderAgentsRows({
  proj,
  projectAutomationId,
  isPanelCollapsed,
  togglePanelCollapsed,
  filterActive,
  matchesFilterText,
  openRowMenu,
  agentsCollapsedKey,
  filteredAgents,
  handleAgentClick,
  agentDeleteAction,
  agentCtxMenu,
  setAgentCtxMenu,
  openMatrixFolder,
  setNewAgentTarget,
  deletingAgent,
  setDeletingAgent,
  closeAgentDeleteModal,
  agentDeleteInProgress,
  setAgentDeleteInProgress,
  agentDeleteError,
  setAgentDeleteError,
  agentsHeaderCtxMenu,
  setAgentsHeaderCtxMenu,
}: AgentsRows) {
  const handleAgentContextMenu = (e: MouseEvent, agent: Agent) =>
    openRowMenu(e, setAgentCtxMenu, { agent, x: e.clientX, y: e.clientY });
  const handleAgentsHeaderContextMenu = (e: MouseEvent) =>
    openRowMenu(e, setAgentsHeaderCtxMenu, { x: e.clientX, y: e.clientY });
  return (
    <>
      <Show
        when={
          sessionsStore.showCategories &&
          (!filterActive() || matchesFilterText("Agents") || filteredAgents().length > 0)
        }
      >
        <div class="ac-wg-group">
          <div
            class="ac-wg-header ac-wg-header--collapsible"
            role="none"
            onClick={() => togglePanelCollapsed(agentsCollapsedKey)}
            onKeyDown={onRowKey(() => togglePanelCollapsed(agentsCollapsedKey))}
            onContextMenu={handleAgentsHeaderContextMenu}
          >
            <RowKeyProxy label="Toggle Agents" />
            <span
              class="ac-discovery-chevron"
              classList={{ collapsed: isPanelCollapsed(agentsCollapsedKey) }}
            >
              &#x25BE;
            </span>
            <div class="ac-wg-header-text">
              <span class="ac-wg-name">Agents</span>
            </div>
          </div>
          <Show when={!isPanelCollapsed(agentsCollapsedKey)}>
            <Show
              when={filteredAgents().length > 0}
              fallback={<div class="ac-empty-hint">No agents</div>}
            >
              <For each={filteredAgents()}>
                {(agent) => {
                  const session = () => sessionsStore.findSessionByName(agent.name);
                  return (
                    <Show
                      when={session()}
                      fallback={
                        <div
                          class="replica-item"
                          role="none"
                          onClick={() => handleAgentClick(agent)}
                          onKeyDown={onRowKey(() => handleAgentClick(agent))}
                          onContextMenu={(e) => handleAgentContextMenu(e, agent)}
                          title={agent.path}
                        >
                          <RowKeyProxy label={agent.name} />
                          <div class="session-item-status offline" />
                          <div class="replica-item-info">
                            <span class="replica-item-name">
                              {agent.name.slice(agent.name.lastIndexOf("/") + 1)}
                            </span>
                          </div>
                        </div>
                      }
                    >
                      {(s) => (
                        <SessionItem
                          session={s()}
                          isActive={s().id === sessionsStore.activeId}
                          extraContextAction={agentDeleteAction(agent)}
                          historyProjectPath={proj.path}
                        />
                      )}
                    </Show>
                  );
                }}
              </For>
            </Show>
          </Show>
        </div>
      </Show>

      {/* Agent item context menu */}
      {agentCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${agentCtxMenu()!.x}px`, top: `${agentCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={
                `agent.action.matrixFolder` + `.${automationIdPart(agentCtxMenu()!.agent.path)}`
              }
              class="session-context-option"
              onClick={() => {
                const menu = agentCtxMenu();
                if (menu) void openMatrixFolder(menu.agent.path);
              }}
              title={agentCtxMenu()!.agent.path}
            >
              <MatrixFolderIcon /> Open Matrix folder
            </button>
            <button
              class="session-context-option context-option-danger"
              onClick={() => {
                const menu = agentCtxMenu();
                if (menu) setDeletingAgent({ name: menu.agent.name, path: menu.agent.path });
                setAgentCtxMenu(null);
              }}
              data-ac-testid={`agent.action.delete.${automationIdPart(agentCtxMenu()!.agent.path)}`}
              data-ac-role="menuitem"
            >
              <TrashIcon /> Delete
            </button>
          </div>
        </Portal>
      )}

      {/* Agents header context menu */}
      {agentsHeaderCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{
              left: `${agentsHeaderCtxMenu()!.x}px`,
              top: `${agentsHeaderCtxMenu()!.y}px`,
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={`project.action.newAgent.${projectAutomationId()}.agentsHeader`}
              class="session-context-option"
              onClick={() => {
                setAgentsHeaderCtxMenu(null);
                setNewAgentTarget({ projectPath: proj.path });
              }}
            >
              New Agent
            </button>
          </div>
        </Portal>
      )}

      {/* Delete agent confirmation */}
      {deletingAgent() && (
        <Portal>
          <div class="modal-overlay">
            <div
              class="agent-modal"
              style={{ "max-width": "360px" }}
              data-ac-testid={`agent.delete.dialog.${automationIdPart(deletingAgent()!.path)}`}
            >
              <div class="agent-modal-header">
                <span class="agent-modal-title">Delete Agent</span>
              </div>
              <div class="new-agent-form">
                <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                  Delete agent{" "}
                  <strong>
                    {deletingAgent()!.name.slice(deletingAgent()!.name.lastIndexOf("/") + 1)}
                  </strong>
                  ? This will remove the agent matrix, its room replicas, and team assignments.
                  This action cannot be undone.
                </p>
                <Show when={agentDeleteError()}>
                  <div
                    class="new-agent-error"
                    data-ac-testid={`agent.delete.error.${automationIdPart(deletingAgent()!.path)}`}
                  >
                    {agentDeleteError()}
                  </div>
                </Show>
              </div>
              <div class="new-agent-footer">
                <button
                  class="new-agent-cancel-btn"
                  onClick={closeAgentDeleteModal}
                  data-ac-testid={`agent.delete.cancel.${automationIdPart(deletingAgent()!.path)}`}
                >
                  Cancel
                </button>
                <button
                  class="new-agent-create-btn"
                  style={{ background: "var(--danger, #c0392b)" }}
                  disabled={agentDeleteInProgress()}
                  data-ac-testid={`agent.delete.confirm.${automationIdPart(deletingAgent()!.path)}`}
                  onClick={async () => {
                    if (agentDeleteInProgress()) return;
                    setAgentDeleteInProgress(true);
                    const agent = deletingAgent()!;
                    try {
                      await EntityAPI.deleteAgentMatrix(proj.path, agent.path);
                      await projectStore.reloadProject(proj.path);
                    } catch (e: unknown) {
                      console.error("delete_agent_matrix failed:", e);
                      const msg =
                        typeof e === "string"
                          ? e
                          : ((e as Error | null | undefined)?.message ??
                            "Failed to delete agent");
                      if (msg.startsWith(AGENT_DELETE_PARTIAL_REMOVAL_PREFIX)) {
                        toastStore.warning(formatAgentDeletePartialRemovalWarning(msg), {
                          durationMs: null,
                        });
                        closeAgentDeleteModal();
                        await projectStore.reloadProject(proj.path);
                        return;
                      }
                      if (msg.startsWith("BLOCKERS:")) {
                        try {
                          const report = JSON.parse(
                            msg.slice("BLOCKERS:".length),
                          ) as BlockerReport;
                          setAgentDeleteError(formatAgentDeleteBlockerError(report));
                        } catch (parseErr) {
                          console.error(
                            "Failed to parse BLOCKERS: payload for agent delete:",
                            parseErr,
                          );
                          setAgentDeleteError(
                            "Agent is locked, but the blocker report could not be parsed. " +
                              "Try again.",
                          );
                        }
                      } else {
                        setAgentDeleteError(msg);
                      }
                      setAgentDeleteInProgress(false);
                      return;
                    }
                    closeAgentDeleteModal();
                  }}
                >
                  {agentDeleteInProgress() ? "Deleting..." : "Delete"}
                </button>
              </div>
            </div>
          </div>
        </Portal>
      )}
    </>
  );
}
