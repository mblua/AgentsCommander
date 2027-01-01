import { createSignal } from "solid-js";
import type { AppSettings, CodingAgentProfilesConfig } from "../types";

export function createTestSettingsStore<T>(refresh: T) {
  const [current, setCurrent] = createSignal<AppSettings | null>(null);
  return {
    refresh,
    get current() { return current(); },
    set current(value: AppSettings | null) { setCurrent(value); },
  };
}

function defaultCodingAgentProfiles(): CodingAgentProfilesConfig {
  return {
    schemaVersion: 2,
    profileSlots: {
      A: { label: "" },
    },
    defaultProfileByAgent: {},
    profilesByAgent: {},
    profileLabelsByAgent: {},
  };
}

export function baseSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return {
    defaultShell: "pwsh",
    defaultShellArgs: [],
    agents: [],
    telegramBots: [],
    telegramNetworkPollErrorLogging: {
      firstFailureLevel: "warn",
      transientRepeatLevel: "debug",
      sustainedLevel: "warn",
      sustainedAfterSeconds: 60,
      sustainedRepeatSeconds: 300,
      recoveryLevel: "info",
    },
    restoreCoordinatorWakeState: true,
    restartResumeWakeWorkingAgents: false,
    restartResumeOrchestratorPrompt:
      "AgentsCommander was restarted. Continue with the work that was in flight.",
    restartResumeAgentPrompt: ".",
    sidebarAlwaysOnTop: false,
    raiseTerminalOnClick: true,
    autoHideGroupRail: true,
    soundsEnabled: false,
    teamIdleBeepEnabled: false,
    roomIdleConfirmationSeconds: 15,
    voiceToTextEnabled: false,
    geminiApiKey: "",
    geminiModel: "gemini-2.5-flash",
    voiceAutoExecute: false,
    voiceAutoExecuteDelay: 15,
    sidebarZoom: 1,
    terminalZoom: 1,
    mainZoom: 1,
    sidebarGeometry: null,
    terminalGeometry: null,
    mainGeometry: null,
    mainSidebarWidth: 360,
    mainSidebarSide: "right",
    mainAlwaysOnTop: false,
    mainResourceMonitorAttached: false,
    webServerEnabled: false,
    webServerPort: 8765,
    webServerBind: "127.0.0.1",
    webServerSendUrlToTelegramOnStart: true,
    apiServerEnabled: false,
    apiServerPort: 8766,
    apiServerBind: "127.0.0.1",
    terminalSnapshotsEnabled: false,
    projectPath: null,
    projectPaths: [],
    archivedProjectPaths: [],
    sidebarStyle: "noir-minimal",
    selectedRowRailWidth: "9px",
    selectedRowRailColor: "#00ff5f",
    onboardingDismissed: true,
    coordSortByActivity: false,
    alwaysShowSelectedWorkgroup: true,
    autoGenerateTaskTitle: true,
    agentTemplatesPath: null,
    themeLight: false,
    specBoardEnabled: false,
    webBrowserEnabled: false,
    gitSweepConcurrency: 1,
    gitSweepMinIntervalSecs: 10,
    resourceMonitorEnabled: true,
    maxConcurrentAgentProcesses: 3,
    resourceWatchdogAction: "warn",
    agentGroupWarnPrivateBytes: 8 * 1024 ** 3,
    agentGroupKillPrivateBytes: 12 * 1024 ** 3,
    agentProcessKillPrivateBytes: 12 * 1024 ** 3,
    resourceKeepLastSnapshot: true,
    resourceBackoffPolling: true,
    coordinatorIdleBadgeYellowMinutes: 30,
    coordinatorIdleBadgeRedMinutes: 60,
    coordinatorAutoCloseEnabled: true,
    coordinatorAutoCloseMinutes: 60,
    coordinatorAutoCloseSkipTelegramAssigned: true,
    coordinatorCascadeCloseEnabled: true,
    npmUpdateNotificationsEnabled: true,
    remoteBlockingMenusEnabled: true,
    autoSelfClearEnabled: true,
    autoSelfClearByAgent: {},
    agentAutoUpdateByCommand: {},
    containerOptionsEnabled: false,
    containerCredentialsFromHost: true,
    logLevel: null,
    activityLogEnabled: false,
  ipcBlackBoxEnabled: false,
    contextHistorySessionWindows: [25, 100, 300],
    contextHistoryColorSessions: 300,
    ...overrides,
    codingAgentProfiles: overrides.codingAgentProfiles ?? defaultCodingAgentProfiles(),
  };
}

// Shared deviation set of the onboarding-pending fixtures: measured by
// `npm run dup:changed` as the one clone left after the per-file collapse.
export function onboardingPendingSettings(overrides: Partial<AppSettings> = {}): AppSettings {
  return baseSettings({
    themeLight: true,
    soundsEnabled: true,
    teamIdleBeepEnabled: true,
    onboardingDismissed: false,
    ...overrides,
    archivedProjectPaths: overrides.archivedProjectPaths ?? [],
  });
}
