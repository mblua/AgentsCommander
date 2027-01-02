import { afterEach, beforeEach, expect, vi } from "vitest";
import { render } from "solid-js/web";
import CodingAgentQuickConfiguration from "./CodingAgentQuickConfiguration";
import type {
  AppSettings,
  CatalogReport,
  CodingAgentDefinition,
  CodingAgentInstallFinished,
  CodingAgentWelcomeStatus,
  SettingsSnapshot,
} from "../../shared/types";
import { onboardingPendingSettings } from "../../shared/testing/base-settings";
import { settingsStore } from "../../shared/stores/settings";

// Shared fixtures and helpers for the CodingAgentQuickConfiguration suites.
// Every suite must import this module before the component and the IPC module:
// it registers their mocks.

vi.mock("../../shared/ipc", () => ({
  SettingsAPI: {
    get: vi.fn(() => Promise.resolve(settings())),
    update: vi.fn(() => Promise.resolve()),
  },
  // The install listener must resolve to a function.
  onCodingAgentInstallFinished: vi.fn(() => Promise.resolve(() => {})),
  CodingAgentsAPI: {
    install: vi.fn(() => Promise.resolve()),
    getCatalogReport: vi.fn(() => Promise.resolve(defaultReport())),
    listReseedableCommands: vi.fn(() => Promise.resolve([])),
    reseedDefault: vi.fn(() => Promise.resolve({ dest: "", backupPath: "" })),
    welcomeStatus: vi.fn(() => Promise.resolve([])),
  },
}));

vi.mock("../../shared/stores/settings", async () => {
  const { createTestSettingsStore } = await import("../../shared/testing/base-settings");
  return {
    settingsStore: createTestSettingsStore(vi.fn()),
  };
});

// The cards are driven by codingAgentsStore, which reads the catalog
// report (never a bundled fallback). Resolve a report carrying Codex, the
// preset this suite selects; tests override it per case.
export function defaultReport(): CatalogReport {
  return {
    primaryProjectRoot: null,
    sourcePath: null,
    catalog: [
      {
        key: "codex",
        label: "Codex",
        description: "Coding Agent by OpenAI",
        color: "#10b981",
        command: "codex",
        instructionsFilename: "AGENTS.md",
        envs: [],
        isolatedHome: false,
        removable: true,
        updateCommands: [],
        autoUpdate: false,
      },
    ],
    warnings: [],
    unavailable: null,
  };
}

export function settings(overrides: Partial<AppSettings> = {}): AppSettings {
  return onboardingPendingSettings(overrides);
}

export function setCurrentSettings(value: AppSettings | null): void {
  (settingsStore as { current: AppSettings | null }).current = value;
}

export function catalogDef(key: string, label: string, command: string): CodingAgentDefinition {
  return {
    key,
    label,
    description: `Coding Agent ${label}`,
    color: "#334155",
    command,
    envs: [],
    isolatedHome: false,
    removable: true,
    updateCommands: [],
    autoUpdate: false,
  };
}

export function report(overrides: Partial<CatalogReport> = {}): CatalogReport {
  return {
    primaryProjectRoot: null,
    sourcePath: null,
    catalog: [],
    warnings: [],
    unavailable: null,
    ...overrides,
  };
}

export async function settle(): Promise<void> {
  await Promise.resolve();
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}

export function pressEscape(): void {
  document
    .querySelector('[data-ac-testid="onboarding.overlay"]')
    ?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
}

export function cancelButton(): HTMLButtonElement | null {
  return document.querySelector<HTMLButtonElement>('[data-ac-testid="onboarding.cancel"]');
}

export function byTestId<T extends HTMLElement = HTMLElement>(testId: string): T | null {
  return document.querySelector<T>(`[data-ac-testid="${testId}"]`);
}

export function presetCards(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('[data-ac-testid^="onboarding.agentPreset."]'),
  );
}

export function confirmButton(): HTMLButtonElement | null {
  return byTestId<HTMLButtonElement>("onboarding.confirm");
}

export function modalState(): string | undefined {
  return document.querySelector<HTMLElement>('[data-ac-testid="onboarding.modal"]')?.dataset
    .acState;
}

export async function selectCodexAndConfirm(): Promise<void> {
  document
    .querySelector<HTMLButtonElement>('[data-ac-testid="onboarding.agentPreset.codex"]')
    ?.click();
  await settle();
  confirmButton()?.click();
  await settle();
}

/** Outer-suite hooks shared by every CodingAgentQuickConfiguration suite. */
export function installBaseHooks(): void {
  beforeEach(async () => {
    const { codingAgentsStore } = await import("../stores/coding-agents");
    setCurrentSettings(null);
    codingAgentsStore.resetForTests();
  });

  afterEach(async () => {
    const { SettingsAPI, CodingAgentsAPI } = await import("../../shared/ipc");
    const { codingAgentsStore } = await import("../stores/coding-agents");

    document.body.replaceChildren();
    vi.clearAllMocks();
    vi.mocked(CodingAgentsAPI.getCatalogReport).mockImplementation(() =>
      Promise.resolve(defaultReport()),
    );
    vi.mocked(CodingAgentsAPI.listReseedableCommands).mockImplementation(() => Promise.resolve([]));
    vi.mocked(SettingsAPI.get).mockImplementation(() =>
      Promise.resolve(settings() as SettingsSnapshot),
    );
    vi.mocked(SettingsAPI.update).mockImplementation(() => Promise.resolve());
    vi.mocked(CodingAgentsAPI.welcomeStatus).mockImplementation(() => Promise.resolve([]));
    codingAgentsStore.resetForTests();
  });
}

