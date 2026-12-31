import { Accessor, Show } from "solid-js";
import { Portal } from "solid-js/web";
import type { AcWorkgroup, AcLoopSummary } from "../../../../shared/types";
import { LoopAPI } from "../../../../shared/ipc";
import { automationIdPart } from "../../replica-repo-badges";
interface RoomDialogsProps {
  wgCtxMenu: Accessor<{ wg: AcWorkgroup; x: number; y: number } | null>;
  setDeletingWg: (value: AcWorkgroup) => void;
  setWgCtxMenu: (value: null) => void;
  loopCtxMenu: Accessor<{ loop: AcLoopSummary; x: number; y: number } | null>;
  loopActionInProgress: Accessor<string | null>;
  setLoopCtxMenu: (value: null) => void;
  runLoopAction: (
    loop: AcLoopSummary,
    action: "run" | "toggle" | "delete",
    task: () => Promise<AcLoopSummary | null>,
  ) => Promise<void>;
  proj: { path: string };
  projectAutomationId: () => string;
  setEditingLoopTarget: (value: { projectPath: string; loopId: string }) => void;
  setLoopDeleteError: (value: string) => void;
  setDeletingLoop: (value: AcLoopSummary) => void;
  deletingLoop: Accessor<AcLoopSummary | null>;
  loopDeleteError: Accessor<string>;
  closeLoopDeleteModal: () => void;
  currentLoopDeleteInProgress: () => boolean;
  deleteLoop: (loop: AcLoopSummary) => Promise<void>;
  cleanupCtx: () => void;
}

export function renderRoomDialogs({
  wgCtxMenu,
  setDeletingWg,
  setWgCtxMenu,
  loopCtxMenu,
  loopActionInProgress,
  setLoopCtxMenu,
  runLoopAction,
  proj,
  projectAutomationId,
  setEditingLoopTarget,
  setLoopDeleteError,
  setDeletingLoop,
  deletingLoop,
  loopDeleteError,
  closeLoopDeleteModal,
  currentLoopDeleteInProgress,
  deleteLoop,
  cleanupCtx,
}: RoomDialogsProps) {
  return (
    <>
      {/* WG context menu */}
      {wgCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${wgCtxMenu()!.x}px`, top: `${wgCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              data-ac-testid={`workgroup.action.delete.${automationIdPart(wgCtxMenu()!.wg.path)}`}
              class="session-context-option context-option-danger"
              onClick={() => {
                cleanupCtx();
                const menu = wgCtxMenu();
                if (menu) setDeletingWg(menu.wg);
                setWgCtxMenu(null);
              }}
            >
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
                stroke-linejoin="round"
                style={{ "flex-shrink": "0" }}
                aria-hidden="true"
              >
                <polyline points="3 6 5 6 21 6" />
                <path
                  d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"
                />
              </svg>
              Delete Room
            </button>
          </div>
        </Portal>
      )}

      {/* Loop context menu */}
      {loopCtxMenu() && (
        <Portal>
          <div
            class="session-context-menu"
            role="none"
            style={{ left: `${loopCtxMenu()!.x}px`, top: `${loopCtxMenu()!.y}px` }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              class="session-context-option"
              disabled={loopActionInProgress() === `${loopCtxMenu()!.loop.id}:run`}
              onClick={async () => {
                const menu = loopCtxMenu();
                setLoopCtxMenu(null);
                cleanupCtx();
                if (!menu) return;
                await runLoopAction(menu.loop, "run", async () => {
                  const details = await LoopAPI.runNow(proj.path, menu.loop.id);
                  return details.summary;
                });
              }}
              data-ac-testid={
                `loop.action.runNow.${projectAutomationId()}.${automationIdPart(
                  loopCtxMenu()!.loop.id
                )}`
              }
            >
              Run Now
            </button>
            <button
              class="session-context-option"
              onClick={() => {
                const menu = loopCtxMenu();
                setLoopCtxMenu(null);
                cleanupCtx();
                if (menu)
                  setEditingLoopTarget({ projectPath: proj.path, loopId: menu.loop.id });
              }}
              data-ac-testid={
                `loop.action.edit.${projectAutomationId()}.${automationIdPart(
                  loopCtxMenu()!.loop.id
                )}`
              }
            >
              Edit
            </button>
            <button
              class="session-context-option"
              disabled={loopActionInProgress() === `${loopCtxMenu()!.loop.id}:toggle`}
              onClick={async () => {
                const menu = loopCtxMenu();
                setLoopCtxMenu(null);
                cleanupCtx();
                if (!menu) return;
                await runLoopAction(menu.loop, "toggle", async () => {
                  const details = await LoopAPI.setEnabled(
                    proj.path,
                    menu.loop.id,
                    !menu.loop.enabled,
                  );
                  return details.summary;
                });
              }}
              data-ac-testid={
                `loop.action.toggle.${projectAutomationId()}.${automationIdPart(
                  loopCtxMenu()!.loop.id
                )}`
              }
            >
              {loopCtxMenu()!.loop.enabled ? "Disable" : "Enable"}
            </button>
            <div class="context-separator" />
            <button
              class="session-context-option context-option-danger"
              disabled={!!loopActionInProgress()}
              onClick={() => {
                const menu = loopCtxMenu();
                setLoopCtxMenu(null);
                cleanupCtx();
                if (!menu || loopActionInProgress()) return;
                setLoopDeleteError("");
                setDeletingLoop(menu.loop);
              }}
              data-ac-testid={
                `loop.action.delete.${projectAutomationId()}.${automationIdPart(
                  loopCtxMenu()!.loop.id
                )}`
              }
            >
              Delete Loop
            </button>
          </div>
        </Portal>
      )}

      {/* Delete Loop confirmation */}
      {deletingLoop() && (
        <Portal>
          <div class="modal-overlay">
            <div
              class="agent-modal"
              style={{ "max-width": "360px" }}
              data-ac-testid={
                `loop.delete.dialog.${projectAutomationId()}.${automationIdPart(
                  deletingLoop()!.id
                )}`
              }
            >
              <div class="agent-modal-header">
                <span class="agent-modal-title">Delete Loop</span>
              </div>
              <div class="new-agent-form">
                <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                  Delete Loop <strong>{deletingLoop()!.name}</strong>? This will remove the Loop
                  configuration and scheduled delivery state. This action cannot be undone.
                </p>
                <Show when={loopDeleteError()}>
                  <div class="new-agent-error">{loopDeleteError()}</div>
                </Show>
              </div>
              <div class="new-agent-footer">
                <button
                  class="new-agent-cancel-btn"
                  onClick={closeLoopDeleteModal}
                  disabled={currentLoopDeleteInProgress()}
                  data-ac-testid={
                    `loop.delete.cancel.${projectAutomationId()}.${automationIdPart(
                      deletingLoop()!.id
                    )}`
                  }
                >
                  Cancel
                </button>
                <button
                  class="new-agent-create-btn"
                  style={{ background: "var(--danger, #c0392b)" }}
                  disabled={!!loopActionInProgress()}
                  onClick={() => {
                    const loop = deletingLoop();
                    if (!loop || loopActionInProgress()) return;
                    void deleteLoop(loop);
                  }}
                  data-ac-testid={
                    `loop.delete.confirm.${projectAutomationId()}.${automationIdPart(
                      deletingLoop()!.id
                    )}`
                  }
                >
                  {currentLoopDeleteInProgress() ? "Deleting..." : "Delete"}
                </button>
              </div>
            </div>
          </div>
        </Portal>
      )}
    </>
  );
}
