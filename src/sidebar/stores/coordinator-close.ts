import { createSignal } from "solid-js";
import type { Session } from "../../shared/types";
import { SessionAPI } from "../../shared/ipc";
import {
  ResetCleanCloseAPI,
  type ResetCleanCloseOutcome,
} from "../../shared/reset-clean-close";
import { toastStore } from "../../shared/stores/toasts";
import { projectStore } from "./project";
import { normalizeProjectPathForCompare } from "./project-refresh";
import { sessionsStore } from "./sessions"; // sidebar->sidebar, mirrors team-idle-watcher.ts

export type CoordinatorCloseMode = "close" | "reset-clean-close";

export interface PendingCoordinatorClose {
  sessionId?: string;
  replicaPath?: string;
  name: string;
  workingCount: number;
  mode?: CoordinatorCloseMode;
  workgroupPath?: string;
}

export interface InactiveCoordinatorResetTarget {
  replicaPath: string;
  workgroupPath: string;
  name: string;
  isCoordinator: boolean;
}

const [pendingCoordinatorClose, setPendingCoordinatorClose] =
  createSignal<PendingCoordinatorClose | null>(null);
export { pendingCoordinatorClose, setPendingCoordinatorClose };

const [resetCleanCloseInFlightIds, setResetCleanCloseInFlightIds] =
  createSignal<ReadonlySet<string>>(new Set());

function inactiveResetCleanCloseKey(replicaPath: string): string {
  return `path:${normalizeProjectPathForCompare(replicaPath)}`;
}

function activeResetCleanCloseKeys(sessionId: string, workingDirectory?: string): string[] {
  return workingDirectory
    ? [sessionId, inactiveResetCleanCloseKey(workingDirectory)]
    : [sessionId];
}

function addResetCleanCloseInFlightKeys(keys: readonly string[]): void {
  setResetCleanCloseInFlightIds((prev) => {
    const next = new Set(prev);
    for (const key of keys) next.add(key);
    return next;
  });
}

function removeResetCleanCloseInFlightKeys(keys: readonly string[]): void {
  setResetCleanCloseInFlightIds((prev) => {
    let changed = false;
    for (const key of keys) {
      if (prev.has(key)) {
        changed = true;
        break;
      }
    }
    if (!changed) return prev;
    const next = new Set(prev);
    for (const key of keys) next.delete(key);
    return next;
  });
}

function anyResetCleanCloseInFlight(keys: readonly string[]): boolean {
  const active = resetCleanCloseInFlightIds();
  return keys.some((key) => active.has(key));
}

/** Reactive per-session in-flight check for Reset - Clean - Close. */
export function isResetCleanCloseInFlight(sessionId: string): boolean {
  return resetCleanCloseInFlightIds().has(sessionId);
}

