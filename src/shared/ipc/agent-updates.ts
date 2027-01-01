import type { UnlistenFn } from "../transport";
import type {
  AgentUpdateResult,
  AgentUpdateStatus,
  PacmanSkip,
  AgentUpdatePrompt,
  AgentUpdateCommandRef,
  AgentUpdateNode,
  AgentUpdateOverviewRow,
  AgentUpdateCancelResponse,
  AgentUpdateCancelAllResponse,
  AgentUpdateCancellationChanged,
  AgentInstallStateChanged,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createAgentUpdateAPI = (transport: IpcTransport) => ({
  getStatus: () =>
    transport.invoke<AgentUpdateStatus | null>("get_agent_update_status"),
  answer: (command: string, enabled: boolean) =>
    transport.invoke<boolean>("agent_update_answer", { command, enabled }),
  /** Instant: the backend schedules the install probes in the background, only once the
   *  startup pass is finished. */
  getOverview: () =>
    transport.invoke<AgentUpdateOverviewRow[]>("get_agent_update_overview"),
  /** Ask the backend to cancel one command's update sequence; the disposition says what it did. */
  cancel: (command: string) =>
    transport.invoke<AgentUpdateCancelResponse>("agent_update_cancel", { command }),
  /** Ask the backend to cancel the whole pass; the response partitions the pass. */
  cancelAll: () =>
    transport.invoke<AgentUpdateCancelAllResponse>("agent_updates_cancel_all"),
});

export const createAgentUpdateEvents = (transport: IpcTransport) => ({
  /** Round 5 - the pass started; the payload carries its nodes in pass order (`null` from an
   *  older backend's unit payload). */
  onAgentUpdatesStarted: (
    callback: (payload: { nodes: AgentUpdateNode[] } | null) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ nodes: AgentUpdateNode[] } | null>(
      "agent_updates_started",
      (payload) => callback(payload ?? null)
    ),

  onAgentUpdatePrompt: (
    callback: (prompt: AgentUpdatePrompt) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdatePrompt>("agent_update_prompt", (prompt) =>
      callback(prompt)
    ),

  /** A prompt stopped being pending (answered on any surface, or timed out after 60s).
   * The payload names the closed prompt so a client clears only that one
   * (`null` when an older backend still sends its unit payload). */
  onAgentUpdatePromptClosed: (
    callback: (closed: AgentUpdateCommandRef | null) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateCommandRef | null>(
      "agent_update_prompt_closed",
      (payload) => callback(payload ?? null)
    ),

  onAgentUpdatesFinished: (
    callback: (payload: { results: AgentUpdateResult[]; pacmanSkips?: PacmanSkip[] }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ results: AgentUpdateResult[]; pacmanSkips?: PacmanSkip[] }>(
      "agent_updates_finished",
      (payload) => callback(payload)
    ),

  /** Round 5 - a command's update sequence started; the payload is its pass node with
   *  `installBefore` filled. */
  onAgentUpdateCommandStarted: (
    callback: (node: AgentUpdateNode) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateNode>("agent_update_command_started", (node) =>
      callback(node)
    ),

  /** Round 5 - a prompted target left the pass (its prompt was answered No, or expired). */
  onAgentUpdateCommandSkipped: (
    callback: (ref: AgentUpdateCommandRef) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateCommandRef>("agent_update_command_skipped", (ref) =>
      callback(ref)
    ),

  /** A command's update sequence ended (ok, failed, or panicked). */
  onAgentUpdateCommandFinished: (
    callback: (result: AgentUpdateResult) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateResult>("agent_update_command_finished", (result) =>
      callback(result)
    ),

  /** A command's update sequence ended and its post-update probe is running; the payload is
   *  that one command's ref. The row is no longer running, is not yet terminal, and stays
   *  cancellable. */
  onAgentUpdateCommandVerifying: (
    callback: (ref: AgentUpdateCommandRef) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateCommandRef>("agent_update_command_verifying", (ref) =>
      callback(ref)
    ),

  /** The pass's cancellation state changed; the payload is the FULL snapshot, not a delta. */
  onAgentUpdateCancellationChanged: (
    callback: (payload: AgentUpdateCancellationChanged) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentUpdateCancellationChanged>(
      "agent_update_cancellation_changed",
      (payload) => callback(payload)
    ),

  /** A probe result was committed to the backend's install cache; carries that state's `seq`. */
  onAgentInstallStateChanged: (
    callback: (payload: AgentInstallStateChanged) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentInstallStateChanged>(
      "agent_install_state_changed",
      (payload) => callback(payload)
    ),
});
