import { isTauri } from "./platform";
import {
  executeUiTerminalController,
  resetUiTerminalControllerForTests,
} from "./terminal-viewport";
import type { ListenOptions, Transport, TransportConnectionState, UnlistenFn } from "./transport";
import { TauriTransport } from "./transport-tauri";
import { WsTransport } from "./transport-ws";
import type {
  PtyOutputEvent,
  PtyScreenSnapshot,
  TypingHoldSnapshot,
  UpdateInfo,
  RepoMatch,
  TaskUpdateResult,
  TaskSnapshot,
  WorkgroupTaskUpdatedEvent,
  AgencyTemplatesStatus,
  AgencyTemplatesUpdateResult,
  RoleTemplateMeta,
  UiAutomationAction,
  UiAutomationRequest,
  UiAutomationResponse,
  ResourceKillRequest,
  ResourceKillResult,
  ResourceSnapshot,
  NonStopReport,
  NonStopAlarmEvent,
  SessionSelection,
  WatcherActivitySnapshot,
  WatcherAgentDraftEntry,
  WatcherDraftEntry,
  WatcherPatternPreview,
  WatcherReachRow,
  CoManagedConfig,
  CoManagedState,
  AgentHelpFile,
} from "./types";
import type {
  AgentDetailResponse,
  ChangesPageResponse,
  ChangesRequest,
  ReportQuery,
  ReportResponse,
  SidebarMeansQuery,
  SidebarMeansResponse,
} from "./context-history";
import { createPreflightTestAPI } from "./preflightTestApi";
import { createTempRoomAPI } from "./temp-rooms";
import { createAudioSinkAPI } from "./audio-sink";
import { createCodingAgentsTransferAPI } from "./coding-agents-transfer";
import { decodeSessionSelection } from "./session-selection";
import { createAgentUpdateAPI, createAgentUpdateEvents } from "./ipc/agent-updates";
import { createCodingAgentsAPI, createCodingAgentEvents } from "./ipc/coding-agents";
import { createDebugAPI } from "./ipc/debug";
import { createEntityAPI } from "./ipc/entity";
import { createLoopAPI, createLoopEvents } from "./ipc/loop";
import { createAcDiscoveryAPI, createProjectAPI, createProjectEvents } from "./ipc/project";
import { createQuitLog, createQuitAPI, createQuitEvents } from "./ipc/quit";
import { createScreenshotAPI, createScreenshotEvents } from "./ipc/screenshot";
import { createSessionAPI } from "./ipc/session";
import { createSessionEvents } from "./ipc/session-events";
import { createSettingsAPI } from "./ipc/settings";
import { createSpecBoardAPI, createSpecBoardEvents } from "./ipc/spec-board";
import { createTelegramAPI, createTelegramEvents } from "./ipc/telegram";
import { createWebBrowserAPI, createWebBrowserEvents } from "./ipc/web-browser";
import { createWindowAPI } from "./ipc/window";
export type {
  CreateRootAgentOptions,
  CreateSessionOptions,
  RestartSessionOptions,
  SessionRepoInput,
} from "./session-ipc-types";
export type { UiTerminalOperation } from "./terminal-viewport";

function createDefaultTransport(): Transport {
  return isTauri ? TauriTransport.create() : new WsTransport();
}
let defaultTransport: Transport | null = null;
let testTransport: Transport | null = null;

function currentTransport(): Transport {
  if (testTransport) return testTransport;
  defaultTransport ??= createDefaultTransport();
  return defaultTransport;
}

export function __setTransportForTests(next: Transport): () => void {
  if (import.meta.env.MODE !== "test") {
    throw new Error("__setTransportForTests is test-only");
  }

  const previous = testTransport;
  testTransport = next;
  return () => {
    testTransport = previous;
  };
}

export const transport: Pick<Transport, "invoke" | "listen" | "emit"> = {
  invoke: <T>(cmd: string, args?: Record<string, unknown>) =>
    currentTransport().invoke<T>(cmd, args),
  // `options` MUST be forwarded. A shim that declares fewer parameters than
  // `Transport.listen` still satisfies the type — TypeScript allows a narrower
  // implementation — so dropping it here is a silent, unchecked loss of the
  // event target, which is exactly what defeats the backend's `emit_to`.
  listen: <T>(
    event: string,
    callback: (payload: T) => void,
    options?: ListenOptions
  ) => currentTransport().listen<T>(event, callback, options),
  emit: <T>(event: string, payload: T) =>
    currentTransport().emit<T>(event, payload),
};

