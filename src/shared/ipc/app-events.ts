import type { IpcTransport } from "./ipc-transport";
import type { UnlistenFn } from "../transport";
import type {
  UpdateInfo,
  AgentUpdateResult,
  AgentUpdatePrompt,
  AgentUpdateCommandRef,
  AgentUpdateNode,
  AgentUpdateCancellationChanged,
  AgentInstallStateChanged,
  CodingAgentInstallFinished,
  WorkgroupTaskUpdatedEvent,
  ScreenshotCaptureResult,
  ScreenshotCaptureFailedEvent,
  ScreenshotHotkeyStatus,
} from "../types";
import type { WebBrowserSnapshot } from "./web-browser-api";
import type { CodingAgentProfileSelectionUpdatedPayload } from "./profile-selection";

export function createAppEvents(transport: IpcTransport) {
  function onWebBrowserState(
    callback: (snapshot: WebBrowserSnapshot) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<WebBrowserSnapshot>("web_browser_state", callback);
  }

  function onWebBrowserOpenRequested(
    callback: (snapshot: WebBrowserSnapshot) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<WebBrowserSnapshot>("web_browser_open_requested", callback);
  }

  function emitOpenSettings(section?: string): Promise<void> {
    return transport.emit<{ section?: string }>("open_settings", section ? { section } : {});
  }

  function onOpenSettings(callback: (section?: string) => void): Promise<UnlistenFn> {
    return transport.listen<{ section?: string }>("open_settings", (data) =>
      callback(data?.section),
    );
  }

  function onNpmUpdateAvailable(callback: (info: UpdateInfo) => void): Promise<UnlistenFn> {
    return transport.listen<UpdateInfo>("npm_update_available", (info) => callback(info));
  }

  /** Round 5 - the pass started; the payload carries its nodes in pass order (`null` from an older backend's unit payload). */
  function onAgentUpdatesStarted(
    callback: (payload: { nodes: AgentUpdateNode[] } | null) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ nodes: AgentUpdateNode[] } | null>(
      "agent_updates_started",
      (payload) => callback(payload ?? null),
    );
  }

  function onAgentUpdatePrompt(callback: (prompt: AgentUpdatePrompt) => void): Promise<UnlistenFn> {
    return transport.listen<AgentUpdatePrompt>("agent_update_prompt", (prompt) => callback(prompt));
  }

  /** A prompt stopped being pending (answered on any surface, or timed out after 60s).
   * The payload names the closed prompt so a client clears only that one
   * (`null` when an older backend still sends its unit payload). */
  function onAgentUpdatePromptClosed(
    callback: (closed: AgentUpdateCommandRef | null) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateCommandRef | null>("agent_update_prompt_closed", (payload) =>
      callback(payload ?? null),
    );
  }

  function onAgentUpdatesFinished(
    callback: (payload: { results: AgentUpdateResult[] }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ results: AgentUpdateResult[] }>("agent_updates_finished", (payload) =>
      callback(payload),
    );
  }

  /** One silent Coding Agent install finished (ok or failed). */
  function onCodingAgentInstallFinished(
    callback: (payload: CodingAgentInstallFinished) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<CodingAgentInstallFinished>(
      "coding_agent_install_finished",
      (payload) => callback(payload),
    );
  }

  /** Round 5 - a command's update sequence started; the payload is its pass node with `installBefore` filled. */
  function onAgentUpdateCommandStarted(
    callback: (node: AgentUpdateNode) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateNode>("agent_update_command_started", (node) =>
      callback(node),
    );
  }

  /** Round 5 - a prompted target left the pass (its prompt was answered No, or expired). */
  function onAgentUpdateCommandSkipped(
    callback: (ref: AgentUpdateCommandRef) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateCommandRef>("agent_update_command_skipped", (ref) =>
      callback(ref),
    );
  }

  /** A command's update sequence ended (ok, failed, or panicked). */
  function onAgentUpdateCommandFinished(
    callback: (result: AgentUpdateResult) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateResult>("agent_update_command_finished", (result) =>
      callback(result),
    );
  }

  /** A command's update sequence ended and its post-update probe is running; the payload is
   *  that one command's ref. The row is no longer running, is not yet terminal, and stays cancellable. */
  function onAgentUpdateCommandVerifying(
    callback: (ref: AgentUpdateCommandRef) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateCommandRef>("agent_update_command_verifying", (ref) =>
      callback(ref),
    );
  }

  /** The pass's cancellation state changed; the payload is the FULL snapshot, not a delta. */
  function onAgentUpdateCancellationChanged(
    callback: (payload: AgentUpdateCancellationChanged) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentUpdateCancellationChanged>(
      "agent_update_cancellation_changed",
      (payload) => callback(payload),
    );
  }

  /** A probe result was committed to the backend's install cache; carries that state's `seq`. */
  function onAgentInstallStateChanged(
    callback: (payload: AgentInstallStateChanged) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AgentInstallStateChanged>("agent_install_state_changed", (payload) =>
      callback(payload),
    );
  }

  function onCodingAgentProfilesUpdated(callback: () => void): Promise<UnlistenFn> {
    return transport.listen<unknown>("coding_agent_profiles_updated", () => callback());
  }

  function onRoomIdleConfirmationUpdated(callback: () => void): Promise<UnlistenFn> {
    return transport.listen<Record<string, never>>("room_idle_confirmation_updated", () =>
      callback(),
    );
  }

  function onCodingAgentSettingsUpdated(
    callback: (payload: { op: string; agentId: string | null }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ op: string; agentId: string | null }>(
      "coding_agent_settings_updated",
      (payload) => callback(payload),
    );
  }

  function onScreenshotCaptureSaved(
    callback: (data: ScreenshotCaptureResult) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<ScreenshotCaptureResult>("screenshot_capture_saved", callback);
  }

  function onScreenshotCaptureFailed(
    callback: (data: ScreenshotCaptureFailedEvent) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<ScreenshotCaptureFailedEvent>("screenshot_capture_failed", callback);
  }

  /** Final Wayland hotkey status (after startup and after each Settings save). */
  function onScreenshotHotkeyStatusChanged(
    callback: (status: ScreenshotHotkeyStatus) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<ScreenshotHotkeyStatus>("screenshot_hotkey_status_changed", callback);
  }

  function onCodingAgentEnvSettingsUpdated(
    callback: (data: { agentId: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ agentId: string }>("coding_agent_env_settings_updated", callback);
  }

  function onCodingAgentProfileSelectionUpdated(
    callback: (data: CodingAgentProfileSelectionUpdatedPayload) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<CodingAgentProfileSelectionUpdatedPayload>(
      "coding_agent_profile_selection_updated",
      callback,
    );
  }

  function onLastPrompt(
    callback: (data: { sessionId: string; text: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; text: string }>("last_prompt", callback);
  }

  function onTelegramIncoming(
    callback: (data: { sessionId: string; text: string; from: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; text: string; from: string }>(
      "telegram_incoming",
      callback,
    );
  }

  function onWorkgroupTaskUpdated(
    callback: (data: WorkgroupTaskUpdatedEvent) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<WorkgroupTaskUpdatedEvent>("workgroup_task_updated", callback);
  }

  return {
    onWebBrowserState,
    onWebBrowserOpenRequested,
    emitOpenSettings,
    onOpenSettings,
    onNpmUpdateAvailable,
    onAgentUpdatesStarted,
    onAgentUpdatePrompt,
    onAgentUpdatePromptClosed,
    onAgentUpdatesFinished,
    onCodingAgentInstallFinished,
    onAgentUpdateCommandStarted,
    onAgentUpdateCommandSkipped,
    onAgentUpdateCommandFinished,
    onAgentUpdateCommandVerifying,
    onAgentUpdateCancellationChanged,
    onAgentInstallStateChanged,
    onCodingAgentProfilesUpdated,
    onRoomIdleConfirmationUpdated,
    onCodingAgentSettingsUpdated,
    onScreenshotCaptureSaved,
    onScreenshotCaptureFailed,
    onScreenshotHotkeyStatusChanged,
    onCodingAgentEnvSettingsUpdated,
    onCodingAgentProfileSelectionUpdated,
    onLastPrompt,
    onTelegramIncoming,
    onWorkgroupTaskUpdated,
  };
}