/** Reactive per-replica-path in-flight check for inactive Reset - Clean - Close. */
export function isInactiveResetCleanCloseInFlight(replicaPath: string): boolean {
  return resetCleanCloseInFlightIds().has(inactiveResetCleanCloseKey(replicaPath));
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

async function runInitialResetCleanClose(params: {
  keys: readonly string[];
  logLabel: string;
  workgroupPath: string;
  execute: () => Promise<ResetCleanCloseOutcome>;
  pendingForBusy: (workingCount: number) => PendingCoordinatorClose;
}): Promise<void> {
  const { keys, logLabel, workgroupPath, execute, pendingForBusy } = params;
  if (keys.length === 0 || anyResetCleanCloseInFlight(keys)) return;
  addResetCleanCloseInFlightKeys(keys);
  try {
    const outcome = await execute();
    if (!outcome.closed) {
      if (coordinatorCloseModalHostAvailable()) {
        setPendingCoordinatorClose(pendingForBusy(outcome.workingCount));
      } else {
        toastStore.error(
          "Cannot confirm Reset - Clean - Close while team agents are still working.",
        );
      }
      return;
    }
    await settleResetCleanCloseOutcome(outcome, workgroupPath);
  } catch (err) {
    console.error(`${logLabel} failed:`, err);
    const detail = err instanceof Error ? err.message : String(err);
    toastStore.error(`Reset - Clean - Close failed: ${detail}`);
  } finally {
    removeResetCleanCloseInFlightKeys(keys);
  }
}

/** Entry point for the active coordinator Reset - Clean - Close menu action. */
export async function requestCoordinatorResetCleanClose(
  session: Session,
  workgroupPath: string,
): Promise<void> {
  if (!session.isCoordinator || session.isRootAgent) return;
  await runInitialResetCleanClose({
    keys: activeResetCleanCloseKeys(session.id, session.workingDirectory),
    logLabel: "reset_clean_close_coordinator",
    workgroupPath,
    execute: () => ResetCleanCloseAPI.coordinator(session.id, false),
    pendingForBusy: (workingCount) => ({
      sessionId: session.id,
      name: session.name,
      workingCount,
      mode: "reset-clean-close",
      workgroupPath,
    }),
  });
}

/** Entry point for the inactive coordinator Reset - Clean - Close menu action. */
export async function requestInactiveCoordinatorResetCleanClose(
  target: InactiveCoordinatorResetTarget,
): Promise<void> {
  if (!target.isCoordinator || !target.replicaPath) return;
  await runInitialResetCleanClose({
    keys: [inactiveResetCleanCloseKey(target.replicaPath)],
    logLabel: "reset_clean_close_coordinator_at",
    workgroupPath: target.workgroupPath,
    execute: () => ResetCleanCloseAPI.coordinatorAt(target.replicaPath, false),
    pendingForBusy: (workingCount) => ({
      name: target.name,
      workingCount,
      mode: "reset-clean-close",
      workgroupPath: target.workgroupPath,
      replicaPath: target.replicaPath,
    }),
  });
}

/** Confirm the pending cascade close (called from the modal). Consume-and-clear:
 *  the modal closes before the confirmed call awaits. Accepted (grinch F6, §7):
 *  a failed close leaves the team visibly running, so there is no false success. */
export async function confirmPendingCoordinatorClose(): Promise<void> {
  const pending = pendingCoordinatorClose();
  if (!pending) return;
  if (pending.mode !== "reset-clean-close") {
    if (!pending.sessionId) return;
    setPendingCoordinatorClose(null);
    try {
      await SessionAPI.closeCoordinator(pending.sessionId, true);
    } catch (err) {
      console.error("close_coordinator (confirmed) failed:", err);
    }
    return;
  }
  const { sessionId, replicaPath } = pending;
  let keys: string[];
  let logLabel: string;
  let execute: () => Promise<ResetCleanCloseOutcome>;
  if (sessionId) {
    const live = sessionsStore.sessions.find((s) => s.id === sessionId);
    keys = activeResetCleanCloseKeys(sessionId, live?.workingDirectory);
    logLabel = "reset_clean_close_coordinator";
    execute = () => ResetCleanCloseAPI.coordinator(sessionId, true);
  } else if (replicaPath) {
    keys = [inactiveResetCleanCloseKey(replicaPath)];
    logLabel = "reset_clean_close_coordinator_at";
    execute = () => ResetCleanCloseAPI.coordinatorAt(replicaPath, true);
  } else {
    return;
  }
  if (anyResetCleanCloseInFlight(keys)) return;
  setPendingCoordinatorClose(null);
  addResetCleanCloseInFlightKeys(keys);
  try {
    const outcome = await execute();
    if (outcome.closed) {
      await settleResetCleanCloseOutcome(outcome, pending.workgroupPath);
    } else {
      toastStore.error("Reset - Clean - Close did not complete.");
    }
  } catch (err) {
    console.error(`${logLabel} (confirmed) failed:`, err);
    const detail = err instanceof Error ? err.message : String(err);
    toastStore.error(`Reset - Clean - Close failed: ${detail}`);
  } finally {
    removeResetCleanCloseInFlightKeys(keys);
  }
}