export type {
  CodingAgentProfileSelectionUpdatedPayload,
  ProfileSelectionScope,
} from "./ipc/profile-selection";

export const SessionAPI = createSessionAPI(transport);

export const PtyAPI = {
  write: (sessionId: string, data: Uint8Array) => {
    const transport = currentTransport();
    if (transport.writePtyBinary) {
      transport.writePtyBinary(sessionId, data);
      return Promise.resolve();
    }
    return transport.invoke<void>("pty_write", {
      sessionId,
      data: Array.from(data),
    });
  },

  resize: (sessionId: string, cols: number, rows: number) =>
    transport.invoke<void>("pty_resize", { sessionId, cols, rows }),

  getScreenSnapshot: (sessionId: string) =>
    transport.invoke<PtyScreenSnapshot | null>("get_screen_snapshot", { sessionId }),

  getSessionContext: (sessionId: string) =>
    transport.invoke<number | null>("get_session_context", { sessionId }),

  getAgentQuotaReadings: () =>
    transport.invoke<Record<string, number | null>>("get_agent_quota_readings"),

  /** The session's watcher activity ring plus its loss and warm-up signals.
   *  A session with no buffer answers with an empty snapshot, never null and never an
   *  error, so the window's states are read from values and not from nullability. */
  getWatcherActivity: (sessionId: string, limit?: number) =>
    transport.invoke<WatcherActivitySnapshot>("get_watcher_activity", {
      sessionId,
      limit: limit ?? null,
    }),

  /** The active session's typing-hold padlock snapshot. The backend is
   *  authoritative: `closed` is the effective hold and `heldCount` the unique
   *  deferred peer-wake count. The status bar polls this; it never infers either. */
  getTypingHold: (sessionId: string) =>
    transport.invoke<TypingHoldSnapshot>("get_typing_hold", { sessionId }),

  /** Flip one session's manual padlock and answer with the post-toggle
   *  snapshot, taken under the same lock, so a click never observes a half flip. */
  toggleTypingHold: (sessionId: string) =>
    transport.invoke<TypingHoldSnapshot>("toggle_typing_hold", { sessionId }),

  /** Compile a candidate pattern and, with a session, run it against its live rows.
   *  Omitting `sessionId` compiles only, which is the common case: writing a regex in
   *  Settings with no agent session running. A pattern that does not compile comes back as
   *  `compiles: false` with the message, not as a rejected call. */
  previewWatcherPattern: (pattern: string, sessionId?: string) =>
    transport.invoke<WatcherPatternPreview>("preview_watcher_pattern", {
      sessionId: sessionId ?? null,
      pattern,
    }),

  /**
   * Resolve the WHOLE Settings draft, watchers and agents, and answer per row which
   * agents its selector reaches and which of those it holds a slot on.
   *
   * Both halves travel because both are properties of the set, not of one row. Whether a
   * watcher is inside an agent's 8 slots depends on every other enabled row and on where
   * their ids fall in key order; and the modal edits agents and watchers in one store that
   * one Save writes together, so resolving against the saved agent list would answer about a
   * state the user has already left. A row-level call could only answer by inventing the rest
   * of the set, and with an empty saved map nine rows added before Save would all report that
   * they run while only eight do -- a positive claim about a watcher that will not run.
   *
   * Neither the stem rule nor the `BTreeMap` key order nor the number 8 is written a second
   * time here: they stay in Rust, and the frontend's `starts_with` rule must not be ported.
   *
   * `null` and an absent selector both mean "every agent"; `[]` means "none". The three stay
   * distinct all the way to Rust's `Option<Vec<String>>`.
   */
  previewWatcherReach: (
    watchers: WatcherDraftEntry[],
    agents: WatcherAgentDraftEntry[]
  ) =>
    transport.invoke<WatcherReachRow[]>("preview_watcher_reach", { watchers, agents }),

  subscribe: (sessionId: string) =>
    transport.invoke<{ rows: number; cols: number } | null>("subscribe_session", { sessionId }),

  getPtySize: (sessionId: string) =>
    transport.invoke<{ rows: number; cols: number }>("get_pty_size", { sessionId }),
};

