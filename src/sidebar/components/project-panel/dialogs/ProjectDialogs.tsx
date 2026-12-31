import { type Accessor, Show } from "solid-js";
import { Portal } from "solid-js/web";
import {
  pendingCoordinatorClose, setPendingCoordinatorClose, confirmPendingCoordinatorClose,
} from "../../../stores/coordinator-close";
import { projectStore } from "../../../stores/project";
import { sessionsStore } from "../../../stores/sessions";
import { isWgReplicaPath, shouldOfferRestartAfterAssign } from "../../../../shared/profile-utils";
import NewEntityAgentModal from "../../NewEntityAgentModal";
import NewTeamModal from "../../NewTeamModal";
import NewWorkgroupModal from "../../NewWorkgroupModal";
import NewLoopModal from "../../NewLoopModal";
import EditLoopModal from "../../EditLoopModal";
import LoopTargetMissingModal from "../../LoopTargetMissingModal";
import AgentPickerModal from "../../AgentPickerModal";
import RestartPromptModal from "../../RestartPromptModal";
import AgentMatrixNoticeModal from "../../AgentMatrixNoticeModal";
import { UnleashPromptHost } from "../../ReplicaSessionActions";
import { UnleashInitHost } from "../../UnleashInit";
import { launchReplica, replicaScopeContext } from "../../replica-launch";
import EditTeamModal from "../../EditTeamModal";
import { replicaSessionName } from "../../room-session";
import type {
  AgentNotice, PendingLaunch, RestartPrompt, DialogActions,
} from "../project/ProjectSessions";

interface ProjectDialogsProps {
  pendingLaunch: Accessor<PendingLaunch | null>;
  setPendingLaunch: (launch: PendingLaunch | null) => void;
  agentMatrixNotice: Accessor<AgentNotice | null>;
  setAgentMatrixNotice: (notice: AgentNotice | null) => void;
  restartPrompt: Accessor<RestartPrompt | null>;
  setRestartPrompt: (prompt: RestartPrompt | null) => void;
}

