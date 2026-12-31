import { createSignal } from "solid-js";
import type { Session } from "../../shared/types";
import { SessionAPI } from "../../shared/ipc";
import {
  ResetCleanCloseAPI,
  type ResetCleanCloseOutcome,
} from "../../shared/reset-clean-close";
import { toastStore } from "../../shared/stores/toasts";
import { projectStore } from "./project";
import { sessionsStore } from "./sessions"; // sidebar->sidebar, mirrors team-idle-watcher.ts

export type CoordinatorCloseMode = "close" | "reset-clean-close";

export interface PendingCoordinatorClose {
  sessionId: string;
  name: string;
  workingCount: number;
  mode?: CoordinatorCloseMode;
  workgroupPath?: string;
}

const [pendingCoordinatorClose, setPendingCoordinatorClose] =
  createSignal<PendingCoordinatorClose | null>(null);
export { pendingCoordinatorClose, setPendingCoordinatorClose };

const [resetCleanCloseInFlightIds, setResetCleanCloseInFlightIds] =
  createSignal<ReadonlySet<string>>(new Set());

function addResetCleanCloseInFlight(sessionId: string): void {
  setResetCleanCloseInFlightIds((prev) => {
    const next = new Set(prev);
    next.add(sessionId);
    return next;
  });
}

function removeResetCleanCloseInFlight(sessionId: string): void {
  setResetCleanCloseInFlightIds((prev) => {
    if (!prev.has(sessionId)) return prev;
    const next = new Set(prev);
    next.delete(sessionId);
    return next;
  });
}

/** Reactive per-session in-flight check for Reset - Clean - Close. */
export function isResetCleanCloseInFlight(sessionId: string): boolean {
  return resetCleanCloseInFlightIds().has(sessionId);
}

/** Test-only: clear in-flight Reset - Clean - Close tracking between tests. */
export function __resetCoordinatorCloseInFlightForTests(): void {
  setResetCleanCloseInFlightIds(new Set<string>());
}

// Confirm-modal host presence (ref-counted). ProjectPanel — the ONLY
// renderer of the pendingCoordinatorClose modal — registers itself on mount so
// the by-id helper knows whether a confirmation modal can actually be shown in
// THIS window. In a detached terminal webview no host registers (separate JS
// context, no ProjectPanel), so a busy-coordinator keyboard close falls back to
// a plain destroy instead of setting a signal nothing renders (a silent no-op).
let modalHostRefs = 0;

/** Register the confirm-modal host (ProjectPanel) for the current window.
 *  Returns a disposer to call on cleanup. */
export function registerCoordinatorCloseModalHost(): () => void {
  modalHostRefs += 1;
  return () => {
    modalHostRefs = Math.max(0, modalHostRefs - 1);
  };
}

/** True iff a confirm-modal host is mounted in this window. */
function coordinatorCloseModalHostAvailable(): boolean {
  return modalHostRefs > 0;
}

/** Test-only: reset the modal-host ref-count so each test starts from a known
 *  state regardless of order (mirrors the `__*ForTests` hooks elsewhere). */
export function __resetCoordinatorCloseModalHostForTests(): void {
  modalHostRefs = 0;
}

/** By-id entry point: the single implementation. Resolves the live session
 *  ONLY to give the modal a friendly name; the backend self-routes a
 *  non-coordinator id to a plain destroy, so id-only callers (the keyboard
 *  shortcut) need no `Session`. On needs-confirmation it opens the modal (host
 *  lives in ProjectPanel). */
export async function requestCoordinatorCloseById(id: string): Promise<void> {
  const s = sessionsStore.sessions.find((x) => x.id === id);
  try {
    // Known non-coordinator -> identical net effect to destroy_session.
    if (s && !s.isCoordinator) {
      await SessionAPI.destroy(id);
      return;
    }
    const outcome = await SessionAPI.closeCoordinator(id, false);
    if (!outcome.closed) {
      if (coordinatorCloseModalHostAvailable()) {
        setPendingCoordinatorClose({
          sessionId: id,
          name: s?.name ?? "this orchestrator",
          workingCount: outcome.workingCount,
        });
      } else {
        // No confirm-modal host in this window (e.g. the detached terminal
        // webview's keyboard shortcut): fall back to closing JUST the coordinator
        // (plain destroy, no cascade) so the user is never left with a silent
        // no-op. The backend refused to cascade busy members without confirmation;
        // destroying only the coordinator restores the earlier behavior here.
        await SessionAPI.destroy(id);
      }
    }
  } catch (err) {
    console.error("close_coordinator failed:", err);
  }
}