export const CodingAgentsAPI = createCodingAgentsAPI(transport);
export { assertCodingAgentMoveOrder, expectedCodingAgentMoveOrder } from "./ipc/coding-agents";
export const {
  onCodingAgentInstallFinished,
  onCodingAgentProfilesUpdated,
  onCodingAgentSettingsUpdated,
  onCodingAgentEnvSettingsUpdated,
  onCodingAgentProfileSelectionUpdated,
} = createCodingAgentEvents(transport);

/** The saved preflight chain test; the same transport serves Tauri and WS. */
export const PreflightTestAPI = createPreflightTestAPI(transport);
export const TempRoomAPI = createTempRoomAPI(transport);
export const AudioSinkAPI = createAudioSinkAPI(transport);
export const CodingAgentsTransferAPI = createCodingAgentsTransferAPI(transport);

export const SettingsAPI = createSettingsAPI(transport);

/** The three phase-2 Co-managed commands, typed to the serde
 *  shapes in `config::co_managed` (see `types.ts`). `roomRoot` is the Room root
 *  (`wg.path`), and the backend rejects a path that is not a registered project's
 *  Room; the frontend never re-derives it. */
export const CoManagedAPI = {
  get: (roomRoot: string) =>
    transport.invoke<CoManagedConfig>("co_managed_get", { roomRoot }),
  setEnabled: (roomRoot: string, enabled: boolean) =>
    transport.invoke<CoManagedConfig>("co_managed_set_enabled", { roomRoot, enabled }),
  effectiveState: (roomRoot: string, sessionId: string) =>
    transport.invoke<CoManagedState>("co_managed_effective_state", { roomRoot, sessionId }),
};

export const AgentUpdateAPI = createAgentUpdateAPI(transport);
export const {
  onAgentUpdatesStarted,
  onAgentUpdatePrompt,
  onAgentUpdatePromptClosed,
  onAgentUpdatesFinished,
  onAgentUpdateCommandStarted,
  onAgentUpdateCommandSkipped,
  onAgentUpdateCommandFinished,
  onAgentUpdateCommandVerifying,
  onAgentUpdateCancellationChanged,
  onAgentInstallStateChanged,
} = createAgentUpdateEvents(transport);

export const ReposAPI = {
  search: (query: string) =>
    transport.invoke<RepoMatch[]>("search_repos", { query }),

  gitRemoteUrl: (path: string) =>
    transport.invoke<string | null>("git_remote_url", { path }),
};

/**
 * This listener MUST be scoped to the window it runs in.
 *
 * The backend emits with `emit_to(label, ...)` once per attached window, but
 * Tauri short-circuits that label filter for any listener registered as
 * `EventTarget::Any` (`tauri-2.10.3/src/event/listener.rs:306-311`), and `Any`
 * is exactly what the JS `listen()` default sends
 * (`@tauri-apps/api/event.js:69-73`). Registering unscoped therefore delivers
 * every attached window's flush to every window that mounts a `TerminalView`,
 * and each pays the deserialization before dropping it — the bridge multiplier
 * of plan 7.4, which `emit_to` exists to remove, silently unfixed. No wrong
 * byte is ever written (the visibility filter at the single writer sees to
 * that); the cost is what regresses.
 *
 * The label itself is resolved by the transport, never passed from here.
 * Pinned by `TerminalView.attachment.test.tsx` and `transport-tauri.test.ts`.
 */
export function onPtyOutput(
  callback: (data: PtyOutputEvent) => void
): Promise<UnlistenFn> {
  return transport.listen<PtyOutputEvent>("pty_output", callback, {
    scopeToCurrentWindow: true,
  });
}

