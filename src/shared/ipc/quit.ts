import { isTauri } from "../platform";
import type { ListenOptions, UnlistenFn } from "../transport";
import type { IpcTransport } from "./ipc-transport";

// Quit gate. Tauri supplies the caller label. Keep commands on the shared transport.
export type QuitOutcomeKind = "Exiting" | "Aborted" | "InFlight" | "Stale";

export type QuitAbortReason = "refused" | "timeout" | "unregistered" | "destroyed" | "cancelled";

export interface QuitOutcome {
  outcome: QuitOutcomeKind;
  epoch: number;
  reason?: QuitAbortReason;
  refusingLabels?: string[];
  unansweredLabels?: string[];
}

export type QuitGateRegistration = { status: "Registered" } | { status: "InFlight"; epoch: number };

export interface AppQuitStartedPayload {
  epoch: number;
  attemptId: string;
}

export interface AppQuitTargetPayload {
  epoch: number;
  label: string;
}

type QuitStage =
  | "requested-prevented" | "ignored" | "count-start" | "count-ok" | "count-error"
  | "modal" | "cancel" | "confirm" | "round-start" | "placement" | "listening" | "listener-error"
  | "invoke" | "result" | "rejection" | "started" | "cancelled" | "aborted" | "stale"
  | "exiting" | "force" | "retry";

export const createQuitLog = (transport: IpcTransport) => ({
  /** Main only. A missing or stalled diagnostic command must never affect close. */
  logQuit: (
    closeId: string,
    stage: QuitStage,
    fields?: { attemptId?: string; epoch?: number; count?: number; outcome?: QuitOutcomeKind },
  ): void => {
    if (!isTauri) return;
    try {
      const { attemptId, epoch, count, outcome } = fields ?? {};
      if (epoch !== undefined && (!Number.isSafeInteger(epoch) || epoch < 0)) return;
      if (count !== undefined && (!Number.isInteger(count) || count < 0 || count > 0xffffffff)) {
        return;
      }
      if (outcome !== undefined && !["Exiting", "Aborted", "InFlight", "Stale"].includes(outcome)) {
        return;
      }
      const record = { closeId, stage, attemptId, epoch, count, outcome };
      void transport.invoke<void>("append_quit_diagnostic", { record }).catch(() => {});
    } catch {
      // Transport setup can also throw synchronously.
    }
  },
});

export const createQuitAPI = (transport: IpcTransport) => ({
  startQuit: (attemptId: string) =>
    transport.invoke<QuitOutcome>("quit_application", { force: false, attemptId }),

  forceQuit: (epoch: number) =>
    transport.invoke<QuitOutcome>("quit_application", { force: true, epoch }),

  registerGate: () => transport.invoke<QuitGateRegistration>("quit_gate_register", {}),

  unregisterGate: () => transport.invoke<void>("quit_gate_unregister", {}),

  resolveGate: (epoch: number, consent: boolean) =>
    transport.invoke<void>("quit_gate_resolve", { epoch, consent }),

  reportProgress: (epoch: number, busy: boolean) =>
    transport.invoke<void>("quit_gate_progress", { epoch, busy }),
});

export const createQuitEvents = (transport: IpcTransport) => ({
  /** Main-only start event for its own pending attempt; scoped to this window. */
  onAppQuitStarted: (
    callback: (payload: AppQuitStartedPayload) => void,
  ): Promise<UnlistenFn> =>
    transport.listen<AppQuitStartedPayload>("app_quit_started", callback, {
      scopeToCurrentWindow: true,
    }),

  // Main scopes outcomes. The unregistered Spec Board listens as Any and receives
  // emit_to regardless of label. Both filter epochs since label scope cannot isolate payloads.
  onAppQuitOutcome: (
    callback: (payload: QuitOutcome) => void,
    options?: ListenOptions,
  ): Promise<UnlistenFn> =>
    transport.listen<QuitOutcome>("app_quit_outcome", callback, options),

  /** Consent request targeted at this gate window; scoped to the current window. */
  onAppQuitRequested: (
    callback: (payload: AppQuitTargetPayload) => void,
  ): Promise<UnlistenFn> =>
    transport.listen<AppQuitTargetPayload>("app_quit_requested", callback, {
      scopeToCurrentWindow: true,
    }),

  /** The round this gate belonged to was cancelled; scoped to the current window. */
  onAppQuitCancelled: (
    callback: (payload: AppQuitTargetPayload) => void,
  ): Promise<UnlistenFn> =>
    transport.listen<AppQuitTargetPayload>("app_quit_cancelled", callback, {
      scopeToCurrentWindow: true,
    }),
});