/** Entry point for callers that already hold the `Session` (ProjectPanel
 *  "X", SessionItem). Non-coordinator -> plain destroy (unchanged behavior);
 *  coordinator -> delegate to the by-id helper (one implementation). */
export async function requestCoordinatorClose(session: Session): Promise<void> {
  if (!session.isCoordinator) {
    try {
      await SessionAPI.destroy(session.id);
    } catch (error) {
      console.error("destroy_session failed:", error);
    }
    return;
  }
  await requestCoordinatorCloseById(session.id);
}

async function settleResetCleanCloseOutcome(
  outcome: ResetCleanCloseOutcome,
  workgroupPath?: string,
): Promise<void> {
  if (workgroupPath) {
    try {
      await projectStore.refreshTaskSnapshot(workgroupPath);
    } catch (err) {
      console.error("refreshTaskSnapshot after reset-clean-close failed:", err);
    }
  }
  if (outcome.taskError) {
    if (!outcome.taskCleaned) {
      toastStore.error(
        `Session was reset and closed, but cleaning TASK.md failed: ${outcome.taskError}. ` +
          `Use "Clear task title" on the closed row to retry.`,
      );
    } else {
      toastStore.warning(
        `Session was reset and closed, and TASK.md was cleaned, ` +
          `but updating the task display reported: ${outcome.taskError}`,
      );
    }
  }
  if (outcome.clocksWarning) {
    toastStore.warning(
      `Session was closed, but saving coordinator clocks reported a warning: ` +
        `${outcome.clocksWarning}`,
    );
  }
}

/** Entry point for the active coordinator Reset - Clean - Close menu action. */
export async function requestCoordinatorResetCleanClose(
  session: Session,
  workgroupPath: string,
): Promise<void> {
  if (!session.isCoordinator || session.isRootAgent) return;
  if (isResetCleanCloseInFlight(session.id)) return;
  addResetCleanCloseInFlight(session.id);
  try {
    const outcome = await ResetCleanCloseAPI.coordinator(session.id, false);
    if (!outcome.closed) {
      if (coordinatorCloseModalHostAvailable()) {
        setPendingCoordinatorClose({
          sessionId: session.id,
          name: session.name,
          workingCount: outcome.workingCount,
          mode: "reset-clean-close",
          workgroupPath,
        });
      } else {
        toastStore.error(
          "Cannot confirm Reset - Clean - Close while team agents are still working.",
        );
      }
      return;
    }
    await settleResetCleanCloseOutcome(outcome, workgroupPath);
  } catch (err) {
    console.error("reset_clean_close_coordinator failed:", err);
    const detail = err instanceof Error ? err.message : String(err);
    toastStore.error(`Reset - Clean - Close failed: ${detail}`);
  } finally {
    removeResetCleanCloseInFlight(session.id);
  }
}

/** Confirm the pending cascade close (called from the modal). Consume-and-clear:
 *  the modal closes before the confirmed call awaits. Accepted (grinch F6, §7):
 *  a failed close leaves the team visibly running, so there is no false success. */
export async function confirmPendingCoordinatorClose(): Promise<void> {
  const pending = pendingCoordinatorClose();
  if (!pending) return;
  if (pending.mode !== "reset-clean-close") {
    setPendingCoordinatorClose(null);
    try {
      await SessionAPI.closeCoordinator(pending.sessionId, true);
    } catch (err) {
      console.error("close_coordinator (confirmed) failed:", err);
    }
    return;
  }
  if (isResetCleanCloseInFlight(pending.sessionId)) return;
  setPendingCoordinatorClose(null);
  addResetCleanCloseInFlight(pending.sessionId);
  try {
    const outcome = await ResetCleanCloseAPI.coordinator(pending.sessionId, true);
    if (outcome.closed) {
      await settleResetCleanCloseOutcome(outcome, pending.workgroupPath);
    } else {
      toastStore.error("Reset - Clean - Close did not complete.");
    }
  } catch (err) {
    console.error("reset_clean_close_coordinator (confirmed) failed:", err);
    const detail = err instanceof Error ? err.message : String(err);
    toastStore.error(`Reset - Clean - Close failed: ${detail}`);
  } finally {
    removeResetCleanCloseInFlight(pending.sessionId);
  }
}
