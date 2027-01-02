export type * from "./types/session";
export type * from "./types/watchers";
export type * from "./types/terminal-output";
export type * from "./types/co-managed";
export type * from "./types/settings-path-report";
export type * from "./types/agent-updates";
export type * from "./types/resource-watchdog";
export * from "./types/ui-automation";
export type * from "./types/profile-selection";
export type * from "./types/project-records";

import type { SavedPair, SelectionState } from "./types/profile-selection";
import type { ResourceWatchdogAction } from "./types/resource-watchdog";
import type { Session, SessionBackendKind, SessionSelection } from "./types/session";
import type { JsonValue, ProjectPathResolution } from "./types/settings-path-report";
import type { QuotaSourceEntry, WatcherEntry } from "./types/watchers";

export interface ConfigSeedConfig {
  enabled: boolean;
  dest: string;
}

export interface AgentBackendConfig {
  kind?: SessionBackendKind;
  image?: string;
}

/** One approved helper program of a coding agent; `pattern` must match its whole file name. */
export interface ResponseCloseHelper {
  pattern: string;
  enabled: boolean;
}

/** Any other JSON value is kept verbatim and approves nothing. */
export type ResponseCloseHelperEntry = ResponseCloseHelper | JsonValue;

/** `error` says why the pattern is ignored; `broad` that it also matches ordinary programs. */
export interface ResponseCloseHelperPreview {
  error: string | null;
  broad: boolean;
}

export interface AgentConfig {
  id: string;
  /** Backend-derived legacy base command/env identity; informational, not authority or an alternate lookup. */
  id_hash?: string;
  /** Original configured hash leaves; informational only, with no frontend hash computation. */
  id_hash_debug?: string[];
  label: string;
  command: string;
  color: string;
  envs: CodingAgentEnv[];
  isolatedHome: boolean;
  instructionsFilename?: string;
  /** Size in bytes above which a launch warns; omitted means the command's default. */
  instructionsMaxBytes?: number;
  configSeed?: ConfigSeedConfig;
  contextRegex?: string;
  responseCloseHelpers?: ResponseCloseHelperEntry[];
  backend?: AgentBackendConfig;
  /** Backend-owned zero-based position in the registered `agents` vector.
   *  Read-only mirror of P1's serialized Rust field; the UI renders the vector
   *  order it receives and never writes ordinals itself. */
  order?: number;
  /** Optional finite command run before every launch; omitted when unset. */
  preflight?: string;
  /** Positive whole seconds; omitted means the backend default (60). */
  preflightTimeoutSeconds?: number;
}

/** The one narrow move request both UI surfaces send. */
export type MoveCodingAgentDirection = "up" | "down";

export interface MoveCodingAgentRequest {
  id: string;
  neighborId: string;
  direction: MoveCodingAgentDirection;
}

/** Reorder one coding agent to an absolute index (remove, then insert). */
export interface ReorderCodingAgentRequest {
  id: string;
  expectedIds: string[];
  targetIndex: number;
}

export type CodingAgentEnvSource = "user" | "system";

export interface CodingAgentEnv {
  key: string;
  value: string;
  source: CodingAgentEnvSource;
  enabled: boolean;
}

export interface CodingAgentDefinition {
  key: string;
  label: string;
  description: string;
  color: string;
  command: string;
  instructionsFilename?: string;
  envs: CodingAgentEnv[];
  isolatedHome: boolean;
  configSeed?: ConfigSeedConfig;
  removable: boolean;
  /** Per-agent update-command sequence seeded by AC: an ORDERED
   * array of COMPLETE command strings, each executed sequentially (e.g.
   * ["claude --update"] or ["claude --update", "npm i -g @scope/cli"]).
   * NOT argv tokens. Empty = no update command. Consumed by the startup
   * update pass (`build_update_plan`) and listed by the Settings
   * Auto-update table. */
  updateCommands: string[];
  /** Stable catalog default for auto-update; the per-user choice lives in AppSettings.agentAutoUpdateByCommand. Inert: the runtime reads only `AppSettings.agentAutoUpdateByCommand`. */
  autoUpdate: boolean;
  /** Optional idle-burst filter for this agent's sessions. Catalog-only:
   * it is never part of the `settings.agents[]` snapshot and is resolved from
   * the effective catalog at every spawn. Absent or `null` leaves the filter
   * off; an absent subfield takes AC's shipped default. */
  idleBurst?: {
    maxBytes?: number;
    maxSecs?: number;
    priorSilenceSecs?: number;
  } | null;
  /** Optional per-OS install command; one COMPLETE shell command string
   *  per platform key. Catalog-only, local-patchable, and never part of the
   *  `settings.agents[]` snapshot. The Welcome screen reads the RESOLVED value
   *  from `CodingAgentWelcomeStatus`, not this object. */
  installCommands?: { default: string; windows?: string; macos?: string; linux?: string };
}

