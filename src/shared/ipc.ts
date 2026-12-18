import { noteShow } from "./main-window-diagnostics";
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
  RemoteActivityUpdate,
  Session,
  SessionCommunication,
  SessionRepo,
  SessionAgentMessagePayload,
  SessionContextPayload,
  AgentQuotaPayload,
  SessionEnvWarningPayload,
  SessionWarning,
  PtyOutputEvent,
  PtyScreenSnapshot,
  TypingHoldSnapshot,
  AppSettings,
  AppSettingsWire,
  AgentConfig,
  AgentConfigWire,
  ProfileCellConfig,
  ProfileCellConfigWire,
  CodingAgentProfilesConfigWire,
  MainWindowDisplayState,
  SettingsSnapshot,
  AgentConfigWireInput,
  CodingAgentDefinitionWireInput,
  ProfileCellConfigWireInput,
  CodingAgentProfilesWireInput,
  SettingsSnapshotWireInput,
  CatalogReportWireInput,
  CodingAgentDefinitionProjection,
  ProfileCellConfigProjection,
  CodingAgentProfilesProjection,
  SettingsSnapshotProjection,
  CatalogReportProjection,
  MoveCodingAgentDirection,
  MoveCodingAgentRequest,
  ReorderCodingAgentRequest,
  LogLevel,
  UpdateInfo,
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
  CodingAgentEnv,
  CodingAgentDefinition,
  CodingAgentWelcomeStatus,
  CodingAgentInstallFinished,
  CatalogReport,
  ReseedResult,
  CodingAgentProfilesConfig,
  RepoMatch,
  BridgeInfo,
  AcDiscoveryResult,
  ContextTemplateOverwriteResult,
  ContextTemplateUpdate,
  AcProjectRefreshRequestedPayload,
  ProjectGroupsUpdatedPayload,
  LoopConfigDetails,
  LoopCreateInput,
  LoopCronPreview,
  LoopEventPayload,
  UnresolvedLoopTarget,
  LoopUpdateInput,
  TeamConfigResult,
  TeamAgentSource,
  TeamWizardAgentEntry,
  WindowGeometry,
  TaskUpdateResult,
  TaskSnapshot,
  WorkgroupTaskUpdatedEvent,
  ProjectRegistration,
  ArchivedProject,
  ProjectArchiveChanged,
  ErrorLogEntry,
  AgencyTemplatesStatus,
  AgencyTemplatesUpdateResult,
  RoleTemplateMeta,
  CodingAgentProfileResolution,
  ProfileAssignmentScope,
  ProfileAssignmentError,
  PreviewCodingAgentProfileSelectionRequest,
  PreviewCodingAgentProfileSelectionResult,
  ApplyCodingAgentProfileSelectionRequest,
  ApplyCodingAgentProfileSelectionResult,
  PreviewSelectionLockRemovalRequest,
  PreviewSelectionLockRemovalResult,
  ApplySelectionLockRemovalRequest,
  ApplySelectionLockRemovalResult,
  GetReplicaSelectionDefaultRequest,
  SetReplicaSelectionDefaultRequest,
  ReplicaSelectionDefaultResult,
  SelectionDefault,
  SpecBoardDocument,
  SpecBoardSnapshot,
  SpecBoardChangedEvent,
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
  ScreenshotCaptureFailedEvent,
  ScreenshotHotkeyStatus,
  WorkgroupGroupsConfig,
  NonStopReport,
  NonStopAlarmEvent,
  WebServerOwnedStatus,
  WebServerInterfaceInfo,
  ApiClientMintRequest,
  ApiClientMintResponse,
  SessionSelection,
  WatcherActivitySnapshot,
  WatcherAgentDraftEntry,
  WatcherDraftEntry,
  WatcherMatchBatch,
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

/** @deprecated v1 compatibility: the legacy per-agent default/instance
 *  scope. Superseded by {@link ProfileAssignmentScope}. */
export type ProfileSelectionScope = "default" | "instance";

export interface CodingAgentProfileSelectionUpdatedPayload {
  scope: ProfileAssignmentScope | ProfileSelectionScope | string;
  agentPath?: string;
  codingAgentId?: string;
  profile?: string | null;
  updatedCount?: number;
  restartedCount?: number;
  targetFingerprint?: string;
  errors?: ProfileAssignmentError[];
  /** Which operation produced this event; absent on legacy payloads. */
  operation?: "assign" | "assignAndLock" | "unlock" | "default";
  affectedPaths?: string[];
  removedCount?: number;
  newlyProtectedCount?: number;
  skippedLockedCount?: number;
  /** The published Matrix default on an `operation: "default"` event. */
  default?: SelectionDefault | null;
}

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

// Frozen selection set W; do not substitute runtime whitespace rules.
function hasConfigurationContent(value: string): boolean {
  return /[^\u0009-\u000D\u0020\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000\uFEFF]/u.test(value);
}

function selectConfigurationText(
  input: { command?: unknown; baseCommand?: unknown; additionalArguments?: unknown },
  key: "baseCommand" | "additionalArguments",
): string | undefined {
  const hasNew = Object.hasOwn(input, key);
  const hasOld = Object.hasOwn(input, "command");
  const current = input[key];
  const legacy = input.command;
  if ((hasNew && typeof current !== "string") || (hasOld && typeof legacy !== "string")) {
    throw new Error("Invalid configuration: command fields must be strings when present.");
  }
  if (typeof current === "string" && hasConfigurationContent(current)) return current;
  if (typeof legacy === "string" && hasConfigurationContent(legacy)) return legacy;
  if (typeof current === "string") return current;
  if (typeof legacy === "string") return legacy;
  return undefined;
}

