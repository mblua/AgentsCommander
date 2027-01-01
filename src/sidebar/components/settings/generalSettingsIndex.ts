// Static search index for Settings > General. One entry per user-visible
// control, in display order (category, then section, then field). Each `key` matches a
// `data-ac-setting` attribute on the control's wrapper in SettingsModal.tsx or a settings
// component it mounts; the general-nav test fails if the two drift apart.

import { FEATURE_FLAG_GROUPS } from "./featureFlags";

export type GeneralCategoryId =
  "appearance" | "terminal" | "agents" | "network" | "system" | "featureFlags";

export const GENERAL_CATEGORIES: { id: GeneralCategoryId; label: string }[] = [
  { id: "appearance", label: "Appearance" },
  { id: "terminal", label: "Terminal" },
  { id: "agents", label: "Agents" },
  { id: "network", label: "Network & remote access" },
  { id: "system", label: "System" },
  { id: "featureFlags", label: "Feature flags" },
];

export interface GeneralSettingEntry {
  key: string;
  category: GeneralCategoryId;
  section: string;
  label: string;
  keywords?: string;
}

interface SettingSection {
  category: GeneralCategoryId;
  section: string;
  /** key, label, search keywords */
  settings: [key: string, label: string, keywords: string][];
}

const SETTING_SECTIONS: SettingSection[] = [
  {
    category: "appearance", section: "Window",
    settings: [
      ["language", "Language (Preview)", "english spanish translation idioma español espanol"],
      ["sidebarStyle", "App Theme", "color colour dark light style skin"],
      ["selectedRowRailWidth", "Selected Row Bar Width", "rail pixels px selection"],
      ["selectedRowRailColor", "Selected Row Bar Color", "rail colour hex selection"],
      ["sidebarAlwaysOnTop", "Sidebar always on top", "pin float above"],
      ["raiseTerminalOnClick", "Raise terminal when clicking sidebar", "focus bring front"],
      ["autoHideGroupRail", "Auto-hide group rail", "hide groups edge hover"],
      ["roomNumberMask", "Room number mask", "format digits padding"],
    ],
  },
  {
    category: "appearance", section: "Hotkeys",
    settings: [
      ["screenshotCaptureHotkey", "Screenshot hotkey", "shortcut keyboard capture"],
      ["screenshotHyprlandBind", "Add screenshot shortcut to Hyprland",
        "wayland omarchy hyprland bind shortcut"],
      ["screenshotCopyPath", "Paste image path instead of image",
        "screenshot clipboard path image paste"],
      ["sidebarCompactHotkey", "Compact sidebar hotkey", "shortcut keyboard collapse"],
    ],
  },
  {
    category: "appearance", section: "Notifications",
    settings: [
      ["soundsEnabled", "Enable app sounds (master switch)", "audio mute volume"],
      ["teamIdleBeepEnabled", "Beep when a team finishes working (all agents idle)",
        "sound audio alert done"],
    ],
  },
  {
    category: "terminal", section: "Shell",
    settings: [
      ["defaultShell", "Default Shell (Complete path)", "bash zsh powershell cmd executable"],
      ["defaultShellArgs", "Shell Arguments", "args flags parameters"],
    ],
  },
  {
    category: "terminal", section: "Typing hold",
    settings: [
      ["typingHoldSeconds", "Hold message delivery after typing (seconds)", "delay wait keyboard"],
    ],
  },
  {
    category: "terminal", section: "Response close",
    settings: [
      ["responseCloseEnabled", "Close terminal after response",
        "coordinator request acknowledgement progress inactivity"],
      ["responseCloseIdleSeconds", "Idle seconds after response", "coordinator delay inactivity"],
    ],
  },
  {
    category: "terminal", section: "Terminal snapshots",
    settings: [
      ["terminalSnapshotsEnabled", "Allow authorized terminal snapshots",
        "capture screen json png"],
    ],
  },
  {
    category: "agents", section: "Room activity",
    settings: [
      ["roomIdleConfirmationSeconds", "Idle confirmation delay (seconds)",
        "room indicators Non-stop completion alerts inactivity"],
    ],
  },
  {
    category: "agents", section: "On app restart",
    settings: [
      [
        "restoreCoordinatorWakeState",
        "On start, wake orchestrators that were awake when the app closed",
        "resume restore startup",
      ],
      [
        "restartResumeWakeWorkingAgents",
        "On start, wake agent replicas that were working when the app closed",
        "resume restore startup",
      ],
      ["restartResumeOrchestratorPrompt", "Type into orchestrators that were working",
        "resume prompt text startup"],
      ["restartResumeAgentPrompt", "Type into agent replicas that were working",
        "resume prompt text startup"],
    ],
  },
  {
    category: "agents", section: "Orchestrator idle",
    settings: [
      ["coordinatorIdleBadgeYellowMinutes", "Badge turns yellow after (minutes)", "timer warning"],
      ["coordinatorIdleBadgeRedMinutes", "Badge turns red after (minutes)", "timer alert"],
      [
        "coordinatorAutoCloseEnabled",
        "Auto-close idle teams (terminate sessions to free resources)",
        "shutdown stop",
      ],
      ["coordinatorAutoCloseMinutes", "Auto-close after (minutes of total silence)",
        "timeout shutdown"],
      [
        "coordinatorAutoCloseSkipTelegramAssigned",
        "Skip Telegram-assigned sessions during auto-close",
        "exclude bot",
      ],
      [
        "coordinatorCascadeCloseEnabled",
        "Always close team members when manually closing Orchestrator",
        "cascade shutdown",
      ],
      [
        "autoSelfClearEnabled",
        "Auto-clear and hand off context after 3 closed topics (on for orchestrators and Root; other agents opt in per agent)",
        "self clear handoff",
      ],
    ],
  },
  {
    category: "agents", section: "AgentsCommander skills",
    settings: [
      ["projectSkillSeedingQuestionBoard", "Seed the question-board skill into projects",
        "project skills default seed"],
      ["projectSkillSeedingSelfHandoff", "Seed the self-handoff skill into projects",
        "project skills default seed"],
    ],
  },
  {
    category: "agents", section: "Container Coding Agents",
    settings: [
      ["containerCredentialsFromHost", "Reuse host login for container coding agents",
        "credentials docker sign in token"],
    ],
  },
  {
    category: "network", section: "Control Plane API",
    settings: [
      ["apiServerEnabled", "Enable API server", "http rest"],
      ["apiServerBind", "IP/address", "bind host loopback interface"],
      ["apiServerPort", "Port", "tcp"],
      ["apiClientMintRoot", "Replica root", "api client credential mint"],
      ["apiClientMintScopes", "Scopes",
        "api client credential permissions send list-peers-lean session-transport"],
      ["apiClientMintLabel", "Label", "api client credential audit name"],
      ["apiClientMintExpiry", "Expiry", "api client credential expires days hours"],
    ],
  },
  {
    category: "network", section: "Web Remote Access",
    settings: [
      ["webServerEnabled", "Enable web server", "browser phone mobile"],
      [
        "webServerSendUrlToTelegramOnStart",
        "Send URL access to Telegram on start",
        "telegram bot url link remote startup",
      ],
    ],
  },
  {
    category: "system", section: "Updates",
    settings: [
      ["npmUpdateNotificationsEnabled", "Notify me when a new version is available",
        "upgrade release"],
      ["remoteBlockingMenusEnabled", "Download blocking-menu pattern updates from GitHub",
        "patterns sync"],
    ],
  },
  {
    category: "system", section: "Logging",
    settings: [
      ["logLevel", "Log level", "debug trace verbose verbosity"],
      ["activityLogEnabled", "Record activity log (activity.jsonl)", "diagnostic timeline"],
      ["ipcBlackBoxEnabled", "Record IPC black box (renderer freeze diagnostics)",
        "freeze hang diagnostic renderer ipc"],
    ],
  },
];

