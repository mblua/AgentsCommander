import { isBrowser, isTauri } from "./platform";
import {
  executeUiTerminalController,
  measurePtyViewport,
  rememberSpawnViewport,
  resetUiTerminalControllerForTests,
} from "./terminal-viewport";
import type { ListenOptions, Transport, TransportConnectionState, UnlistenFn } from "./transport";
import { TauriTransport } from "./transport-tauri";
import { WsTransport } from "./transport-ws";
import type {
  Session,
  SessionCommunication,
  SessionWarning,
  PtyOutputEvent,
  PtyScreenSnapshot,
  TypingHoldSnapshot,
  MainWindowDisplayState,
  AgentUpdateStatus,
  AgentUpdateOverviewRow,
  AgentUpdateCancelResponse,
  AgentUpdateCancelAllResponse,
  RepoMatch,
  WindowGeometry,
  TaskUpdateResult,
  TaskSnapshot,
  ProjectArchiveChanged,
  ErrorLogEntry,
  UiAutomationAction,
  UiAutomationRequest,
  UiAutomationResponse,
  ResourceKillRequest,
  ResourceKillResult,
  ResourceSnapshot,
  CoordinatorCloseOutcome,
  ScreenshotOverlayState,
  ScreenshotSelection,
  ScreenshotCaptureResult,
  ScreenshotHotkeyStatus,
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
import { createCodingAgentsAPI } from "./ipc/coding-agents-api";
import { createSettingsAPI } from "./ipc/settings-api";
import { createTelegramAPI } from "./ipc/telegram-api";
import { createSessionEvents } from "./ipc/session-events";
import { createAcDiscoveryAPI, createProjectAPI, createNonStopAPI } from "./ipc/project-api";
import { createLoopAPI, createRoleTemplateAPI } from "./ipc/loop-api";
import { createEntityAPI } from "./ipc/entity-api";
import { createWebBrowserAPI } from "./ipc/web-browser-api";
import { createAppEvents } from "./ipc/app-events";
import { createSpecBoardAPI, createSpecBoardEvents } from "./ipc/spec-board-api";
import { createQuitAPI, createQuitEvents } from "./ipc/quit-api";
export type { UiTerminalOperation } from "./terminal-viewport";
export interface SessionRepoInput {
  label: string;
  sourcePath: string;
}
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

export interface CreateSessionOptions {
  shell?: string;
  shellArgs?: string[];
  cwd?: string;
  sessionName?: string;
  agentId?: string;
  requestedProfile?: string | null;
  gitRepos?: SessionRepoInput[];
  skipAutoResume?: boolean;
}

export interface RestartSessionOptions {
  agentId?: string;
  requestedProfile?: string | null;
  skipAutoResume?: boolean;
}

export interface CreateRootAgentOptions {
  agentId?: string;
  requestedProfile?: string | null;
}

export type { ProfileSelectionScope, CodingAgentProfileSelectionUpdatedPayload } from "./ipc/profile-selection";

export const SessionAPI = {
  /** The stored last-agent-message instant for a session, for a terminal
   *  that just mounted and missed the `session_agent_message` event. `null`
   *  covers every unavailable case and never means "now". Rejects in browser
   *  mode, where the command has no dispatcher entry; callers must catch. */
  getLastAgentMessage: (sessionId: string) =>
    transport.invoke<string | null>("get_last_agent_message", { sessionId }),

  create: async (opts?: CreateSessionOptions): Promise<Session> => {
    const viewport = isBrowser ? null : measurePtyViewport();

    const session = await transport.invoke<Session>("create_session", {
      shell: opts?.shell ?? null,
      shellArgs: opts?.shellArgs ?? null,
      cwd: opts?.cwd ?? null,
      sessionName: opts?.sessionName ?? null,
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
      gitRepos: opts?.gitRepos ?? null,
      skipAutoResume: opts?.skipAutoResume ?? null,
      cols: viewport?.cols ?? null,
      rows: viewport?.rows ?? null,
    });

    if (viewport) {
      rememberSpawnViewport(session.id, viewport);
    }

    return session;
  },

  destroy: (id: string) => transport.invoke<void>("destroy_session", { id }),

  closeCoordinator: (id: string, confirmed: boolean) =>
    transport.invoke<CoordinatorCloseOutcome>("close_coordinator", { id, confirmed }),

  restart: (id: string, opts?: RestartSessionOptions): Promise<Session> =>
    transport.invoke<Session>("restart_session", {
      id,
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
      skipAutoResume: opts?.skipAutoResume ?? null,
    }),

  switch: (id: string) => transport.invoke<void>("switch_session", { id }),

  rename: (id: string, name: string) =>
    transport.invoke<void>("rename_session", { id, name }),

  list: () => transport.invoke<Session[]>("list_sessions"),

  getSelection: async (): Promise<SessionSelection> => {
    const value = await transport.invoke<unknown>("get_active_session");
    return decodeSessionSelection(value);
  },

  drainWarnings: (sessionId?: string | null) =>
    transport.invoke<SessionWarning[]>("drain_session_warnings", {
      sessionId: sessionId ?? null,
    }),

  setLastPrompt: (id: string, text: string) =>
    transport.invoke<void>("set_last_prompt", { id, text }),

  createRootAgent: (opts?: CreateRootAgentOptions) =>
    transport.invoke<Session>("create_root_agent_session", {
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
    }),
};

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


export { expectedCodingAgentMoveOrder, assertCodingAgentMoveOrder } from "./ipc/coding-agents-api";
export const CodingAgentsAPI = createCodingAgentsAPI(transport);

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

export const AgentUpdateAPI = {
  getStatus: () =>
    transport.invoke<AgentUpdateStatus | null>("get_agent_update_status"),
  answer: (command: string, enabled: boolean) =>
    transport.invoke<boolean>("agent_update_answer", { command, enabled }),
  /** Instant: the backend schedules the install probes in the background, only once the startup pass is finished. */
  getOverview: () =>
    transport.invoke<AgentUpdateOverviewRow[]>("get_agent_update_overview"),
  /** Ask the backend to cancel one command's update sequence; the disposition says what it did. */
  cancel: (command: string) =>
    transport.invoke<AgentUpdateCancelResponse>("agent_update_cancel", { command }),
  /** Ask the backend to cancel the whole pass; the response partitions the pass. */
  cancelAll: () =>
    transport.invoke<AgentUpdateCancelAllResponse>("agent_updates_cancel_all"),
};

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

export function onSessionCreated(
  callback: (session: Session) => void
): Promise<UnlistenFn> {
  return transport.listen<Session>("session_created", callback);
}

export function onProjectArchiveChanged(
  callback: (event: ProjectArchiveChanged) => void
): Promise<UnlistenFn> {
  return transport.listen<ProjectArchiveChanged>("project_archive_changed", callback);
}

export function onSessionDestroyed(
  callback: (data: { id: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ id: string }>("session_destroyed", callback);
}

export function onSessionViewRequested(
  callback: (data: { id: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ id: string }>("session_view_requested", callback);
}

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

export function onSessionRenamed(
  callback: (data: { id: string; name: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ id: string; name: string }>(
    "session_renamed",
    callback
  );
}

export function onSessionCommunicationChanged(
  callback: (data: { sessionId: string; communication: SessionCommunication | null }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; communication: SessionCommunication | null }>(
    "session_communication_changed",
    callback
  );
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

export interface RailDiagnosticRecord {
  version: 1;
  windowId: string;
  seq: number;
  atMs: number;
  surface: "embedded" | "sidebar" | "store";
  event: "pointerdown" | "pointerup" | "pointercancel" | "mousedown" | "mouseup" | "click" |
    "gotpointercapture" | "lostpointercapture" | "focusin" | "focusout" | "window-focus" | "window-blur" |
    "handler-enter" | "handler-end" | "selection-change" | "rail-mount" | "rail-dispose" |
    "section-mount" | "section-dispose" | "node-mount" | "node-dispose" | "project-list" |
    "project-buttons" | "favorites-entries" | "reload-start" | "reload-end" | "discover-start" |
    "discover-end" | "snapshot-start" | "snapshot-end" | "snapshots-start" | "snapshots-end" |
    "task-start" | "task-end" | "loop-start" | "loop-end";
  railId?: number;
  operationId?: number;
  projectId?: number;
  groupId?: number;
  entityId?: number;
  nodeId?: number;
  originalNodeId?: number;
  objectId?: number;
  selectionProjectId?: number;
  selectionGroupId?: number;
  kind?: "custom" | "system" | "nonstop" | "ungrouped" | "project" | "favorites";
  selectionKind?: NonNullable<RailDiagnosticRecord["kind"]>;
  phase?: "arming" | "dragging" | "saving" | "idle";
  outcome?: "applied" | "unchanged" | "stale" | "error" | "disconnected" | "unloaded" |
    "queued" | "discarded" | "suppressed" | "overflow" | "no-press";
  pointerId?: number;
  button?: number;
  primary?: boolean;
  trusted?: boolean;
  connected?: boolean;
  originalConnected?: boolean;
  captured?: boolean;
  documentFocused?: boolean;
  targetTag?: "button" | "span" | "svg" | "path" | "aside" | "body" | "input" | "textarea" | "other" | "none";
  activeTag?: NonNullable<RailDiagnosticRecord["targetTag"]>;
  count?: number;
  changedCount?: number;
  durationMs?: number;
}

export const DebugAPI = {
  appendRailDiagnostic: (record: RailDiagnosticRecord) =>
    transport.invoke<void>("append_rail_diagnostic", { record }),
  saveLogs: (content: string) =>
    transport.invoke<void>("save_debug_logs", { content }),
  drainErrorLogs: () =>
    transport.invoke<ErrorLogEntry[]>("drain_error_logs"),
  /** Sorted muted error type IDs for this process. */
  getErrorPopupMutes: () =>
    transport.invoke<string[]>("get_error_popup_mutes"),
  /** mute/unmute future popups of one type; resolves to sorted muted IDs. */
  setErrorPopupMuted: (typeId: string, muted: boolean) =>
    transport.invoke<string[]>("set_error_popup_muted", { typeId, muted }),
};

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

export const WindowAPI = {
  detach: (sessionId: string) =>
    transport.invoke<string>("detach_terminal", { sessionId }),

  attach: (sessionId: string) =>
    transport.invoke<void>("attach_terminal", { sessionId }),

  listDetached: () =>
    transport.invoke<string[]>("list_detached_sessions"),

  setDetachedGeometry: (sessionId: string, geometry: WindowGeometry) =>
    transport.invoke<void>("set_detached_geometry", { sessionId, geometry }),

  /** The narrow owner of the main window's placement pair (`mainGeometry`
   *  + `mainWindowDisplayState`). Never write placement through a whole-settings
   *  `SettingsAPI.update`: a stale whole-object caller must not clobber the disk
   *  truth, and the narrow command returns the stable overlay-pin rejection. */
  setMainWindowPlacement: (
    geometry: WindowGeometry,
    displayState: MainWindowDisplayState,
  ) =>
    transport.invoke<void>("set_main_window_placement", { geometry, displayState }),

  openInExplorer: (path: string) =>
    transport.invoke<void>("open_in_explorer", { path }),

  focusMain: () => transport.invoke<void>("focus_main_window"),

  /** @deprecated use focusMain(); back-compat alias, drop at v0.9 */
  ensureTerminal: () => transport.invoke<void>("focus_main_window"),

  openExternal: (url: string) =>
    transport.invoke<void>("open_external_url", { url }),

  openResourceMonitor: () =>
    transport.invoke<void>("open_resource_monitor_window"),

  dockResourceMonitor: () =>
    transport.invoke<void>("dock_resource_monitor_window"),

  /** Open the watcher activity window, or focus it and re-scope it to this session.
   *  Tauri-only: the web client has no such window and this command has no no-op arm there,
   *  so callers gate on `isTauri`. */
  openWatchers: (sessionId: string) =>
    transport.invoke<void>("open_watchers_window", { sessionId }),

  /**
   * The durable half of the scope handover: what `open_watchers_window` last asked
   * for, whether or not a listener existed at the time.
   *
   * The window label exists the moment the builder returns, while the JavaScript listener
   * exists only after the bundle loads, Solid mounts and the subscription completes a round
   * trip. Tauri queues nothing for a listener that does not exist yet and the emit returns
   * `Ok` either way, so a second open during the load would drop the user's order in silence.
   * The window therefore subscribes first and then pulls this, exactly as it does for
   * matches. `null` means nothing has been requested yet.
   */
  getWatchersScope: () =>
    transport.invoke<string | null>("get_watchers_scope"),

  /** Persist the watcher window's geometry through a dedicated one-field command
   *  rather than `initWindowGeometry`, whose read-modify-write of the whole AppSettings
   *  races the Settings save that edits the watcher map. */
  setWatchersGeometry: (geometry: WindowGeometry) =>
    transport.invoke<void>("set_watchers_geometry", { geometry }),
};

export const ScreenshotAPI = {
  getOverlayState: (captureId: string, monitorId: number) =>
    transport.invoke<ScreenshotOverlayState>("screenshot_get_overlay_state", {
      captureId,
      monitorId,
    }),
  confirmSelection: (selection: ScreenshotSelection) =>
    transport.invoke<ScreenshotCaptureResult>("screenshot_confirm_selection", {
      selection,
    }),
  cancel: (captureId: string) =>
    transport.invoke<void>("screenshot_cancel_capture", { captureId }),
  startCapture: () => transport.invoke<void>("screenshot_start_capture"),
  getHotkeyStatus: () =>
    transport.invoke<ScreenshotHotkeyStatus>("screenshot_get_hotkey_status"),
  reloadHotkey: () =>
    transport.invoke<ScreenshotHotkeyStatus>("screenshot_reload_hotkey"),
};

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
  onPtyResized,
  onTerminalDetached,
  onTerminalAttached,
  onSessionGitRepos,
  onSessionCoordinatorChanged,
  onDiscoveryBranchUpdated,
  onRemoteActivityUpdated,
  onCoordinatorClockUpdated,
  onCoordinatorAutoCloseChanged,
  onCoordinatorManualCloseChanged,
  onAcProjectRefreshRequested,
  onProjectGroupsUpdated,
  onLoopEvent,
  onSessionIdle,
  onSessionBusy,
  onSessionComanagedState,
  onSessionContext,
  onAgentQuota,
  onSessionAgentMessage,
  onWatcherMatches,
  onWatchersScopeRequest,
  onTelegramBridgeAttached,
  onTelegramBridgeDetached,
  onTelegramBridgeError,
  onSessionEnvWarning,
} = createSessionEvents(transport);

export const AcDiscoveryAPI = createAcDiscoveryAPI(transport);
export const ProjectAPI = createProjectAPI(transport);
export const NonStopAPI = createNonStopAPI(transport);

export const NON_STOP_ALARM_EVENT = "non_stop_alarm";

export function onNonStopAlarm(
  callback: (event: NonStopAlarmEvent) => void,
): Promise<UnlistenFn> {
  return transport.listen<NonStopAlarmEvent>(NON_STOP_ALARM_EVENT, callback);
}

export const LoopAPI = createLoopAPI(transport);
export const RoleTemplateAPI = createRoleTemplateAPI(transport);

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

export type { WebBrowserBounds, WebBrowserSnapshot } from "./ipc/web-browser-api";
export const WebBrowserAPI = createWebBrowserAPI(transport);

export const {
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
} = createAppEvents(transport);

export const SpecBoardAPI = createSpecBoardAPI(transport);
export const {
  onSpecBoardChanged,
  onSpecBoardConflict,
  onSpecBoardFileMissing,
} = createSpecBoardEvents(transport);

export type { QuitOutcomeKind, QuitAbortReason, QuitOutcome, QuitGateRegistration, AppQuitStartedPayload, AppQuitTargetPayload } from "./ipc/quit-api";
export const QuitAPI = createQuitAPI(transport);
export const {
  onAppQuitStarted,
  onAppQuitOutcome,
  onAppQuitRequested,
  onAppQuitCancelled,
} = createQuitEvents(transport);