function decodeBaseCommand<T extends AgentConfigWireInput | CodingAgentDefinitionWireInput>(
  input: T,
): Omit<T, "baseCommand" | "command"> & { command?: string } {
  const command = selectConfigurationText(input, "baseCommand");
  if (!Object.hasOwn(input, "baseCommand")) {
    return input as Omit<T, "baseCommand" | "command"> & { command?: string };
  }
  const { baseCommand: _baseCommand, command: _command, ...rest } = input;
  return command === undefined ? rest : { ...rest, command };
}

function decodeProfileCell(input: ProfileCellConfigWireInput): ProfileCellConfigProjection {
  const command = selectConfigurationText(input, "additionalArguments");
  if (!Object.hasOwn(input, "additionalArguments")) {
    return input as ProfileCellConfigProjection;
  }
  const { additionalArguments: _additionalArguments, command: _command, ...rest } = input;
  return command === undefined ? rest : { ...rest, command };
}

function decodeProfiles(input: CodingAgentProfilesWireInput): CodingAgentProfilesProjection {
  let changed = false;
  const profilesByAgent = input.profilesByAgent && Object.fromEntries(
    Object.entries(input.profilesByAgent).map(([agent, cells]) => {
      let cellsChanged = false;
      const projected = Object.fromEntries(Object.entries(cells).map(([slot, cell]) => {
        const decoded = decodeProfileCell(cell);
        if (decoded !== cell) cellsChanged = true;
        return [slot, decoded];
      }));
      if (cellsChanged) changed = true;
      return [agent, cellsChanged ? projected : cells as Record<string, ProfileCellConfigProjection>];
    }),
  );
  return changed ? { ...input, profilesByAgent } : input as CodingAgentProfilesProjection;
}

function decodeSettings(input: SettingsSnapshotWireInput): SettingsSnapshotProjection {
  const agents = input.agents?.map(decodeBaseCommand);
  const agentsChanged = agents?.some((agent, index) => agent !== input.agents![index]);
  const codingAgentProfiles = input.codingAgentProfiles && decodeProfiles(input.codingAgentProfiles);
  if (!agentsChanged && codingAgentProfiles === input.codingAgentProfiles) {
    return input as SettingsSnapshotProjection;
  }
  return {
    ...input,
    ...(agentsChanged ? { agents } : {}),
    ...(codingAgentProfiles !== input.codingAgentProfiles ? { codingAgentProfiles } : {}),
  } as SettingsSnapshotProjection;
}

function decodeCatalog(input: CodingAgentDefinitionWireInput[]): CodingAgentDefinitionProjection[] {
  const catalog = input.map(decodeBaseCommand);
  return catalog.some((row, index) => row !== input[index])
    ? catalog : input as CodingAgentDefinitionProjection[];
}

function decodeCatalogReport(input: CatalogReportWireInput): CatalogReportProjection {
  const catalog = input.catalog && decodeCatalog(input.catalog);
  return catalog === input.catalog ? input as CatalogReportProjection : { ...input, catalog };
}

// Outbound configuration writes emit only the canonical keys; internal command
// members carry effective text and never forward legacy copies.
function encodeAgent({ command, ...rest }: AgentConfig): AgentConfigWire {
  return { ...rest, baseCommand: command };
}

function encodeProfileCell({ command, ...rest }: ProfileCellConfig): ProfileCellConfigWire {
  return { ...rest, additionalArguments: command };
}

function encodeProfiles(profiles: CodingAgentProfilesConfig): CodingAgentProfilesConfigWire {
  return {
    ...profiles,
    profilesByAgent: Object.fromEntries(
      Object.entries(profiles.profilesByAgent).map(([agent, cells]) => [
        agent,
        Object.fromEntries(Object.entries(cells).map(([slot, cell]) => [slot, encodeProfileCell(cell)])),
      ]),
    ),
  };
}

function encodeSettings(settings: AppSettings): AppSettingsWire {
  return {
    ...settings,
    agents: settings.agents.map(encodeAgent),
    codingAgentProfiles: encodeProfiles(settings.codingAgentProfiles),
  };
}

export const CodingAgentsAPI = {
  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  getCatalog: (): Promise<CodingAgentDefinition[]> =>
    transport.invoke<CodingAgentDefinitionWireInput[]>("get_coding_agent_catalog")
      .then(input => decodeCatalog(input) as CodingAgentDefinition[]),

  welcomeStatus: (): Promise<CodingAgentWelcomeStatus[]> =>
    transport.invoke<CodingAgentWelcomeStatus[]>("get_coding_agent_welcome_status"),

  install: (key: string): Promise<void> =>
    transport.invoke<void>("install_coding_agent", { key }),

  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  getCatalogReport: (): Promise<CatalogReport> =>
    transport.invoke<CatalogReportWireInput>("get_coding_agent_catalog_report").then(input => decodeCatalogReport(input) as CatalogReport),

  listReseedableCommands: () =>
    transport.invoke<string[]>("list_reseedable_agent_commands"),

  reseedDefault: (command: string) =>
    transport.invoke<ReseedResult>("reseed_coding_agent_default", { command }),
};

/** The exact id order a successful adjacent move must produce:
 *  `id` swapped with its immediate neighbor in `direction`. Both reorder surfaces
 *  derive the expectation from the vector they display. */