/**
 * The two terminal-output attachment wrappers.
 *
 * Named `attachOutput` / `detachOutput` rather than `attach` / `detach`
 * because `WindowAPI.attach` / `detach` in this same file is a different
 * concept (moving a session into its own window).
 *
 * The window label is NOT an argument: Tauri takes it from the calling
 * webview, so a frontend can only ever attach the window it runs in and the
 * label can be neither forged nor misattributed.
 */
export const TerminalOutputAPI = {
  /** Attaches this window to the session's output and returns the seed
   *  snapshot, or `null` when there is nothing to seed from (an unavailable
   *  parser or a failed snapshot read still attaches, and the client then
   *  writes live with no reconcile). Rejects only when there is nothing to
   *  attach to: `sessionUnavailable` or `outputTargetUnavailable`.
   *
   *  `includeHistory` is always `true`: every seed is applied after a
   *  `terminal.reset()`, so replaying the 64 KiB ring cannot duplicate
   *  history, and dropping the seed on re-attach would instead hide
   *  everything the session produced while detached (plan 3.4.2). */
  attachOutput: (sessionId: string): Promise<PtyScreenSnapshot | null> =>
    transport.invoke<PtyScreenSnapshot | null>("activate_terminal_output", {
      sessionId,
      includeHistory: true,
    }),

  /** Releases this window's attachment. Never rejects for a session that is
   *  already gone: window close races session destroy. */
  detachOutput: (sessionId: string): Promise<void> =>
    transport.invoke<void>("detach_terminal_output", { sessionId }),
};

export const {
  onSessionCreated,
  onSessionDestroyed,
  onSessionViewRequested,
  onSessionRenamed,
  onSessionCommunicationChanged,
  onPtyResized,
  onTerminalDetached,
  onTerminalAttached,
  onSessionGitRepos,
  onSessionCoordinatorChanged,
  onSessionIdle,
  onSessionBusy,
  onSessionComanagedState,
  onSessionContext,
  onAgentQuota,
  onSessionAgentMessage,
  onWatcherMatches,
  onWatchersScopeRequest,
  onSessionEnvWarning,
  onLastPrompt,
} = createSessionEvents(transport);

export function onSessionSwitched(
  callback: (data: SessionSelection, deliveryGeneration: number) => void
): Promise<UnlistenFn> {
  return transport.listen<unknown>("session_switched", (value) => {
    let selection: SessionSelection;
    try {
      selection = decodeSessionSelection(value);
    } catch (error) {
      console.error("[selection] Dropped malformed session_switched payload:", error);
      return;
    }
    const generation = currentTransport().connectionState().generation;
    callback(selection, generation);
  });
}

export function getTransportConnectionState(): TransportConnectionState {
  return currentTransport().connectionState();
}

export function onTransportConnectionState(
  callback: (state: TransportConnectionState) => void,
): Promise<UnlistenFn> {
  const subscribe = currentTransport().onConnectionState;
  return Promise.resolve(subscribe ? subscribe.call(currentTransport(), callback) : () => undefined);
}

export function isSelectionCoordinatorBusyError(error: unknown): boolean {
  return error === "selectionCoordinatorBusy";
}

export function resolveBlockingMenu(sessionId: string): Promise<void> {
  return transport.invoke("resolve_blocking_menu", { id: sessionId });
}

export const VoiceAPI = {
  transcribe: (audio: number[], mimeType: string) =>
    transport.invoke<string>("voice_transcribe", { audio, mimeType }),
  markRecording: (sessionId: string, recording: boolean) =>
    transport.invoke<void>("voice_mark_recording", { sessionId, recording }),
  hadTyping: (sessionId: string) =>
    transport.invoke<boolean>("voice_had_typing", { sessionId }),
};

export type { RailDiagnosticRecord } from "./ipc/debug";
export const DebugAPI = createDebugAPI(transport);

export const AutomationAPI = {
  enabled: () => transport.invoke<boolean>("ui_automation_enabled"),
  frontendReady: (window: string) =>
    transport.invoke<void>("ui_automation_frontend_ready", { window }),
  complete: (result: UiAutomationResponse<UiAutomationAction>) =>
    transport.invoke<void>("ui_automation_complete", { result }),
  executeTerminalController: executeUiTerminalController,
  resetTerminalControllerForTests: resetUiTerminalControllerForTests,
};