export function renderProjectDialogs(
  {
    pendingLaunch, setPendingLaunch, agentMatrixNotice, setAgentMatrixNotice, restartPrompt,
    setRestartPrompt,
  }: ProjectDialogsProps,
  {
    editingTeamTarget, closeEditTeamModal, restarting, restartError, setRestartError,
    applyRestartPrompt, dismissRestartPrompt, newAgentTarget, setNewAgentTarget, newTeamTarget,
    setNewTeamTarget, newWorkgroupTarget, setNewWorkgroupTarget, newLoopTarget,
    setNewLoopTarget, loopTargetAlerts, loopTargetOpenErrors, loopTargetBusyLoopId,
    openLoopConfigFromAlert, disableLoopFromAlert, dismissLoopTargetNotice,
    editingLoopResolved, setEditingLoopTarget, refreshLoopTargetAlerts,
    replicaCodingAgentTarget, setReplicaCodingAgentTarget, livePickerScopeContext,
    restartReplicaSessionCore, inactiveCodingAgentResolved, setInactiveCodingAgentTarget,
    findProjectByPath,
  }: DialogActions
) {
  const isResetCleanClose = () => pendingCoordinatorClose()?.mode === "reset-clean-close";
  return (
    <>
      {/* Entity-creation / edit-loop modals + coding-agent pickers hoisted
        out of the projects <For> so a background discovery refresh (which
        replaces row objects and disposes their local signals) cannot tear them
        down mid-interaction. Each resolves its live project / loop / session
        data from the stable identity carried in its target signal. Mirrors the
        editingTeamTarget / pendingLaunch precedent below. */}
      {/* Gated on findProjectByPath (like the New Workgroup / New Loop / Edit Loop
        blocks below) — not just the raw target signal — so the modal auto-closes
        if its project is removed, matching the old row-disposal behavior and
        keeping all five entity-creation modals consistent. */}
      <Show when={findProjectByPath(newAgentTarget()?.projectPath)}>
        {(proj) => (
          <Portal>
            <NewEntityAgentModal
              projectPath={proj().path}
              onClose={() => setNewAgentTarget(null)}
            />
          </Portal>
        )}
      </Show>
      <Show when={findProjectByPath(newTeamTarget()?.projectPath)}>
        {(proj) => (
          <Portal>
            <NewTeamModal projectPath={proj().path} onClose={() => setNewTeamTarget(null)} />
          </Portal>
        )}
      </Show>
      <Show when={findProjectByPath(newWorkgroupTarget()?.projectPath)}>
        {(proj) => (
          <Portal>
            <NewWorkgroupModal
              projectPath={proj().path}
              teams={proj().teams}
              onClose={() => setNewWorkgroupTarget(null)}
            />
          </Portal>
        )}
      </Show>
      <Show when={findProjectByPath(newLoopTarget()?.projectPath)}>
        {(proj) => (
          <Portal>
            <NewLoopModal
              projectPath={proj().path}
              workgroups={proj().workgroups}
              initial={newLoopTarget()?.initial}
              onClose={() => setNewLoopTarget(null)}
            />
          </Portal>
        )}
      </Show>
      <Show when={loopTargetAlerts().length > 0}>
        <Portal>
          <LoopTargetMissingModal
            alerts={loopTargetAlerts()}
            openErrors={loopTargetOpenErrors()}
            busyLoopId={loopTargetBusyLoopId()}
            onOpenConfig={(alert) => void openLoopConfigFromAlert(alert)}
            onDisable={(alert) => void disableLoopFromAlert(alert)}
            onDismiss={dismissLoopTargetNotice}
          />
        </Portal>
      </Show>
      <Show when={editingLoopResolved()}>
        {(resolved) => (
          <Portal>
            <EditLoopModal
              projectPath={resolved().proj.path}
              workgroups={resolved().proj.workgroups}
              loop={resolved().loop}
              onClose={() => {
                setEditingLoopTarget(null);
                void refreshLoopTargetAlerts();
              }}
            />
          </Portal>
        )}
      </Show>
      {/* Coding Agent picker for a live (green/red) replica session. Resolves all
        session data live by stable sessionId, so a refresh updates it in place. */}
      {replicaCodingAgentTarget() && (
        <Portal>
          <AgentPickerModal
            sessionName={replicaCodingAgentTarget()!.sessionName}
            agentPath={
              sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)
                ?.workingDirectory
            }
            currentAgentId={
              sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)
                ?.agentId
            }
            explicitCurrentAgentId={
              sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)
                ?.agentId
            }
            currentRequestedProfile={
              sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)
                ?.requestedProfile
            }
            scopeContext={livePickerScopeContext()}
            disableRedundantReplicaAssign
            targetProfileOutdated={
              sessionsStore.sessions.find((s) => s.id === replicaCodingAgentTarget()!.sessionId)
                ?.profileOutdated
            }
            onSelect={async (selection) => {
              const target = replicaCodingAgentTarget();
              setReplicaCodingAgentTarget(null);
              if (!target) return;
              const session = sessionsStore.sessions.find((s) => s.id === target.sessionId);
              if (!isWgReplicaPath(session?.workingDirectory)) {
                await restartReplicaSessionCore(
                  target.sessionId,
                  selection.agent.id,
                  selection.requestedProfile
                );
                return;
              }
              if (shouldOfferRestartAfterAssign(selection, session)) {
                const slash = target.sessionName.lastIndexOf("/");
                setRestartError("");
                setRestartPrompt({
                  sessionId: target.sessionId,
                  replicaName:
                    slash >= 0 ? target.sessionName.slice(slash + 1) : target.sessionName,
                  agentId: selection.agent.id,
                  agentLabel: selection.agent.label,
                  requestedProfile: selection.requestedProfile,
                });
              }
            }}
            onClose={() => setReplicaCodingAgentTarget(null)}
          />
        </Portal>
      )}
      {/* Coding Agent picker for a gray/red (not-running) replica — pick what
        launches before first launch / relaunch, without starting the agent
        (#545). For a WG replica the picker writes the selection through the
        backend. #710: the live wg/replica are re-resolved by path so a refresh
        keeps the picker open with fresh data. */}
      <Show when={inactiveCodingAgentResolved()}>
        {(resolved) => (
          <Portal>
            <AgentPickerModal
              sessionName={replicaSessionName(resolved().wg, resolved().replica)}
              agentPath={resolved().replica.path}
              currentAgentId={
                resolved().replica.currentCodingAgentId ?? resolved().replica.preferredAgentId
              }
              explicitCurrentAgentId={resolved().replica.currentCodingAgentId ?? null}
              currentRequestedProfile={resolved().replica.currentProfile ?? null}
              scopeContext={replicaScopeContext(resolved().wg, resolved().replica)}
              disableRedundantReplicaAssign
              onSelect={async () => {
                const projectPath = resolved().proj.path;
                setInactiveCodingAgentTarget(null);
                await projectStore.reloadProject(projectPath);
              }}
              onClose={() => setInactiveCodingAgentTarget(null)}
            />
          </Portal>
        )}
      </Show>

      {/* Hoisted out of the project row so project refreshes that replace
        row objects do not dispose the edit modal or its unsaved local state. */}
      {editingTeamTarget() && (
        <Portal>
          <EditTeamModal
            projectPath={editingTeamTarget()!.projectPath}
            teamName={editingTeamTarget()!.teamName}
            onClose={closeEditTeamModal}
          />
        </Portal>
      )}

      {/* Coordinator manual-close confirmation. Hoisted to the stable
        ProjectPanel root (outside the projects <For>, like pendingLaunch) so a
        background discovery refresh that re-creates each <For> row cannot tear it
        down mid-decision. Driven by the module-level pendingCoordinatorClose
        signal set by requestCoordinatorClose(ById) when the team is busy. */}
      {pendingCoordinatorClose() && (
        <Portal>
          <div class="modal-overlay" data-ac-testid="coordinatorClose.modal">
            <div class="agent-modal" style={{ "max-width": "380px" }}>
              <div class="agent-modal-header">
                <span class="agent-modal-title">
                  {isResetCleanClose()
                    ? "Reset, clean, and close room?"
                    : "Close orchestrator?"}
                </span>
              </div>
              <div class="new-agent-form">
                <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                  <strong>{pendingCoordinatorClose()!.workingCount}</strong> team agent
                  {pendingCoordinatorClose()!.workingCount === 1 ? " is" : "s are"} still working.
                  {" "}
                  <Show
                    when={isResetCleanClose()}
                    fallback={
                      <>
                        Closing <strong>{pendingCoordinatorClose()!.name}</strong> will also close
                        the team.
                      </>
                    }
                  >
                    Continuing will mark <strong>{pendingCoordinatorClose()!.name}</strong> to
                    start fresh, clean TASK.md, and close the team.
                  </Show>
                </p>
              </div>
              <div class="new-agent-footer">
                <button
                  class="new-agent-cancel-btn"
                  data-ac-testid="coordinatorClose.cancel"
                  onClick={() => setPendingCoordinatorClose(null)}
                >
                  Cancel
                </button>
                <button
                  class="new-agent-create-btn"
                  style={{ background: "var(--danger, #c0392b)" }}
                  data-ac-testid="coordinatorClose.confirm"
                  onClick={() => void confirmPendingCoordinatorClose()}
                >
                  {isResetCleanClose() ? "Reset, clean & close" : "Close team"}
                </button>
              </div>
            </div>
          </div>
        </Portal>
      )}

      {/* Agent picker for agents/replicas without a preferredAgentId */}
      {pendingLaunch() && (
        <Portal>
          <AgentPickerModal
            sessionName={pendingLaunch()!.sessionName}
            agentPath={pendingLaunch()!.path}
            currentAgentId={pendingLaunch()!.currentAgentId}
            currentRequestedProfile={pendingLaunch()!.currentRequestedProfile}
            scopeContext={pendingLaunch()!.scopeContext}
            onSelect={async (selection) => {
              await launchReplica(
                pendingLaunch()!, selection.agent.id, selection.requestedProfile
              );
              setPendingLaunch(null);
            }}
            onClose={() => setPendingLaunch(null)}
          />
        </Portal>
      )}

      {/* An Agent Matrix row is not launchable. Rendered at the stable
        ProjectPanel root (outside the projects <For>, like pendingLaunch and the
        restart prompt) so a discovery refresh that re-creates the row cannot
        unmount the notice mid-read. */}
      {agentMatrixNotice() && (
        <Portal>
          <AgentMatrixNoticeModal
            name={agentMatrixNotice()!.name}
            path={agentMatrixNotice()!.path}
            onClose={() => setAgentMatrixNotice(null)}
          />
        </Portal>
      )}
      <UnleashPromptHost restart={restartReplicaSessionCore} />
      <UnleashInitHost />

      {/* Post-assign "Restart now?" prompt, rendered here at the stable
        ProjectPanel root (outside the projects <For>) so a background discovery
        refresh that replaces project references, re-creating each <For> row,
        cannot unmount it mid-decision. It closes only on Later / Restart now /
        overlay click. */}
      {restartPrompt() && (
        <Portal>
          <RestartPromptModal
            agentLabel={restartPrompt()!.agentLabel}
            replicaName={restartPrompt()!.replicaName}
            error={restartError()}
            busy={restarting()}
            onRestart={applyRestartPrompt}
            onLater={dismissRestartPrompt}
          />
        </Portal>
      )}
    </>
  );
}