export function expectedCodingAgentMoveOrder(
  ids: readonly string[],
  id: string,
  direction: MoveCodingAgentDirection,
): string[] {
  const from = ids.indexOf(id);
  const to = direction === "up" ? from - 1 : from + 1;
  if (from < 0 || to < 0 || to >= ids.length) return [...ids];
  const next = [...ids];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

/** The move's consistency check: the backend's authoritative order
 *  must be EXACTLY the requested swap, never merely a permutation of the same ids. */
export function assertCodingAgentMoveOrder(
  returned: readonly string[],
  expected: readonly string[],
): void {
  if (
    returned.length !== expected.length ||
    !returned.every((value, position) => value === expected[position])
  ) {
    throw new Error("The backend returned an unexpected agent order.");
  }
}

/** The saved preflight chain test; the same transport serves Tauri and WS. */
export const PreflightTestAPI = createPreflightTestAPI(transport);
export const TempRoomAPI = createTempRoomAPI(transport);
export const AudioSinkAPI = createAudioSinkAPI(transport);
export const CodingAgentsTransferAPI = createCodingAgentsTransferAPI(transport);

export const SettingsAPI = {
  // get_settings returns the flattened SettingsSnapshot (AppSettings +
  // projectPathResolution). update/save-draft still take a plain AppSettings;
  // the extra report field riding along on a round-tripped object is ignored by
  // the backend (non-deny_unknown_fields) and cannot re-pair persisted state.
  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  get: (): Promise<SettingsSnapshot> =>
    transport.invoke<SettingsSnapshotWireInput>("get_settings")
      .then(input => decodeSettings(input) as SettingsSnapshot),
  /** The narrow move command: only the requested adjacent swap is
   *  persisted; the resolved value is the backend's authoritative ordered ids. */
  moveCodingAgent: (request: MoveCodingAgentRequest) =>
    transport.invoke<string[]>("move_coding_agent", {
      id: request.id,
      neighborId: request.neighborId,
      direction: request.direction,
    }),
  /** Reorder to an absolute index; resolves the backend's ordered ids
   *  unchecked, the caller asserts them. */
  reorderCodingAgent: (request: ReorderCodingAgentRequest) =>
    transport.invoke<string[]>("reorder_coding_agent", {
      id: request.id,
      expectedIds: request.expectedIds,
      targetIndex: request.targetIndex,
    }),
  update: (settings: AppSettings) =>
    transport.invoke<void>("update_settings", { newSettings: encodeSettings(settings) }),
  saveDraft: (settings: AppSettings) =>
    transport.invoke<void>("save_settings_draft", { draft: encodeSettings(settings) }),
  openWebRemote: () => transport.invoke<void>("open_web_remote"),
  startWebServer: () => transport.invoke<boolean>("start_web_server"),
  stopWebServer: () => transport.invoke<boolean>("stop_web_server"),
  getWebServerStatus: () => transport.invoke<boolean>("get_web_server_status"),
  startApiServer: () => transport.invoke<boolean>("start_api_server"),
  stopApiServer: () => transport.invoke<boolean>("stop_api_server"),
  apiServerStatus: () => transport.invoke<boolean>("api_server_status"),
  mintApiClient: (request: ApiClientMintRequest) =>
    transport.invoke<ApiClientMintResponse>("mint_api_client", {
      root: request.root,
      scopes: request.scopes,
      label: request.label ?? null,
      expires: request.expires ?? null,
    }),
  getWebServerOwnedStatus: () =>
    transport.invoke<WebServerOwnedStatus>("get_web_server_owned_status"),
  listWebServerInterfaces: () =>
    transport.invoke<WebServerInterfaceInfo[]>("list_web_server_interfaces"),
  setSoundsEnabled: (value: boolean) =>
    transport.invoke<void>("set_sounds_enabled", { value }),
  setTerminalSnapshotsEnabled: (expected: boolean, enabled: boolean) =>
    transport.invoke<void>("set_terminal_snapshots_enabled", { expected, enabled }),
  setThemeLight: (value: boolean) =>
    transport.invoke<void>("set_theme_light", { value }),
  setMainResourceMonitorAttached: (value: boolean) =>
    transport.invoke<void>("set_main_resource_monitor_attached", { value }),
  setRailCollapse: (collapsedProjects: string[], favoritesCollapsed: boolean) =>
    transport.invoke<void>("set_rail_collapse", { collapsedProjects, favoritesCollapsed }),
  setLogLevel: (level: LogLevel) =>
    transport.invoke<void>("set_log_level", { level }),
  updateCodingAgentProfiles: (profiles: CodingAgentProfilesConfig) =>
    transport.invoke<void>("update_coding_agent_profiles", { profiles: encodeProfiles(profiles) }),
  updateCodingAgentEnvSettings: (
    agentId: string,
    envs: CodingAgentEnv[],
    isolatedHome: boolean,
  ) =>
    transport.invoke<void>("update_coding_agent_env_settings", {
      agentId,
      envs,
      isolatedHome,
    }),
  setAgentDefaultProfile: (agentPath: string, profile: string) =>
    transport.invoke<void>("set_agent_default_profile", { agentPath, profile }),
  setInstanceProfileOverride: (agentPath: string, profile: string | null) =>
    transport.invoke<void>("set_instance_profile_override", { agentPath, profile }),
  previewCodingAgentProfileSelection: (
    request: PreviewCodingAgentProfileSelectionRequest,
  ) =>
    transport.invoke<PreviewCodingAgentProfileSelectionResult>(
      "preview_coding_agent_profile_selection",
      { request },
    ),
  applyCodingAgentProfileSelection: (
    request: ApplyCodingAgentProfileSelectionRequest,
  ) =>
    transport.invoke<ApplyCodingAgentProfileSelectionResult>(
      "apply_coding_agent_profile_selection",
      { request },
    ),
  previewSelectionLockRemoval: (
    request: PreviewSelectionLockRemovalRequest,
  ) =>
    transport.invoke<PreviewSelectionLockRemovalResult>(
      "preview_selection_lock_removal",
      { request },
    ),
  applySelectionLockRemoval: (
    request: ApplySelectionLockRemovalRequest,
  ) =>
    transport.invoke<ApplySelectionLockRemovalResult>(
      "apply_selection_lock_removal",
      { request },
    ),
  getReplicaSelectionDefault: (
    request: GetReplicaSelectionDefaultRequest,
  ) =>
    transport.invoke<ReplicaSelectionDefaultResult>(
      "get_replica_selection_default",
      { request },
    ),
  setReplicaSelectionDefault: (
    request: SetReplicaSelectionDefaultRequest,
  ) =>
    transport.invoke<ReplicaSelectionDefaultResult>(
      "set_replica_selection_default",
      { request },
    ),
  resolveCodingAgentProfile: (
    agentPath: string | null,
    agentId: string,
    requestedProfile?: string | null,
  ) =>
    transport.invoke<CodingAgentProfileResolution>("resolve_coding_agent_profile", {
      agentPath,
      agentId,
      requestedProfile: requestedProfile ?? null,
    }),
  getUpdateStatus: () =>
    transport.invoke<UpdateInfo | null>("get_update_status"),
};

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
  focusMain: () => {
    if (isTauri) noteShow("focusMain");
    return transport.invoke<void>("focus_main_window"); },
  /** @deprecated use focusMain(); back-compat alias, drop at v0.9 */
  ensureTerminal: () => {
    if (isTauri) noteShow("ensureTerminal");
    return transport.invoke<void>("focus_main_window"); },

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

export const TelegramAPI = {
  attach: (sessionId: string, botId: string) =>
    transport.invoke<BridgeInfo>("telegram_attach", { sessionId, botId }),

  detach: (sessionId: string) =>
    transport.invoke<void>("telegram_detach", { sessionId }),

  listBridges: () => transport.invoke<BridgeInfo[]>("telegram_list_bridges"),

  getBridge: (sessionId: string) =>
    transport.invoke<BridgeInfo | null>("telegram_get_bridge", { sessionId }),

  sendTest: (token: string) =>
    transport.invoke<number>("telegram_send_test", { token }),

  sendImage: (botId: string, path: string, caption?: string) =>
    transport.invoke<void>("telegram_send_image", { botId, path, caption }),
};

export function onPtyResized(
  callback: (data: { sessionId: string; rows: number; cols: number }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; rows: number; cols: number }>(
    "pty_resized",
    callback
  );
}

export function onTerminalDetached(
  callback: (data: { sessionId: string; windowLabel: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; windowLabel: string }>(
    "terminal_detached",
    callback
  );
}

export function onTerminalAttached(
  callback: (data: { sessionId: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string }>("terminal_attached", callback);
}

export function onSessionGitRepos(
  callback: (data: { sessionId: string; repos: SessionRepo[] }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; repos: SessionRepo[] }>(
    "session_git_repos",
    callback
  );
}

export function onSessionCoordinatorChanged(
  callback: (data: { sessionId: string; isCoordinator: boolean }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; isCoordinator: boolean }>(
    "session_coordinator_changed",
    callback
  );
}

interface DiscoveryBranchUpdate {
  replicaPath: string;
  branch: string | null;
  repoBranches: (string | null)[];
  repoPaths: string[];
  repoDirty: (boolean | null)[];
}

export function onDiscoveryBranchUpdated(
  callback: (data: DiscoveryBranchUpdate) => void
): Promise<UnlistenFn> {
  return transport.listen<DiscoveryBranchUpdate>(
    "ac_discovery_branch_updated",
    callback
  );
}

/** The repo-keyed remote-activity sweep (CI state and base staleness): the
 *  repo-level sibling of the discovery branch event above, emitted by the Rust
 *  remote sweeper for the complete live set of repos on every round. */
export function onRemoteActivityUpdated(
  callback: (data: RemoteActivityUpdate) => void
): Promise<UnlistenFn> {
  return transport.listen<RemoteActivityUpdate>("ac_remote_activity_updated", callback);
}

export function onCoordinatorClockUpdated(
  callback: (data: { replicaPath: string; lastUserMessageAt: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ replicaPath: string; lastUserMessageAt: string }>(
    "coordinator_clock_updated",
    callback
  );
}

export function onCoordinatorAutoCloseChanged(
  callback: (data: { replicaPath: string; autoClosedAt: string | null }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ replicaPath: string; autoClosedAt: string | null }>(
    "coordinator_auto_close_changed",
    callback
  );
}

export function onCoordinatorManualCloseChanged(
  callback: (data: { replicaPath: string; manuallyClosedAt: string | null }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ replicaPath: string; manuallyClosedAt: string | null }>(
    "coordinator_manual_close_changed",
    callback
  );
}

export function onAcProjectRefreshRequested(
  callback: (data: AcProjectRefreshRequestedPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<AcProjectRefreshRequestedPayload>(
    "ac_project_refresh_requested",
    callback
  );
}

export function onProjectGroupsUpdated(
  callback: (data: ProjectGroupsUpdatedPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<ProjectGroupsUpdatedPayload>(
    "project_groups_updated",
    callback
  );
}

export function onLoopEvent(
  callback: (data: LoopEventPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<LoopEventPayload>("loop_event", callback);
}

export function onSessionIdle(
  callback: (data: { id: string; comanaged?: boolean }) => void
): Promise<UnlistenFn> {
  // `comanaged` is additive: an older payload that carries only `{ id }`
  // is still valid and is treated as false by the consumer.
  return transport.listen<{ id: string; comanaged?: boolean }>("session_idle", callback);
}

export function onSessionBusy(
  callback: (data: { id: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ id: string }>("session_busy", callback);
}

/**
 * The Co-managed transitions that do NOT coincide with the idle edge:
 * trigger (b) (a record arriving while already idle), cycle end, and exit or
 * disable mid-cycle. Emitted with `emit` to every window, like `session_idle`,
 * so a detached terminal receives it too. `reason` is null when `active` is true.
 */
export function onSessionComanagedState(
  callback: (data: { id: string; active: boolean; reason: string | null }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ id: string; active: boolean; reason: string | null }>(
    "session_comanaged_state",
    callback
  );
}

export function onSessionContext(
  callback: (data: SessionContextPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<SessionContextPayload>("session_context", callback);
}

/** Registered UNSCOPED, exactly like `onSessionContext`: the backend emits to
 *  every window so a detached terminal receives it too. */
export function onAgentQuota(
  callback: (data: AgentQuotaPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentQuotaPayload>("agent_quota", callback);
}

/**
 * The busy->idle edge the backend judged an agent turn, after the write
 * to disk landed. Registered UNSCOPED, exactly like `onSessionContext` and
 * `onSessionIdle`: the backend emits it to every window and a detached terminal
 * window must receive it too.
 */
export function onSessionAgentMessage(
  callback: (data: SessionAgentMessagePayload) => void
): Promise<UnlistenFn> {
  return transport.listen<SessionAgentMessagePayload>("session_agent_message", callback);
}

/**
 * One tick's watcher matches for one session.
 *
 * Delivery is directed at the `watchers` window label and coalesced into one batch per
 * `(session, tick)`, and nothing is emitted at all while that window does not exist. The
 * ring still records, so opening the window later shows the history.
 */
export function onWatcherMatches(
  callback: (data: WatcherMatchBatch) => void
): Promise<UnlistenFn> {
  return transport.listen<WatcherMatchBatch>("watcher_matches", callback);
}

/**
 * Re-scope an already-open watcher window.
 *
 * The window is a singleton, so its `?sessionId=` query parameter is only read on first
 * creation; every later open focuses the existing window and arrives through here instead.
 */
export function onWatchersScopeRequest(
  callback: (data: { sessionId: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string }>("watchers_scope_request", callback);
}

export function onTelegramBridgeAttached(
  callback: (data: BridgeInfo) => void
): Promise<UnlistenFn> {
  return transport.listen<BridgeInfo>("telegram_bridge_attached", callback);
}

export function onTelegramBridgeDetached(
  callback: (data: { sessionId: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string }>(
    "telegram_bridge_detached",
    callback
  );
}

export function onTelegramBridgeError(
  callback: (data: { sessionId: string; error: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; error: string }>(
    "telegram_bridge_error",
    callback
  );
}

export function onSessionEnvWarning(
  callback: (data: SessionEnvWarningPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<SessionEnvWarningPayload>(
    "session_env_warning",
    callback
  );
}

export const AcDiscoveryAPI = {
  discover: () => transport.invoke<AcDiscoveryResult>("discover_ac_agents"),
  getReplicaContextFiles: (path: string) =>
    transport.invoke<string[]>("get_replica_context_files", { path }),
  setReplicaContextFiles: (path: string, files: string[]) =>
    transport.invoke<void>("set_replica_context_files", { path, files }),
  setReplicaUnleashed: (replicaPath: string, unleashed: boolean) =>
    transport.invoke<void>("set_replica_unleashed", { replicaPath, unleashed }),
};

export const ProjectAPI = {
  fileDifference: (path: string) =>
    transport.invoke<{ count: number | null }>("get_project_file_difference", { path }),
  checkPath: (path: string) =>
    transport.invoke<boolean>("check_project_path", { path }),
  createAcProject: (path: string) =>
    transport.invoke<void>("create_ac_project", { path }),
  discover: (path: string) =>
    transport.invoke<AcDiscoveryResult>("discover_project", { path }),
  getGroups: (path: string) =>
    transport.invoke<WorkgroupGroupsConfig>("get_project_groups", { path }),
  updateGroups: (path: string, config: WorkgroupGroupsConfig) =>
    transport.invoke<WorkgroupGroupsConfig>("update_project_groups", { path, config }),
  keepCustomContextTemplate: (update: ContextTemplateUpdate) =>
    transport.invoke<void>("keep_custom_context_template", {
      path: update.projectPath,
      filename: update.filename,
      currentFileSha256: update.currentFileSha256,
      currentDefaultSha256: update.currentDefaultSha256,
    }),
  overwriteContextTemplateWithDefault: (update: ContextTemplateUpdate) =>
    transport.invoke<ContextTemplateOverwriteResult>(
      "overwrite_context_template_with_default",
      {
        path: update.projectPath,
        filename: update.filename,
        currentFileSha256: update.currentFileSha256,
        currentDefaultSha256: update.currentDefaultSha256,
      }
    ),
  open: (path: string) =>
    transport.invoke<ProjectRegistration>("open_project", { path }),
  new: (path: string) =>
    transport.invoke<ProjectRegistration>("new_project", { path }),
  remove: (path: string) => transport.invoke<void>("remove_project", { path }),
  archive: (path: string) => transport.invoke<void>("archive_project", { path }),
  unarchive: (path: string) =>
    transport.invoke<ProjectRegistration>("unarchive_project", { path }),
  listArchived: () =>
    transport.invoke<ArchivedProject[]>("list_archived_projects", {}),
};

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

export const LoopAPI = {
  create: (projectPath: string, input: LoopCreateInput) =>
    transport.invoke<LoopConfigDetails>("create_loop", {
      request: {
        projectPath,
        id: input.id ?? null,
        name: input.name,
        expr: input.expr,
        workgroup: input.workgroup,
        promptBody: input.promptBody,
        busyCoordinator: input.busyCoordinator ?? null,
        sessionStart: input.sessionStart ?? null,
        enabled: input.enabled ?? null,
      },
    }),

  update: (projectPath: string, id: string, input: LoopUpdateInput) =>
    transport.invoke<LoopConfigDetails>("update_loop", {
      request: {
        projectPath,
        id,
        name: input.name ?? null,
        expr: input.expr ?? null,
        workgroup: input.workgroup ?? null,
        promptBody: input.promptBody ?? null,
        busyCoordinator: input.busyCoordinator ?? null,
        sessionStart: input.sessionStart ?? null,
        enabled: input.enabled ?? null,
      },
    }),

  delete: (projectPath: string, id: string) =>
    transport.invoke<void>("delete_loop", { projectPath, id }),

  setEnabled: (projectPath: string, id: string, enabled: boolean) =>
    transport.invoke<LoopConfigDetails>("toggle_loop", {
      projectPath,
      id,
      enabled,
    }),

  runNow: (projectPath: string, id: string) =>
    transport.invoke<LoopConfigDetails>("run_loop_now", { projectPath, id }),

  getConfig: (projectPath: string, id: string) =>
    transport.invoke<LoopConfigDetails>("get_loop_config", { projectPath, id }),

  listUnresolvedTargets: () =>
    transport.invoke<UnresolvedLoopTarget[]>("list_unresolved_loop_targets"),

  previewCron: (expr: string) =>
    transport.invoke<LoopCronPreview>("preview_loop_cron", { expr }),
};

export const RoleTemplateAPI = {
  list: () => transport.invoke<RoleTemplateMeta[]>("list_role_templates"),
  status: () => transport.invoke<AgencyTemplatesStatus>("get_agency_templates_status"),
  updateAgencyTemplates: () =>
    transport.invoke<AgencyTemplatesUpdateResult>("update_agency_templates"),
};

function isUnknownRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function normalizeTeamConfigResult(value: unknown): TeamConfigResult {
  if (!isUnknownRecord(value)) {
    throw new Error("Invalid get_team_config response: expected an object");
  }

  const agents = value.agents;
  if (!isStringArray(agents)) {
    throw new Error(
      "Invalid get_team_config response: agents must be an array of strings",
    );
  }

  const coordinator = value.coordinator;
  if (typeof coordinator !== "string") {
    throw new TypeError("Invalid get_team_config response: coordinator must be a string");
  }

  const rawRepos = value.repos;
  if (!Array.isArray(rawRepos)) {
    throw new TypeError(
      "Invalid get_team_config response: repos must be an array of { url: string; agents: string[] }",
    );
  }
  const repos: { url: string; agents: string[] }[] = [];
  for (const rawRepo of rawRepos) {
    if (
      !isUnknownRecord(rawRepo)
      || typeof rawRepo.url !== "string"
      || !isStringArray(rawRepo.agents)
    ) {
      throw new Error(
        "Invalid get_team_config response: repos must be an array of { url: string; agents: string[] }",
      );
    }
    repos.push({ url: rawRepo.url, agents: [...rawRepo.agents] });
  }

  const rawContextAlertPercentages = value.contextAlertPercentages;
  let contextAlertPercentages: number[];
  if (rawContextAlertPercentages === undefined) {
    contextAlertPercentages = [];
  } else if (
    Array.isArray(rawContextAlertPercentages)
    && rawContextAlertPercentages.every(
      (percentage) => typeof percentage === "number" && Number.isFinite(percentage),
    )
  ) {
    contextAlertPercentages = [...rawContextAlertPercentages];
  } else {
    throw new Error(
      "Invalid get_team_config response: contextAlertPercentages must be an array of finite numbers",
    );
  }

  return {
    agents: [...agents],
    coordinator,
    repos,
    contextAlertPercentages,
  };
}

export const EntityAPI = {
  createAgentMatrix: (
    projectPath: string,
    name: string,
    description: string,
    roleTemplateId?: string | null,
  ) =>
    transport.invoke<void>("create_agent_matrix", {
      projectPath,
      name,
      description,
      roleTemplateId: roleTemplateId ?? null,
    }),

  deleteAgentMatrix: (projectPath: string, agentPath: string) =>
    transport.invoke<void>("delete_agent_matrix", { projectPath, agentPath }),

  listAllAgents: (projectPaths: string[], destinationProjectPath?: string) =>
    transport.invoke<(TeamWizardAgentEntry & { description: string })[]>(
      "list_all_agents",
      { projectPaths, ...(destinationProjectPath !== undefined ? { destinationProjectPath } : {}) }
    ),

  createTeam: (
    projectPath: string,
    name: string,
    agents: string[],
    coordinator: string,
    repos: { url: string; agents: string[] }[],
    contextAlertPercentages: number[],
    agentSources?: TeamAgentSource[],
  ) =>
    transport.invoke<void>("create_team", {
      projectPath,
      name,
      agents,
      coordinator,
      repos,
      contextAlertPercentages,
      ...(agentSources !== undefined ? { agentSources } : {}),
    }),

  deleteTeam: (projectPath: string, teamName: string) =>
    transport.invoke<void>("delete_team", { projectPath, teamName }),

  updateTeam: (
    projectPath: string,
    teamName: string,
    agents: string[],
    coordinator: string,
    repos: { url: string; agents: string[] }[],
    contextAlertPercentages: number[],
  ) =>
    transport.invoke<void>("update_team", {
      projectPath,
      teamName,
      agents,
      coordinator,
      repos,
      contextAlertPercentages,
    }),

  getTeamConfig: (projectPath: string, teamName: string) =>
    transport.invoke<unknown>("get_team_config", { projectPath, teamName })
      .then(normalizeTeamConfigResult),

  createWorkgroup: (projectPath: string, teamName: string, taskTitle?: string) =>
    transport.invoke<void>("create_workgroup", {
      projectPath,
      teamName,
      taskTitle: taskTitle ?? "",
    }),

  deleteWorkgroup: (projectPath: string, workgroupName: string, force?: boolean) =>
    transport.invoke<void>("delete_workgroup", { projectPath, workgroupName, force: force ?? false }),
};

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

// Embedded web browser over the central pane. Bounds are physical
// pixels relative to the main window client area.
export interface WebBrowserBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WebBrowserSnapshot {
  url: string;
  title: string;
  loading: boolean;
  visible: boolean;
}

export const WebBrowserAPI = {
  show: (bounds: WebBrowserBounds) =>
    transport.invoke<WebBrowserSnapshot>("web_browser_show", { bounds }),
  hide: () => transport.invoke<WebBrowserSnapshot>("web_browser_hide"),
  navigate: (url: string) =>
    transport.invoke<WebBrowserSnapshot>("web_browser_navigate", { url }),
  go: (delta: -1 | 1) => transport.invoke<void>("web_browser_go", { delta }),
  reload: () => transport.invoke<WebBrowserSnapshot>("web_browser_reload"),
  snapshot: () => transport.invoke<WebBrowserSnapshot>("web_browser_snapshot"),
};

export function onWebBrowserState(
  callback: (snapshot: WebBrowserSnapshot) => void
): Promise<UnlistenFn> {
  return transport.listen<WebBrowserSnapshot>("web_browser_state", callback);
}

export function onWebBrowserOpenRequested(
  callback: (snapshot: WebBrowserSnapshot) => void
): Promise<UnlistenFn> {
  return transport.listen<WebBrowserSnapshot>("web_browser_open_requested", callback);
}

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

/** Round 5 - the pass started; the payload carries its nodes in pass order (`null` from an older backend's unit payload). */
export function onAgentUpdatesStarted(
  callback: (payload: { nodes: AgentUpdateNode[] } | null) => void
): Promise<UnlistenFn> {
  return transport.listen<{ nodes: AgentUpdateNode[] } | null>(
    "agent_updates_started",
    (payload) => callback(payload ?? null)
  );
}

export function onAgentUpdatePrompt(
  callback: (prompt: AgentUpdatePrompt) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdatePrompt>("agent_update_prompt", (prompt) =>
    callback(prompt)
  );
}

/** A prompt stopped being pending (answered on any surface, or timed out after 60s).
 * The payload names the closed prompt so a client clears only that one
 * (`null` when an older backend still sends its unit payload). */
export function onAgentUpdatePromptClosed(
  callback: (closed: AgentUpdateCommandRef | null) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateCommandRef | null>(
    "agent_update_prompt_closed",
    (payload) => callback(payload ?? null)
  );
}

export function onAgentUpdatesFinished(
  callback: (payload: { results: AgentUpdateResult[]; pacmanSkips?: PacmanSkip[] }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ results: AgentUpdateResult[]; pacmanSkips?: PacmanSkip[] }>(
    "agent_updates_finished",
    (payload) => callback(payload)
  );
}

/** One silent Coding Agent install finished (ok or failed). */
export function onCodingAgentInstallFinished(
  callback: (payload: CodingAgentInstallFinished) => void
): Promise<UnlistenFn> {
  return transport.listen<CodingAgentInstallFinished>(
    "coding_agent_install_finished",
    (payload) => callback(payload)
  );
}

/** Round 5 - a command's update sequence started; the payload is its pass node with `installBefore` filled. */
export function onAgentUpdateCommandStarted(
  callback: (node: AgentUpdateNode) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateNode>("agent_update_command_started", (node) =>
    callback(node)
  );
}

/** Round 5 - a prompted target left the pass (its prompt was answered No, or expired). */
export function onAgentUpdateCommandSkipped(
  callback: (ref: AgentUpdateCommandRef) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateCommandRef>("agent_update_command_skipped", (ref) =>
    callback(ref)
  );
}

/** A command's update sequence ended (ok, failed, or panicked). */
export function onAgentUpdateCommandFinished(
  callback: (result: AgentUpdateResult) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateResult>("agent_update_command_finished", (result) =>
    callback(result)
  );
}

/** A command's update sequence ended and its post-update probe is running; the payload is
 *  that one command's ref. The row is no longer running, is not yet terminal, and stays cancellable. */
export function onAgentUpdateCommandVerifying(
  callback: (ref: AgentUpdateCommandRef) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateCommandRef>("agent_update_command_verifying", (ref) =>
    callback(ref)
  );
}

/** The pass's cancellation state changed; the payload is the FULL snapshot, not a delta. */
export function onAgentUpdateCancellationChanged(
  callback: (payload: AgentUpdateCancellationChanged) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentUpdateCancellationChanged>(
    "agent_update_cancellation_changed",
    (payload) => callback(payload)
  );
}

/** A probe result was committed to the backend's install cache; carries that state's `seq`. */
export function onAgentInstallStateChanged(
  callback: (payload: AgentInstallStateChanged) => void
): Promise<UnlistenFn> {
  return transport.listen<AgentInstallStateChanged>(
    "agent_install_state_changed",
    (payload) => callback(payload)
  );
}

export function onCodingAgentProfilesUpdated(
  callback: () => void
): Promise<UnlistenFn> {
  return transport.listen<unknown>("coding_agent_profiles_updated", () => callback());
}

export function onRoomIdleConfirmationUpdated(
  callback: () => void
): Promise<UnlistenFn> {
  return transport.listen<Record<string, never>>("room_idle_confirmation_updated", () => callback());
}

export function onCodingAgentSettingsUpdated(
  callback: (payload: { op: string; agentId: string | null }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ op: string; agentId: string | null }>(
    "coding_agent_settings_updated",
    (payload) => callback(payload)
  );
}

export function onScreenshotCaptureSaved(
  callback: (data: ScreenshotCaptureResult) => void
): Promise<UnlistenFn> {
  return transport.listen<ScreenshotCaptureResult>(
    "screenshot_capture_saved",
    callback
  );
}

export function onScreenshotCaptureFailed(
  callback: (data: ScreenshotCaptureFailedEvent) => void
): Promise<UnlistenFn> {
  return transport.listen<ScreenshotCaptureFailedEvent>(
    "screenshot_capture_failed",
    callback
  );
}

/** Final Wayland hotkey status (after startup and after each Settings save). */
export function onScreenshotHotkeyStatusChanged(
  callback: (status: ScreenshotHotkeyStatus) => void
): Promise<UnlistenFn> {
  return transport.listen<ScreenshotHotkeyStatus>(
    "screenshot_hotkey_status_changed",
    callback
  );
}

export function onCodingAgentEnvSettingsUpdated(
  callback: (data: { agentId: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ agentId: string }>(
    "coding_agent_env_settings_updated",
    callback
  );
}

export function onCodingAgentProfileSelectionUpdated(
  callback: (data: CodingAgentProfileSelectionUpdatedPayload) => void
): Promise<UnlistenFn> {
  return transport.listen<CodingAgentProfileSelectionUpdatedPayload>(
    "coding_agent_profile_selection_updated",
    callback
  );
}

export function onLastPrompt(
  callback: (data: { sessionId: string; text: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; text: string }>(
    "last_prompt",
    callback
  );
}

export function onTelegramIncoming(
  callback: (data: { sessionId: string; text: string; from: string }) => void
): Promise<UnlistenFn> {
  return transport.listen<{ sessionId: string; text: string; from: string }>(
    "telegram_incoming",
    callback
  );
}

export function onWorkgroupTaskUpdated(
  callback: (data: WorkgroupTaskUpdatedEvent) => void
): Promise<UnlistenFn> {
  return transport.listen<WorkgroupTaskUpdatedEvent>(

    "workgroup_task_updated",
    callback
  );
}

export const SpecBoardAPI = {
  open: () => transport.invoke<void>("open_spec_board_window"),
  new: (repoRoot?: string | null) =>
    transport.invoke<SpecBoardDocument>("spec_board_new", { repoRoot: repoRoot ?? null }),
  pickOpen: (repoRoot?: string | null) =>
    transport.invoke<SpecBoardDocument | null>("spec_board_pick_open", { repoRoot: repoRoot ?? null }),
  openFile: (path: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_open", { path }),
  save: (docId: string, content: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_save", { docId, content }),
  pickSave: (docId: string, content: string, repoRoot?: string | null) =>
    transport.invoke<SpecBoardDocument | null>("spec_board_pick_save", { docId, content, repoRoot: repoRoot ?? null }),
  updateContent: (docId: string, content: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_update_content", { docId, content }),
  listSnapshots: (docId: string) =>
    transport.invoke<SpecBoardSnapshot[]>("spec_board_list_snapshots", { docId }),
  checkoutSnapshot: (docId: string, snapshotId: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_checkout_snapshot", { docId, snapshotId }),
  applyExternal: (docId: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_apply_external", { docId }),
  keepMine: (docId: string) =>
    transport.invoke<SpecBoardDocument>("spec_board_keep_mine", { docId }),
  close: (docId: string) =>
    transport.invoke<void>("spec_board_close", { docId }),
};

export function onSpecBoardChanged(callback: (payload: SpecBoardChangedEvent) => void): Promise<UnlistenFn> {
  return transport.listen<SpecBoardChangedEvent>("spec_board_changed", callback);
}

export function onSpecBoardConflict(callback: (payload: SpecBoardDocument) => void): Promise<UnlistenFn> {
  return transport.listen<SpecBoardDocument>("spec_board_conflict", callback);
}

export function onSpecBoardFileMissing(callback: (payload: { docId: string; path: string }) => void): Promise<UnlistenFn> {
  return transport.listen<{ docId: string; path: string }>("spec_board_file_missing", callback);
}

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

/** Main only. A missing or stalled diagnostic command must never affect close. */
export function logQuit(closeId: string, stage: QuitStage, fields?: {
  attemptId?: string; epoch?: number; count?: number; outcome?: QuitOutcomeKind;
}): void {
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
}

export const QuitAPI = {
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
};

/** Main-only start event for its own pending attempt; scoped to this window. */
export function onAppQuitStarted(
  callback: (payload: AppQuitStartedPayload) => void,
): Promise<UnlistenFn> {
  return transport.listen<AppQuitStartedPayload>("app_quit_started", callback, {
    scopeToCurrentWindow: true,
  });
}

// Main scopes outcomes. The unregistered Spec Board listens as Any and receives
// emit_to regardless of label. Both filter epochs since label scope cannot isolate payloads.
export function onAppQuitOutcome(
  callback: (payload: QuitOutcome) => void,
  options?: ListenOptions,
): Promise<UnlistenFn> {
  return transport.listen<QuitOutcome>("app_quit_outcome", callback, options);
}

/** Consent request targeted at this gate window; scoped to the current window. */
export function onAppQuitRequested(
  callback: (payload: AppQuitTargetPayload) => void,
): Promise<UnlistenFn> {
  return transport.listen<AppQuitTargetPayload>("app_quit_requested", callback, {
    scopeToCurrentWindow: true,
  });
}

/** The round this gate belonged to was cancelled; scoped to the current window. */
export function onAppQuitCancelled(
  callback: (payload: AppQuitTargetPayload) => void,
): Promise<UnlistenFn> {
  return transport.listen<AppQuitTargetPayload>("app_quit_cancelled", callback, {
    scopeToCurrentWindow: true,
  });
}