export function onUiAutomationRequest(
  callback: (request: UiAutomationRequest<UiAutomationAction>) => void
): Promise<UnlistenFn> {
  return transport.listen<UiAutomationRequest<UiAutomationAction>>(
    "ui_automation_request",
    callback,
  );
}

export function onErrorLogEvent(
  callback: () => void
): Promise<UnlistenFn> {
  return transport.listen<unknown>("error_log_event", () => callback());
}

/** Wire shape of `get_agent_help`: the local and remote agent-help overlays. */
export interface AgentHelpOverlayPayload {
  local: AgentHelpFile | null;
  remote: AgentHelpFile | null;
  localError: string | null;
}

export const AgentHelpAPI = {
  get: () => transport.invoke<AgentHelpOverlayPayload>("get_agent_help"),
};

export const WindowAPI = createWindowAPI(transport);

export const ScreenshotAPI = createScreenshotAPI(transport);
export const {
  onScreenshotCaptureSaved,
  onScreenshotCaptureFailed,
  onScreenshotHotkeyStatusChanged,
} = createScreenshotEvents(transport);

export const ResourceMonitorAPI = {
  snapshot: () => transport.invoke<ResourceSnapshot>("get_resource_snapshot"),
  killGroup: (request: ResourceKillRequest) =>
    transport.invoke<ResourceKillResult>("kill_resource_group", { request }),
};

/** Desktop context history; every request travels as the `request` arg. */
export const ContextHistoryAPI = {
  report: (request: ReportQuery) =>
    transport.invoke<ReportResponse>("get_context_history_report", { request }),
  agentDetail: (request: ReportQuery) =>
    transport.invoke<AgentDetailResponse>("get_context_history_agent_detail", { request }),
  changes: (request: ChangesRequest) =>
    transport.invoke<ChangesPageResponse>("get_context_history_changes", { request }),
  sidebarMeans: (request: SidebarMeansQuery) =>
    transport.invoke<SidebarMeansResponse>("get_context_history_sidebar_means", { request }),
};

export const TaskAPI = {
  getSnapshot: (sessionId: string) =>
    transport.invoke<TaskSnapshot>("task_get_snapshot", { sessionId }),

  getSnapshotAt: (workgroupRoot: string) =>
    transport.invoke<TaskSnapshot>("task_get_snapshot_at", { workgroupRoot }),

  getTitle: (sessionId: string) =>
    transport.invoke<string | null>("task_get_title", { sessionId }),

  setTitle: (sessionId: string, title: string) =>
    transport.invoke<TaskUpdateResult>("task_set_title", { sessionId, title }),

  clean: (sessionId: string) =>
    transport.invoke<TaskUpdateResult>("task_clean", { sessionId }),

  cleanAt: (workgroupRoot: string) =>
    transport.invoke<TaskUpdateResult>("task_clean_at", { workgroupRoot }),

  setTitleAt: (workgroupRoot: string, title: string) =>
    transport.invoke<TaskUpdateResult>("task_set_title_at", { workgroupRoot, title }),
};

export const TelegramAPI = createTelegramAPI(transport);
export const {
  onTelegramBridgeAttached,
  onTelegramBridgeDetached,
  onTelegramBridgeError,
  onTelegramIncoming,
} = createTelegramEvents(transport);

export const AcDiscoveryAPI = createAcDiscoveryAPI(transport);
export const ProjectAPI = createProjectAPI(transport);
export const {
  onProjectArchiveChanged,
  onDiscoveryBranchUpdated,
  onRemoteActivityUpdated,
  onCoordinatorClockUpdated,
  onCoordinatorAutoCloseChanged,
  onCoordinatorManualCloseChanged,
  onAcProjectRefreshRequested,
  onProjectGroupsUpdated,
} = createProjectEvents(transport);

export const NonStopAPI = {
  report: (reports: NonStopReport[]) =>
    transport.invoke<void>("non_stop_report", { reports }),
};

export const NON_STOP_ALARM_EVENT = "non_stop_alarm";

export function onNonStopAlarm(
  callback: (event: NonStopAlarmEvent) => void,
): Promise<UnlistenFn> {
  return transport.listen<NonStopAlarmEvent>(NON_STOP_ALARM_EVENT, callback);
}