export type CodingAgentTestedLevel = "high" | "medium" | "low";

/** Welcome-screen only. Computed per effective catalog entry by the
 *  backend: live PATH presence (never persisted, never cached), the static
 *  tested-confidence level (code, never read from a catalog file) and the
 *  install command already resolved for THIS OS. */
export interface CodingAgentWelcomeStatus {
  key: string;
  installed: boolean;
  testedLevel: CodingAgentTestedLevel | null;
  installCommand: string | null;
}

/** One silent install finished. `ok` reports the command exit status;
 *  the authoritative "is it installed now" answer is a fresh
 *  `get_coding_agent_welcome_status` read, which the Welcome screen performs on
 *  this event. */
export interface CodingAgentInstallFinished {
  key: string;
  command: string;
  ok: boolean;
  /** P3: single-line outcome reason. `ok`, `exit code 3`, `timed out after 300s (killed)`, ... */
  detail: string;
  /** P3: the child exit code, or null when no status was observed (timeout, spawn failure, signal). */
  exitCode: number | null;
  /** P3 section 2c: `""` on success, else the last 8 KiB of the stream, plus one prefixed marker line when cut. */
  stdout: string;
  stderr: string;
}

export type CatalogDiagnostic = { code: string; path: string; reason: string };
export type CatalogReport = {
  primaryProjectRoot: string | null;
  sourcePath: string | null;
  catalog: CodingAgentDefinition[];
  warnings: CatalogDiagnostic[];
  unavailable: CatalogDiagnostic | null;
};

export interface ReseedResult {
  dest: string;
  backupPath: string;
}

export interface CodingAgentProfilesConfig {
  schemaVersion: number;
  profileSlots: Record<string, ProfileSlotConfig>;
  defaultProfileByAgent: Record<string, string>;
  profilesByAgent: Record<string, Record<string, ProfileCellConfig>>;
  profileLabelsByAgent: Record<string, Record<string, string>>;
}

export interface ProfileSlotConfig {
  label: string;
}

export interface ProfileCellConfig {
  /** Backend-derived identity of this pair's configured baseCommand + additionalArguments/env; not authority or a lookup. */
  id_hash?: string;
  /** Original configured hash leaves; informational only, with no frontend hash computation. */
  id_hash_debug?: string[];
  enabled: boolean;
  command: string;
  env: Record<string, string>;
  notes: string;
  /** Optional profile preflight, run after the Coding Agent one. */
  preflight?: string;
  /** This profile's own timeout; never inherits the agent timeout. */
  preflightTimeoutSeconds?: number;
}

export type {
  PreflightDraftStage,
  PreflightStageReport,
  PreflightStageSource,
  PreflightStageStatus,
  PreflightTargetDescription,
  PreflightTestDraft,
  PreflightTestSnapshot,
  PreflightTestTarget,
} from "./preflightTypes";

export interface CodingAgentProfileResolution {
  requestedProfile: string;
  effectiveProfile: string;
  fallbackChain: string[];
  fallbackApplied: boolean;
  requestedProfileInput: string | null;
  instanceProfileOverride: string | null;
  originDefaultProfile: string | null;
  agentDefaultProfile: string | null;
  warnings: string[];
}

export interface RepoMatch {
  name: string;
  path: string;
  agents: string[];
}

export interface TelegramBotConfig {
  id: string;
  label: string;
  token: string;
  chatId: number;
  color: string;
}

export type TelegramPollFailureLogLevel = "debug" | "warn" | "error";

export type TelegramPollRecoveryLogLevel =
  | "debug"
  | "info"
  | "warn"
  | "error";

export interface TelegramNetworkPollErrorLogging {
  firstFailureLevel: TelegramPollFailureLogLevel;
  transientRepeatLevel: TelegramPollFailureLogLevel;
  sustainedLevel: TelegramPollFailureLogLevel;
  sustainedAfterSeconds: number;
  sustainedRepeatSeconds: number;
  recoveryLevel: TelegramPollRecoveryLogLevel;
}

