import type { AppSettings } from "../../../shared/types";

type BooleanSetting = {
  [K in keyof AppSettings]-?: AppSettings[K] extends boolean | undefined ? K : never;
}[keyof AppSettings];

interface FeatureFlag {
  key: BooleanSetting;
  label: string;
  default: boolean;
  note?: string;
}

const restart = "Restart AgentsCommander after saving.";

export const FEATURE_FLAGS = [
  { key: "menuGuardEnabled", label: "Menu guard", default: true },
  {
    key: "remoteAgentHelpEnabled", label: "Remote agent help downloads",
    default: true, note: `${restart} Help loads next launch.`,
  },
  {
    key: "autoGenerateTaskTitle", label: "Auto-generate task titles",
    default: true, note: "Next eligible orchestrator launch.",
  },
  { key: "ciActivityEnabled", label: "Check CI activity", default: true, note: restart },
  {
    key: "ciActivityNotifyOrchestrator", label: "Notify orchestrator of CI activity",
    default: true, note: restart,
  },
  { key: "branchStalenessEnabled", label: "Check branch staleness", default: true, note: restart },
  {
    key: "branchStalenessNotifyOrchestrator", label: "Notify orchestrator of branch staleness",
    default: true, note: restart,
  },
  { key: "coManagedEnabled", label: "Co-managed rooms", default: false, note: restart },
  {
    key: "containerOptionsEnabled", label: "Container options",
    default: false, note: "Reload settings or restart.",
  },
  {
    key: "codingAgentInstallEnabled", label: "Coding agent installation actions", default: false,
  },
  { key: "specBoardEnabled", label: "Spec Board button", default: false },
  { key: "webBrowserEnabled", label: "Web browser (WWW) button", default: false },
] satisfies FeatureFlag[];

export type FeatureFlagKey = (typeof FEATURE_FLAGS)[number]["key"];

export function featureFlagValue(settings: AppSettings, flag: (typeof FEATURE_FLAGS)[number]) {
  return settings[flag.key] ?? flag.default;
}

export const FEATURE_FLAG_GROUPS = [
  { title: "Stable", flags: FEATURE_FLAGS.filter((flag) => flag.default) },
  {
    title: "In development, do not use",
    flags: FEATURE_FLAGS.filter((flag) => !flag.default),
  },
];