export const LoopAPI = createLoopAPI(transport);
export const { onLoopEvent } = createLoopEvents(transport);

export const RoleTemplateAPI = {
  list: () => transport.invoke<RoleTemplateMeta[]>("list_role_templates"),
  status: () => transport.invoke<AgencyTemplatesStatus>("get_agency_templates_status"),
  updateAgencyTemplates: () =>
    transport.invoke<AgencyTemplatesUpdateResult>("update_agency_templates"),
};

export const EntityAPI = createEntityAPI(transport);

export const AgentCreatorAPI = {
  pickFolder: (defaultPath?: string, title?: string) =>
    transport.invoke<string | null>("pick_folder", { defaultPath: defaultPath ?? null, title }),

  createFolder: (parentPath: string, agentName: string) =>
    transport.invoke<string>("create_agent_folder", { parentPath, agentName }),
};

export const HomeAPI = {
  fetchMarkdown: () => transport.invoke<string>("fetch_home_markdown"),
};

export const InstanceAPI = {
  getLabel: () => transport.invoke<string>("get_instance_label"),
};

export const BlackBoxAPI = {
  /** Hands the previous run's black boxes to the backend; returns keys to delete. */
  report: (records: { key: string; json: string }[]) =>
    transport.invoke<string[]>("ipc_blackbox_report", { records }),
  enabled: () => transport.invoke<boolean>("ipc_blackbox_enabled"), // boot-time value
};

export function emitThemeChanged(light: boolean): Promise<void> {
  return transport.emit("theme_changed", { light });
}

export function onThemeChanged(
  callback: (data: { light: boolean }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ light: boolean }>("theme_changed", callback);
}

export function emitResourceMonitorAttach(): Promise<void> {
  return transport.emit("resource_monitor_attach", {});
}

export function onResourceMonitorAttach(
  callback: () => void
): Promise<UnlistenFn> {
  return transport.listen<unknown>("resource_monitor_attach", () => callback());
}

export type { WebBrowserBounds, WebBrowserSnapshot } from "./ipc/web-browser";
export const WebBrowserAPI = createWebBrowserAPI(transport);
export const {
  onWebBrowserState,
  onWebBrowserOpenRequested,
} = createWebBrowserEvents(transport);

export function emitOpenSettings(section?: string): Promise<void> {
  return transport.emit<{ section?: string }>(
    "open_settings",
    section ? { section } : {}
  );
}

export function onOpenSettings(
  callback: (section?: string) => void
): Promise<UnlistenFn> {
  return transport.listen<{ section?: string }>("open_settings", (data) =>
    callback(data?.section)
  );
}

export function onNpmUpdateAvailable(
  callback: (info: UpdateInfo) => void
): Promise<UnlistenFn> {
  return transport.listen<UpdateInfo>("npm_update_available", (info) =>
    callback(info)
  );
}

export function onRoomIdleConfirmationUpdated(
  callback: () => void
): Promise<UnlistenFn> {
  return transport.listen<Record<string, never>>("room_idle_confirmation_updated", () => callback());
}

export function onWorkgroupTaskUpdated(
  callback: (data: WorkgroupTaskUpdatedEvent) => void
): Promise<UnlistenFn> {
  return transport.listen<WorkgroupTaskUpdatedEvent>(

    "workgroup_task_updated",
    callback
  );
}

export const SpecBoardAPI = createSpecBoardAPI(transport);
export const {
  onSpecBoardChanged,
  onSpecBoardConflict,
  onSpecBoardFileMissing,
} = createSpecBoardEvents(transport);

export type {
  AppQuitStartedPayload,
  AppQuitTargetPayload,
  QuitAbortReason,
  QuitGateRegistration,
  QuitOutcome,
  QuitOutcomeKind,
} from "./ipc/quit";
export const { logQuit } = createQuitLog(transport);
export const QuitAPI = createQuitAPI(transport);
export const {
  onAppQuitStarted,
  onAppQuitOutcome,
  onAppQuitRequested,
  onAppQuitCancelled,
} = createQuitEvents(transport);