export interface BridgeInfo {
  botId: string;
  botLabel: string;
  sessionId: string;
  status: BridgeStatus;
  color: string;
}

export type BridgeStatus = "active" | { error: string } | "detaching";

export const SESSION_WARNING_KINDS = [
  "container-path-in-host-field",
  "outside-mount",
  "no-value",
  "protocol-mismatch", "self-handoff-failed",
  "instructions-too-large",
] as const;

export type SessionWarningKind = (typeof SESSION_WARNING_KINDS)[number];

export interface SessionWarning {
  sessionId: string;
  key: string;
  kind: SessionWarningKind;
  message: string;
}

export type SessionEnvWarningPayload = SessionWarning;

export interface WindowGeometry {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Saved display state of the unified main window. Deliberately only the
 *  two states Rust can persist (`normal`, `maximized`); minimized and fullscreen
 *  are transient and are never persisted as a placement. */
export type MainWindowDisplayState = "normal" | "maximized";

export interface ScreenshotOverlayState {
  captureId: string;
  monitorId: number;
  monitorX: number;
  monitorY: number;
  width: number;
  height: number;
  scaleFactor: number;
  imageDataUrl: string;
  sessionId: string;
  sessionName: string;
  targetDirectory: string;
}

export interface ScreenshotSelection {
  captureId: string;
  monitorId: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ScreenshotCaptureResult {
  path: string;
  sessionId: string;
  sessionName: string;
}

export interface ScreenshotCaptureFailedEvent {
  message: string;
}

export interface ScreenshotHotkeyStatus {
  configured: string;
  registered: boolean;
  error: string | null;
}

export type MainSidebarSide = "left" | "right";

export type LogLevel = "error" | "warn" | "info" | "debug" | "trace";

export type WebServerOwnershipState =
  | "starting"
  | "ownedRunning"
  | "stopping"
  | "externalListening"
  | "stopped";

/** Reason the last web server start failed. `bind` is ALWAYS the raw
 *  settings string (never the canonical SocketAddr form), so a consumer that
 *  cross-checks it against `WebServerInterfaceInfo` must gate on an IPv4 shape
 *  first. `detail` is the verbatim OS error. */
export interface WebServerBindFailure {
  bind: string;
  port: number;
  detail: string;
}

/** One IPv4 address currently assigned to an adapter, offerable as a
 *  bind. Loopback, link-local and unspecified are filtered out by the backend. */
export interface WebServerInterfaceInfo {
  address: string;
  interfaceName: string;
  isVirtual: boolean;
}

export interface WebServerOwnedStatus {
  listening: boolean;
  owned: boolean;
  externalListening: boolean;
  openAllowed: boolean;
  bind: string;
  port: number;
  state: WebServerOwnershipState;
  // Required, not optional: serde always emits the key, `null` when absent.
  bindFailure: WebServerBindFailure | null;
}

export type ApiClientMintScope = "send" | "list-peers-lean" | "session-transport";

export interface ApiClientMintRequest {
  root: string;
  scopes: ApiClientMintScope[];
  label?: string | null;
  expires?: string | null;
}

export interface ApiClientMintResponse {
  clientId: string;
  token: string;
  boundFqn: string;
  boundRoot: string;
  scopes: string[];
  expiresAt: string | null;
  note: string;
}

export interface AppSettings {
  defaultShell: string;
  defaultShellArgs: string[];
  agents: AgentConfig[];
  codingAgentProfiles: CodingAgentProfilesConfig;
  telegramBots: TelegramBotConfig[];
  telegramNetworkPollErrorLogging: TelegramNetworkPollErrorLogging;
  restoreCoordinatorWakeState: boolean;
  restartResumeWakeWorkingAgents: boolean;
  restartResumeOrchestratorPrompt: string;
  restartResumeAgentPrompt: string;
  sidebarAlwaysOnTop: boolean;
  raiseTerminalOnClick: boolean; autoHideGroupRail?: boolean;
  soundsEnabled: boolean;
  teamIdleBeepEnabled: boolean;
  projectSkillSeeding?: { questionBoard: boolean; selfHandoff: boolean };
  roomIdleConfirmationSeconds?: number;
  /** Record context history (desktop); omitted resolves to false. */
  contextHistoryEnabled?: boolean;
  /** Days of context history to keep, 1..365; omitted resolves to 30. */
  contextHistoryRetentionDays?: number;
  /** 1..8 ascending unique session counts (1..10000); omitted resolves in Rust. */
  contextHistorySessionWindows?: number[];
  /** Session count for the sidebar colour; falls back to the last window. */
  contextHistoryColorSessions?: number;
  voiceToTextEnabled: boolean;
  geminiApiKey: string;
  geminiModel: string;
  voiceAutoExecute: boolean;
  voiceAutoExecuteDelay: number;
  sidebarZoom: number;
  terminalZoom: number;
  mainZoom: number;
  sidebarGeometry: WindowGeometry | null;
  terminalGeometry: WindowGeometry | null;
  mainGeometry: WindowGeometry | null;
  /** Optional so existing AppSettings literals and the ui harness keep
   *  compiling; omission means `normal`. Rust always serializes the field. */
  mainWindowDisplayState?: MainWindowDisplayState;
  mainSidebarWidth: number;
  mainSidebarSide: MainSidebarSide;
  mainAlwaysOnTop: boolean;
  mainResourceMonitorAttached: boolean;
  webServerEnabled: boolean;
  webServerPort: number;
  webServerBind: string;
  webServerSendUrlToTelegramOnStart?: boolean;
  apiServerEnabled: boolean;
  apiServerPort: number;
  apiServerBind: string;
  terminalSnapshotsEnabled: boolean;
  projectPath: string | null;
  projectPaths: string[];
  archivedProjectPaths: string[];
  sidebarStyle: string;
  selectedRowRailWidth: string;
  selectedRowRailColor: string;
  onboardingDismissed: boolean;
  coordSortByActivity: boolean;
  alwaysShowSelectedWorkgroup?: boolean;
  autoGenerateTaskTitle: boolean;
  agentTemplatesPath: string | null;
  themeLight: boolean;
  railCollapsedProjects?: string[];
  railFavoritesCollapsed?: boolean;
  specBoardEnabled: boolean;
  webBrowserEnabled: boolean;
  gitSweepConcurrency: number;
  gitSweepMinIntervalSecs: number;
  menuGuardEnabled?: boolean;
  remoteAgentHelpEnabled?: boolean;
  // Remote activity switches are editable in Feature flags. Intervals remain file-only.
  ciActivityEnabled?: boolean;
  ciActivityNotifyOrchestrator?: boolean;
  branchStalenessEnabled?: boolean;
  branchStalenessNotifyOrchestrator?: boolean;
  ciSweepMinIntervalSecs?: number;
  branchStalenessIntervalSecs?: number;
  resourceMonitorEnabled: boolean;
  maxConcurrentAgentProcesses: number;
  resourceWatchdogAction: ResourceWatchdogAction;
  agentGroupWarnPrivateBytes: number;
  agentGroupKillPrivateBytes: number;
  agentProcessKillPrivateBytes: number;
  resourceKeepLastSnapshot: boolean;
  resourceBackoffPolling: boolean;
  coordinatorIdleBadgeYellowMinutes: number;
  coordinatorIdleBadgeRedMinutes: number;
  coordinatorAutoCloseEnabled: boolean;
  coordinatorAutoCloseMinutes: number;
  coordinatorAutoCloseSkipTelegramAssigned: boolean;
  coordinatorCascadeCloseEnabled: boolean;
  npmUpdateNotificationsEnabled: boolean;
  remoteBlockingMenusEnabled: boolean;
  autoSelfClearEnabled: boolean;
  autoSelfClearByAgent: Record<string, boolean>;
  /** Per-command auto-update policy, keyed by the catalog COMMAND
   * string (not the agent id: several profiles can share one command; the
   * software is the update unit). Absent = never asked (the startup dialog
   * asks once, default No); true = run this command's updateCommands at
   * startup; false = never ask again. Replaces the two inert
   * agent-id-keyed maps. */
  agentAutoUpdateByCommand: Record<string, boolean>;
  containerCredentialsFromHost: boolean;
  logLevel: LogLevel | null;
  activityLogEnabled: boolean;
  ipcBlackBoxEnabled: boolean; // renderer IPC black box; the backend reads it once at start
  /** Seconds the automatic typing hold stays active after the last qualifying keystroke in a
   *  session. The backend reads it live and clamps it to 1..3600; optional so a snapshot
   *  saved before the field reads as the backend default (30). */
  typingHoldSeconds?: number;
  responseCloseEnabled?: boolean;
  responseCloseIdleSeconds?: number;
  screenshotCaptureHotkey?: string;
  /** AC keeps its own key binding block in Omarchy's hypr/bindings.lua. */
  screenshotHyprlandBind?: boolean;
  screenshotCopyPath?: boolean; // #5178 copy the PNG path, not the image
  /** Sidebar compact toggle hotkey, e.g. "Ctrl+Shift+E"; an invalid value blocks the save. */
  sidebarCompactHotkey?: string;
  /** Mask for numbering NEW room directories: one `#` per zero-padded digit.
   * Optional so a snapshot saved before the field reads as the backend default ("##"). */
  roomNumberMask?: string;
  /**
   * Root-level watcher patterns, keyed by watcher id. Optional because the Rust
   * field skips serializing while the map is empty, so a user who configures nothing never
   * sees the key appear.
   */
  watchers?: Record<string, WatcherEntry>;
  /** Root-level weekly-quota sources, keyed by agent id. Optional because the
   *  Rust field skips serializing while the map is empty. */
  quotaSources?: Record<string, QuotaSourceEntry>;
  /** Geometry of the watcher activity window; skipped while unset. */
  watchersGeometry?: WindowGeometry;
  // OPTIONAL on purpose, following the remote-activity block above: Rust
  // serializes all six unconditionally, so a loaded settings object always carries
  // them, and no complete-literal builder outside this phase needs updating.
  jevApiKey?: string;
  jevModel?: string;
  jevEndpoint?: string;
  jevTimeoutSecs?: number;
  jevThreshold?: number;
  jevMargin?: number;
  /** Global Co-managed switch. Absent or `false` = off.
   *  Off by default: the feature is in development. */
  coManagedEnabled?: boolean;
  /** Installation actions are opt-in. Absent or false = off. */
  codingAgentInstallEnabled?: boolean;
  /** Controls container options visibility only; does not change runtime behavior. */
  containerOptionsEnabled?: boolean;
}

/** The flattened `get_settings` response: the runtime-selected AppSettings plus
 *  the structured resolution report. */
export interface SettingsSnapshot extends AppSettings {
  projectPathResolution: ProjectPathResolution;
  /** Absolute path of the instance settings.30.instance.no-git.json this snapshot came
   *  from, or null when the backend could not resolve its config dir. Read-only
   *  metadata: it is never edited, never part of a save payload. */
  settingsFilePath: string | null;
  /** Read-only response metadata: true when the local settings overlay
   *  owns top-level `agents`, so the backend refuses moves. Never part of
   *  AppSettings or a draft. */
  overlayOwnsAgents: boolean;
  /** Read-only response metadata: true when the agents file could not
   *  be read, so no agent session may start. Never part of AppSettings or a
   *  draft. Optional so an older snapshot literal still type-checks. */
  agentsLayerUnreadable?: boolean;
  /** The unreadable agents file's path, or null. */
  agentsFilePath?: string | null;
}

/** Notice 2, shown where the agent list is. */
export const agentsUnreadableNotice = (path: string | null | undefined): string =>
  `Unavailable: AgentsCommander could not read ${path ?? "the agents file"}. Fix or delete that file and restart AgentsCommander. While this file is unreadable, changes to your sessions are not saved.`;

export interface TeamMember {
  name: string;
  path: string;
}

export interface Team {
  id: string;
  name: string;
  members: TeamMember[];
  coordinatorName?: string;
  layerId?: string;
  visible?: boolean;
}

export interface SessionsState {
  sessions: Session[];
  activeId: string | null;
  selection: SessionSelection | null;
  selectionEpoch: string | null;
  selectionRevision: number;
  selectionConnectionGeneration: number | null;
  retiredSelectionEpochs: string[];
  connectionGeneration: number;
  transportConnected: boolean;
  awaitingHydrationGeneration: number | null;
  teams: Team[];
  teamFilter: string | null;
  showInactive: boolean;
  showCategories: boolean;
  alwaysShowSelectedWorkgroup: boolean;
  repos: RepoMatch[];
  coordSortByActivity: boolean;
  lastActivityBySessionId: Record<string, number>;
  contextPercentBySessionId: Record<string, number | null>;
  orphanNoticeDismissedByAgentKey: Record<string, true>;
  weeklyQuotaUsedByAgentId: Record<string, number | null>;
  hydrated: boolean;
}

export interface AcAgentMatrix {
  name: string;
  path: string;
  roleExists: boolean;
  preferredAgentId?: string;
}

export interface AcTeam {
  name: string;
  agents: string[];
  coordinator: string | null;
}

export interface AcAgentReplica {
  name: string;
  path: string;
  identityPath?: string;
  originProject?: string;
  preferredAgentId?: string;
  repoPaths: string[];
  repoBranch?: string;
  isCoordinator: boolean;
  currentCodingAgentId?: string;
  currentProfile?: string;
  lastUserMessageAt?: string;
  autoClosedAt?: string;
  manuallyClosedAt?: string;
  /** Complete stored protected pair, or `null` when absent/invalid. An absent
   *  property is an older backend: unsupported/unknown, never proven unlocked. */
  savedPair?: SavedPair | null;
  /** Strict protection state; absent means unsupported/unknown. */
  selectionState?: SelectionState;
  selectionError?: string | null; // Diagnostic when `selectionState` is invalid.
  unleashed?: boolean; // True when the user unleashed it; absent from older backends.
  sessionName?: string; // Exact session name; only temp-room rows set it.
}

export interface CoordinatorCloseOutcome {
  closed: boolean;
  workingCount: number;
}

export interface AcWorkgroup {
  name: string;
  path: string;
  task: string | null;
  taskTitle?: string | null;
  agents: AcAgentReplica[];
  repoPath?: string;
  teamName?: string;
}

export interface WorkgroupGroup {
  id: string;
  name: string;
  regex: string;
  favorite?: boolean;
}

export interface NonStopTelegramConfig {
  enabled: boolean;
  botId?: string | null;
}

export interface NonStopSoundConfig {
  enabled: boolean;
  seconds: number;
}

export interface NonStopGroupConfig {
  show: boolean;
  name: string;
  regex: string;
  toleranceSeconds: number;
  telegram: NonStopTelegramConfig;
  sound: NonStopSoundConfig;
  favorite?: boolean;
}

export interface WorkgroupGroupsConfig {
  groups: WorkgroupGroup[];
  showAll: boolean;
  showUngrouped: boolean;
  nonStop?: NonStopGroupConfig | null;
}

export interface ProjectGroupsUpdatedPayload {
  projectPath: string;
  config: WorkgroupGroupsConfig;
}

export interface NonStopReport {
  projectPath: string;
  groupName: string;
  disparity: boolean;
  working: number;
  total: number;
  notWorkingWorkgroups: string[];
  toleranceSeconds: number;
  telegramEnabled: boolean;
  telegramBotId?: string | null;
  soundEnabled: boolean;
  soundSeconds: number;
}

export type NonStopAlarmAction = "start" | "stop";

export interface NonStopAlarmEvent {
  projectPath: string;
  groupName: string;
  seconds: number;
  action: NonStopAlarmAction;
}

export type LoopTriggerKind = "cron";
export type LoopTargetKind = "workgroupCoordinator";
export type MissedWhileClosedPolicy = "notify";
export type BusyCoordinatorPolicy = "waitUntilIdle" | "forceInject" | "skip";

export type LoopSessionStart = "fresh" | "accumulate";

export interface LoopLastResult {
  kind: string;
  message: string;
}

export interface AcLoopSummary {
  id: string;
  name: string;
  enabled: boolean;
  expr: string;
  timezone: string;
  targetKind: LoopTargetKind;
  workgroup: string;
  promptPreview: string;
  busyCoordinator: BusyCoordinatorPolicy;
  sessionStart: LoopSessionStart;
  path: string;
  configPath: string;
  lastCheckedAt: string | null;
  lastDueAt: string | null;
  lastDeliveredAt: string | null;
  lastResult: LoopLastResult | null;
  pendingDueAt: string | null;
  lastMissedClosedAt: string | null;
  nextDueAt: string | null;
}

export interface LoopConfigDetails {
  summary: AcLoopSummary;
  promptBody: string;
}

export interface LoopCreateInput {
  id?: string | null;
  name: string;
  expr: string;
  workgroup: string;
  promptBody: string;
  busyCoordinator?: BusyCoordinatorPolicy | null;
  sessionStart?: LoopSessionStart | null;
  enabled?: boolean | null;
}

export interface LoopUpdateInput {
  name?: string | null;
  expr?: string | null;
  workgroup?: string | null;
  promptBody?: string | null;
  busyCoordinator?: BusyCoordinatorPolicy | null;
  sessionStart?: LoopSessionStart | null;
  enabled?: boolean | null;
}

export interface LoopCronPreview {
  nextDueAt: string | null;
  upcoming: string[];
}

export interface LoopEventPayload {
  kind: string;
  projectPath: string;
  loopId: string;
  summary?: AcLoopSummary | null;
  message?: string | null;
}

export interface UnresolvedLoopTarget {
  projectPath: string;
  loopId: string;
  loopName: string;
  workgroup: string;
  error: string;
}

export interface ContextTemplateUpdate {
  projectPath: string;
  workspacePath: string;
  filePath: string;
  filename: string;
  label: string;
  currentFileSha256: string;
  currentDefaultSha256: string;
  currentDefaultVersion: number;
}

export interface ContextTemplateOverwriteResult {
  filePath: string;
  backupPath: string;
  currentDefaultSha256: string;
}

export interface AcDiscoveryResult {
  agents: AcAgentMatrix[];
  teams: AcTeam[];
  workgroups: AcWorkgroup[];
  loops: AcLoopSummary[];
  contextTemplateUpdates: ContextTemplateUpdate[];
}

/** Configuration wire DTOs; internal command members remain effective text.
 * Both present input spellings require runtime string validation. */
export type AgentConfigWire = Omit<AgentConfig, "command"> & { baseCommand: string };
export type AgentConfigWireInput = Partial<Omit<AgentConfig, "command">> & {
  baseCommand?: unknown;
  command?: unknown;
};
export type CodingAgentDefinitionWire = Omit<CodingAgentDefinition, "command"> & { baseCommand: string };
export type CodingAgentDefinitionWireInput = Partial<Omit<CodingAgentDefinition, "command">> & {
  baseCommand?: unknown;
  command?: unknown;
};
export type ProfileCellConfigWire = Omit<ProfileCellConfig, "command"> & { additionalArguments: string };
export type CodingAgentProfilesConfigWire = Omit<CodingAgentProfilesConfig, "profilesByAgent"> & {
  profilesByAgent: Record<string, Record<string, ProfileCellConfigWire>>;
};
export type AppSettingsWire = Omit<AppSettings, "agents" | "codingAgentProfiles"> & {
  agents: AgentConfigWire[];
  codingAgentProfiles: CodingAgentProfilesConfigWire;
};
export type ProfileCellConfigWireInput = Partial<Omit<ProfileCellConfig, "command">> & {
  additionalArguments?: unknown;
  command?: unknown;
};
export type CodingAgentProfilesWireInput = Partial<Omit<CodingAgentProfilesConfig, "profilesByAgent">> & {
  profilesByAgent?: Record<string, Record<string, ProfileCellConfigWireInput>>;
};
export type SettingsSnapshotWireInput = Partial<Omit<SettingsSnapshot, "agents" | "codingAgentProfiles">> & {
  agents?: AgentConfigWireInput[];
  codingAgentProfiles?: CodingAgentProfilesWireInput;
};
export type CatalogReportWireInput = Partial<Omit<CatalogReport, "catalog">> & {
  catalog?: CodingAgentDefinitionWireInput[];
};

export type AgentConfigProjection = Partial<AgentConfig>;
export type CodingAgentDefinitionProjection = Partial<CodingAgentDefinition>;
export type ProfileCellConfigProjection = Partial<ProfileCellConfig>;
export type CodingAgentProfilesProjection = Partial<Omit<CodingAgentProfilesConfig, "profilesByAgent">> & {
  profilesByAgent?: Record<string, Record<string, ProfileCellConfigProjection>>;
};
export type SettingsSnapshotProjection = Partial<Omit<SettingsSnapshot, "agents" | "codingAgentProfiles">> & {
  agents?: AgentConfigProjection[]; codingAgentProfiles?: CodingAgentProfilesProjection;
};
export type CatalogReportProjection = Partial<Omit<CatalogReport, "catalog">> & {
  catalog?: CodingAgentDefinitionProjection[];
};