export const CODEX_CMD = "npm install -g @openai/codex";
export const MINE_CMD = "npm install -g mine-agent";

export const installCatalog = () => [
  catalogDef("codex", "Codex", "codex"),
  catalogDef("claude", "Claude Code", "claude"),
  catalogDef("pi", "Pi", "pi"),
  catalogDef("mine", "My Agent", "mine"),
];

export function row(
  key: string,
  installed: boolean,
  installCommand: string | null,
  testedLevel: CodingAgentWelcomeStatus["testedLevel"] = null,
): CodingAgentWelcomeStatus {
  return { key, installed, testedLevel, installCommand };
}

// codex: missing with a command; claude: installed with a command;
// pi: missing with no command; mine: missing with a command.
export const installRows = (): CodingAgentWelcomeStatus[] => [
  row("codex", false, CODEX_CMD, "high"),
  row("claude", true, "npm install -g claude", "medium"),
  row("pi", false, null, "low"),
  row("mine", false, MINE_CMD),
];

export type NodeEventHost = {
  on(event: string, listener: (...args: unknown[]) => void): void;
  off(event: string, listener: (...args: unknown[]) => void): void;
};

export function stubClipboard(writeText: (text: string) => Promise<void>): void {
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
}

export const card = (key: string) => byTestId<HTMLButtonElement>(`onboarding.agentPreset.${key}`)!;
export const copyButton = (key: string) =>
  byTestId<HTMLButtonElement>(`onboarding.agentPreset.${key}.copy`);
export const installButton = (key: string) =>
  byTestId<HTMLButtonElement>(`onboarding.agentPreset.${key}.install`);
export const commandText = (key: string) =>
  byTestId(`onboarding.agentPreset.${key}.installCommand`);
export const failedLine = (key: string) => byTestId(`onboarding.agentPreset.${key}.installFailed`);
export const installRow = (key: string) =>
  card(key).parentElement!.querySelector(".onboarding-card-install");
export const cardKeys = () =>
  Array.from(document.querySelectorAll<HTMLElement>('[data-ac-role="agent-preset"]')).map(
    (el) => el.dataset.acAgentKey,
  );
export const modal = () => byTestId("onboarding.modal")!;
export const focusables = () =>
  Array.from(
    modal().querySelectorAll<HTMLElement>(
      'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])',
    ),
  );
export const statusAfterCodexInstall = (): CodingAgentWelcomeStatus[] => [
  row("codex", true, CODEX_CMD, "high"),
  row("claude", true, "npm install -g claude", "medium"),
  row("pi", false, null, "low"),
  row("mine", false, MINE_CMD),
];

let finishedHandler: ((payload: CodingAgentInstallFinished) => void) | null = null;
let unlisten: ReturnType<typeof vi.fn>;

/** The unlisten double of the current test. */
export const currentUnlisten = () => unlisten;

export function setFinishedHandler(
  handler: ((payload: CodingAgentInstallFinished) => void) | null,
): void {
  finishedHandler = handler;
}

export async function emitFinished(payload: CodingAgentInstallFinished): Promise<void> {
  finishedHandler?.(payload);
  await settle();
}

/** Hooks of the "Welcome install actions" suites. */
export function installInstallHooks(): void {
  beforeEach(async () => {
    const { CodingAgentsAPI, onCodingAgentInstallFinished } = await import("../../shared/ipc");
    setCurrentSettings(settings({ codingAgentInstallEnabled: true }));

    finishedHandler = null;
    // Like the real transport, an unlistened handler receives nothing more.
    unlisten = vi.fn(() => {
      finishedHandler = null;
    });
    vi.mocked(onCodingAgentInstallFinished).mockImplementation((callback) => {
      finishedHandler = callback;
      return Promise.resolve(unlisten as unknown as () => void);
    });
    vi.mocked(CodingAgentsAPI.install).mockImplementation(() => Promise.resolve());
    vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
      report({ catalog: installCatalog() }),
    );
    vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue(installRows());
  });

  afterEach(() => {
    delete (navigator as { clipboard?: unknown }).clipboard;
  });
}

export function renderInstall(
  showInstallStatus: boolean | undefined,
  onCancel?: () => void,
): () => void {
  const root = document.createElement("div");
  document.body.append(root);
  return render(
    () =>
      CodingAgentQuickConfiguration({
        title: "Welcome",
        message: "Pick one.",
        onClose: vi.fn(),
        onCancel,
        showInstallStatus,
      }),
    root,
  );
}

/** Mount with the flag on, flush the listen promise, and prove the gate opened. */
export async function mountReady(onCancel?: () => void): Promise<() => void> {
  const dispose = renderInstall(true, onCancel);
  await settle();
  expect(installButton("codex")?.dataset.acState).toBe("idle");
  return dispose;
}
