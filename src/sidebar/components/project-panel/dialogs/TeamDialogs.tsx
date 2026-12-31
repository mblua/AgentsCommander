import { Accessor, For, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type {
  AcWorkgroup,
  AcAgentReplica,
  AcTeam,
  BlockerReport,
} from "../../../../shared/types";
import { EntityAPI } from "../../../../shared/ipc";
import { projectStore } from "../../../stores/project";
import { normalizeBlockerReport } from "../../workgroup-delete-diagnostics";
import { automationIdPart } from "../../replica-repo-badges";
interface TeamDialogsProps {
  deletingWg: Accessor<AcWorkgroup | null>;
  activeReplicas: Accessor<AcAgentReplica[]>;
  wgDeleteError: Accessor<string>;
  wgDirtyRepos: Accessor<boolean>;
  wgConfirmText: Accessor<string>;
  setWgConfirmText: (value: string) => void;
  wgBlockers: Accessor<BlockerReport | null>;
  wgRetryInProgress: Accessor<boolean>;
  wgDeleteInProgress: Accessor<boolean>;
  retryWgDelete: () => Promise<void>;
  closeWgDeleteModal: () => void;
  setWgDeleteInProgress: (value: boolean) => void;
  nextRetryGen: () => number;
  retryGen: () => number;
  setWgLastForceUsed: (value: boolean) => void;
  proj: { path: string };
  applyWgDeleteFailure: (e: unknown, forceDelete: boolean, myGen: number) => void;
  deletingTeam: Accessor<AcTeam | null>;
  deleteError: Accessor<string>;
  projectAutomationId: () => string;
  closeTeamDeleteModal: () => void;
  deleteInProgress: Accessor<boolean>;
  setDeleteInProgress: (value: boolean) => void;
  setDeleteError: (value: string) => void;
}

export function renderTeamDialogs({
  deletingWg,
  activeReplicas,
  wgDeleteError,
  wgDirtyRepos,
  wgConfirmText,
  setWgConfirmText,
  wgBlockers,
  wgRetryInProgress,
  wgDeleteInProgress,
  retryWgDelete,
  closeWgDeleteModal,
  setWgDeleteInProgress,
  nextRetryGen,
  retryGen,
  setWgLastForceUsed,
  proj,
  applyWgDeleteFailure,
  deletingTeam,
  deleteError,
  projectAutomationId,
  closeTeamDeleteModal,
  deleteInProgress,
  setDeleteInProgress,
  setDeleteError,
}: TeamDialogsProps) {
  return (
    <>
      {/* Live + inactive Coding Agent pickers moved out of this row
          to the stable ProjectPanel scope (after the projects <For>) so a
          background refresh that re-creates the row no longer disposes an
          open picker. See the hoisted render blocks below. */}

      {/* Delete WG confirmation */}
      {deletingWg() && (
        <Portal>
          <div class="modal-overlay">
            <div class="agent-modal" style={{ "max-width": "360px" }}>
              <div class="agent-modal-header">
                <span class="agent-modal-title">Delete Room</span>
              </div>
              <div class="new-agent-form">
                <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                  Delete room <strong>{deletingWg()!.name}</strong>? This will remove the room
                  directory and all its contents. This action cannot be undone.
                </p>
                <Show when={activeReplicas().length > 0}>
                  <div
                    style={{
                      background: "var(--danger, #c0392b)",
                      color: "#fff",
                      padding: "10px 12px",
                      "border-radius": "6px",
                      "margin-top": "10px",
                      "font-size": "12px",
                      "line-height": "1.5",
                    }}
                  >
                    <strong>Cannot delete:</strong> the following sessions are still active:
                    <ul style={{ margin: "6px 0 6px 16px", padding: "0" }}>
                      <For each={activeReplicas()}>{(replica) => <li>{replica.name}</li>}</For>
                    </ul>
                    Close all active sessions first by hovering over each session and clicking
                    the <strong>✕</strong> button.
                  </div>
                </Show>
                <Show when={wgDeleteError()}>
                  <div class="new-agent-error">{wgDeleteError()}</div>
                </Show>
                <Show when={wgDirtyRepos()}>
                  <div style={{ "margin-top": "10px" }}>
                    <label
                      style={{
                        "font-size": "12px",
                        opacity: 0.8,
                        display: "block",
                        "margin-bottom": "6px",
                      }}
                    >
                      To delete anyway, type <strong>{deletingWg()!.name}</strong> below:
                    </label>
                    <input
                      data-ac-testid={
                        `workgroup.delete.confirmInput` +
                        `.${automationIdPart(deletingWg()!.path)}`
                      }
                      type="text"
                      class="new-agent-input"
                      placeholder={deletingWg()!.name}
                      value={wgConfirmText()}
                      onInput={(e) => setWgConfirmText(e.currentTarget.value)}
                      spellcheck={false}
                      autocomplete="off"
                    />
                  </div>
                </Show>
                <Show when={wgBlockers()}>
                  {(r) => {
                    const normalized = () => normalizeBlockerReport(r());
                    const liveSessions = () => normalized().liveSessions;
                    const externalProcesses = () => normalized().externalProcesses;
                    const ignoredExited = () => normalized().ignoredExited;
                    const rawDeleteError = () => normalized().rawDeleteError;
                    const rmError = () => normalized().restartManagerError?.message;
                    return (
                      <div
                        style={{
                          background: "var(--danger, #c0392b)",
                          color: "#fff",
                          padding: "10px 12px",
                          "border-radius": "6px",
                          "margin-top": "10px",
                          "font-size": "12px",
                          "line-height": "1.5",
                        }}
                      >
                        <strong>Cannot delete:</strong> Windows reported the room is locked.
                        <Show when={liveSessions().length > 0}>
                          <div style={{ "margin-top": "6px" }}>
                            <strong>Live AC sessions</strong>
                          </div>
                          <ul style={{ margin: "4px 0 6px 16px", padding: "0" }}>
                            <For each={liveSessions()}>
                              {(s) => (
                                <li>
                                  {s.agentName} <span style={{ opacity: 0.75 }}>({s.cwd})</span>
                                </li>
                              )}
                            </For>
                          </ul>
                        </Show>
                        <Show when={externalProcesses().length > 0}>
                          <div style={{ "margin-top": "6px" }}>
                            <strong>External processes</strong>
                          </div>
                          <ul style={{ margin: "4px 0 6px 16px", padding: "0" }}>
                            <For each={externalProcesses()}>
                              {(p) => (
                                <li>
                                  {p.name} (PID {p.pid})
                                  <Show when={p.cwd}>
                                    {(cwd) => (
                                      <div style={{ "font-size": "11px", opacity: 0.85 }}>
                                        CWD: {cwd()}
                                      </div>
                                    )}
                                  </Show>
                                  <Show when={p.files.length > 0}>
                                    <ul
                                      style={{
                                        margin: "2px 0 0 16px",
                                        padding: "0",
                                        "font-size": "11px",
                                        opacity: 0.85,
                                      }}
                                    >
                                      <For each={p.files}>{(f) => <li>{f}</li>}</For>
                                    </ul>
                                  </Show>
                                </li>
                              )}
                            </For>
                          </ul>
                        </Show>
                        <Show when={liveSessions().length === 0 && ignoredExited().length > 0}>
                          <div style={{ "margin-top": "6px", opacity: 0.9 }}>
                            Ignored {ignoredExited().length} exited AC session record
                            {ignoredExited().length === 1 ? "" : "s"}. These are not treated as
                            blockers.
                          </div>
                        </Show>
                        <Show when={rmError()}>
                          {(message) => (
                            <div style={{ "margin-top": "6px", opacity: 0.9 }}>
                              Restart Manager could not identify blockers:{" "}
                              <code>{message()}</code>
                            </div>
                          )}
                        </Show>
                        <Show when={!r().diagnosticAvailable && r().platform !== "windows"}>
                          <div style={{ "margin-top": "6px", opacity: 0.85 }}>
                            Diagnostic not available on this platform. Raw delete error:{" "}
                            <code>{rawDeleteError()}</code>
                          </div>
                        </Show>
                        <Show
                          when={
                            !r().diagnosticAvailable && r().platform === "windows" && rmError()
                          }
                        >
                          <div style={{ "margin-top": "6px", opacity: 0.85 }}>
                            Blocker identification failed. Raw delete error:{" "}
                            <code>{rawDeleteError()}</code>
                          </div>
                        </Show>
                        <Show
                          when={liveSessions().length === 0 && externalProcesses().length === 0}
                        >
                          <div style={{ "margin-top": "6px", opacity: 0.85 }}>
                            No live AC sessions or external blocker processes were identified.
                            Windows still rejected the delete probe. Raw delete error:{" "}
                            <code>{rawDeleteError()}</code>
                          </div>
                        </Show>
                        <Show
                          when={liveSessions().length > 0 || externalProcesses().length > 0}
                          fallback={
                            <div style={{ "margin-top": "8px" }}>
                              Close any app that may be using files in this room, then click{" "}
                              <strong>Retry</strong> below.
                            </div>
                          }
                        >
                          <div style={{ "margin-top": "8px" }}>
                            Close the listed sessions or quit the listed processes, then click{" "}
                            <strong>Retry</strong> below.
                          </div>
                        </Show>
                        <div
                          style={{
                            "margin-top": "10px",
                            display: "flex",
                            "justify-content": "flex-end",
                          }}
                        >
                          <button
                            data-ac-testid={
                              `workgroup.delete.retry.${automationIdPart(deletingWg()!.path)}`
                            }
                            class="new-agent-create-btn"
                            style={{
                              background: "#fff",
                              color: "var(--danger, #c0392b)",
                              "min-width": "84px",
                            }}
                            disabled={wgRetryInProgress() || wgDeleteInProgress()}
                            onClick={retryWgDelete}
                          >
                            {wgRetryInProgress() ? "Retrying…" : "Retry"}
                          </button>
                        </div>
                      </div>
                    );
                  }}
                </Show>
              </div>
              <div class="new-agent-footer">
                <button
                  data-ac-testid={`workgroup.delete.cancel.${automationIdPart(deletingWg()!.path)}`}
                  class="new-agent-cancel-btn"
                  onClick={closeWgDeleteModal}
                >
                  Cancel
                </button>
                <button
                  data-ac-testid={
                    `workgroup.delete.confirm.${automationIdPart(deletingWg()!.path)}`
                  }
                  class="new-agent-create-btn"
                  style={{ background: "var(--danger, #c0392b)" }}
                  disabled={
                    wgDeleteInProgress() ||
                    activeReplicas().length > 0 ||
                    (wgDirtyRepos() && wgConfirmText() !== deletingWg()!.name) ||
                    wgBlockers() !== null
                  }
                  onClick={async () => {
                    if (wgDeleteInProgress()) return;
                    if (activeReplicas().length > 0) return;
                    setWgDeleteInProgress(true);
                    const myGen = nextRetryGen();
                    const wg = deletingWg()!;
                    const forceDelete = wgDirtyRepos();
                    setWgLastForceUsed(forceDelete);
                    try {
                      await EntityAPI.deleteWorkgroup(proj.path, wg.name, forceDelete);
                      if (myGen !== retryGen()) return;
                      await projectStore.reloadProject(proj.path);
                      if (myGen !== retryGen()) return;
                    } catch (e: unknown) {
                      applyWgDeleteFailure(e, forceDelete, myGen);
                      return;
                    }
                    closeWgDeleteModal();
                  }}
                >
                  {wgDeleteInProgress() ? "Deleting..." : "Delete"}
                </button>
              </div>
            </div>
          </div>
        </Portal>
      )}

      {/* Delete team confirmation */}
      {deletingTeam() && (
        <Portal>
          <div class="modal-overlay">
            <div class="agent-modal" style={{ "max-width": "360px" }}>
              <div class="agent-modal-header">
                <span class="agent-modal-title">Delete Team</span>
              </div>
              <div class="new-agent-form">
                <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                  Delete team <strong>{deletingTeam()!.name}</strong>? This will remove the team
                  configuration and all associated rooms. This action cannot be undone.
                </p>
                <Show when={deleteError()}>
                  <div class="new-agent-error">{deleteError()}</div>
                </Show>
              </div>
              <div class="new-agent-footer">
                <button
                  data-ac-testid={
                    `team.delete.cancel.${projectAutomationId()}` +
                    `.${automationIdPart(deletingTeam()!.name)}`
                  }
                  class="new-agent-cancel-btn"
                  onClick={closeTeamDeleteModal}
                >
                  Cancel
                </button>
                <button
                  data-ac-testid={
                    `team.delete.confirm.${projectAutomationId()}` +
                    `.${automationIdPart(deletingTeam()!.name)}`
                  }
                  class="new-agent-create-btn"
                  style={{ background: "var(--danger, #c0392b)" }}
                  disabled={deleteInProgress()}
                  onClick={async () => {
                    if (deleteInProgress()) return;
                    setDeleteInProgress(true);
                    const team = deletingTeam()!;
                    try {
                      await EntityAPI.deleteTeam(proj.path, team.name);
                      await projectStore.reloadProject(proj.path);
                    } catch (e: unknown) {
                      console.error("delete_team failed:", e);
                      setDeleteError(
                        typeof e === "string"
                          ? e
                          : ((e as Error | null | undefined)?.message ??
                              "Failed to delete team"),
                      );
                      setDeleteInProgress(false);
                      return;
                    }
                    closeTeamDeleteModal();
                  }}
                >
                  {deleteInProgress() ? "Deleting..." : "Delete"}
                </button>
              </div>
            </div>
          </div>
        </Portal>
      )}
    </>
  );
}