export const GENERAL_SETTINGS_INDEX: GeneralSettingEntry[] = [
  ...SETTING_SECTIONS.flatMap(({ category, section, settings }) =>
    settings.map(([key, label, keywords]) => ({ key, category, section, label, keywords })),
  ),
  ...FEATURE_FLAG_GROUPS.flatMap(({ title, flags }) =>
    flags.map(({ key, label }): GeneralSettingEntry => ({
      key, category: "featureFlags", section: title, label, keywords: key,
    })),
  ),
];

const CATEGORY_LABEL: Record<GeneralCategoryId, string> = Object.fromEntries(
  GENERAL_CATEGORIES.map((c) => [c.id, c.label]),
) as Record<GeneralCategoryId, string>;

export function generalCategoryLabel(id: GeneralCategoryId): string {
  return CATEGORY_LABEL[id];
}

/** Every whitespace token must be a substring of the entry text; results keep index order. */
export function searchGeneralSettings(query: string): GeneralSettingEntry[] {
  const q = query.trim().toLowerCase();
  if (q === "") return [];
  const tokens = q.split(/\s+/);
  return GENERAL_SETTINGS_INDEX.filter((entry) => {
    const haystack = `${CATEGORY_LABEL[entry.category]} ${entry.section} ${entry.label} ${
      entry.keywords ?? ""
    }`.toLowerCase();
    return tokens.every((t) => haystack.includes(t));
  });
}

export function countByCategory(results: GeneralSettingEntry[]): Record<GeneralCategoryId, number> {
  const counts = Object.fromEntries(GENERAL_CATEGORIES.map((c) => [c.id, 0])) as Record<
    GeneralCategoryId,
    number
  >;
  for (const r of results) counts[r.category] += 1;
  return counts;
}
